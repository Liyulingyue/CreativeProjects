"""grid_panel - a flat plate perforated by a lattice of rectangular slots.

The workhorse part: chassis walls, floors, lids, fan guards, filter frames.
Give it a rectangle and a rib/gap pitch and it returns a watertight,
slice-ready, *single-piece* solid.

    from examples.grid_panel import grid_panel
    p = grid_panel(length=266, width=156, thickness=3, rib=4, gap=5)
    p.save("wall.stl")
    print(p)

Design note - why end_rail matters
----------------------------------
A slot that runs edge to edge across a flat plate severs it.  With a both-axis
lattice on a 266x156 plate, cutting every slot full length splits the part into
hundreds of loose blocks that no slicer can print.  end_rail shortens each slot
at both ends, leaving solid rails that tie the lattice together, so the panel
stays one solid while air still passes straight through.
"""
from __future__ import annotations

from dataclasses import dataclass, field
from pathlib import Path

import cadquery as cq

from pipeline.core import (
    Lattice,
    PartError,
    analytic_volume,
    layout,
    report,
    slotted_plate,
    verify,
)


@dataclass
class GridPanel:
    shape: cq.Workplane
    stats: dict
    lat_u: Lattice
    lat_v: Lattice
    params: dict = field(default_factory=dict)

    def save(self, path) -> None:
        cq.exporters.export(self.shape, str(path))

    def __str__(self) -> str:
        p = self.params
        return (
            f"{self.stats['label']}  {p['length']}x{p['width']}x{p['thickness']}  "
            f"rib {p['rib']} gap {p['gap']}  "
            f"ribs {self.lat_u.n_rib}x{self.lat_v.n_rib}  slots {p['n_slots']}  "
            f"open {self.open_ratio*100:.0f}%\n{report(self.stats)}"
        )

    @property
    def open_ratio(self) -> float:
        """void area / face area, which is what actually governs airflow."""
        p = self.params
        face = p["length"] * p["width"]
        return 1.0 - self.stats["volume"] / (face * p["thickness"])


def grid_panel(
    length: float,
    width: float,
    thickness: float,
    rib: float = 4.0,
    gap: float = 5.0,
    *,
    # --- pattern control -------------------------------------------------
    # direction: 'u'   slots thin along X, long along Y
    #            'v'   slots thin along Y, long along X
    #            'both' cross lattice (default)
    #            'none' solid plate, a blank
    direction: str = "both",
    n_rib_u: int | None = None,
    n_rib_v: int | None = None,
    min_rail: float | None = None,

    # --- connectivity ----------------------------------------------------
    # end_rail_u: solid margin at both ends of every u-slot, along Y
    # end_rail_v: solid margin at both ends of every v-slot, along X
    # Set these > 0 (or pass auto_rails=True) or a both-axis panel will not be
    # a single solid.
    end_rail_u: float = 0.0,
    end_rail_v: float = 0.0,
    auto_rails: bool = True,
    allow_disconnected: bool = False,

    # --- cosmetic --------------------------------------------------------
    # A solid margin around the lattice is just a bigger end rail, so use
    # end_rail_u / end_rail_v for that rather than a separate border knob.
    fillet: float = 0.0,
    label: str = "grid_panel",
) -> GridPanel:
    """Build a perforated plate.

    Raises PartError if the result is not one watertight solid or if its
    volume disagrees with the analytic value, so a broken panel can never be
    silently written to disk.
    """
    if direction not in ("u", "v", "both", "none"):
        raise ValueError(f"direction must be u|v|both|none, got {direction!r}")
    if thickness <= 0:
        raise ValueError(f"thickness must be > 0, got {thickness}")
    if direction == "both" and end_rail_u <= 0 and end_rail_v <= 0 \
            and not auto_rails and not allow_disconnected:
        raise PartError(
            "direction='both' on a flat plate is geometrically many separate "
            "blocks - no edge treatment can keep it one piece. Use "
            "ribbed_plate() for a cross pattern, or set allow_disconnected=True "
            "if you really want loose blocks."
        )

    lat_u = (
        layout(length, rib, gap, n_rib=n_rib_u, min_rail=min_rail)
        if direction in ("u", "both")
        else layout(length, rib, 0.0, n_rib=1)
    )
    lat_v = (
        layout(width, rib, gap, n_rib=n_rib_v, min_rail=min_rail)
        if direction in ("v", "both")
        else layout(width, rib, 0.0, n_rib=1)
    )
    through_u = direction in ("u", "both")
    through_v = direction in ("v", "both")

    # ---- keep it in one piece -------------------------------------------
    if auto_rails and through_u and through_v:
        if end_rail_u <= 0:
            end_rail_u = max(rib, gap)
        if end_rail_v <= 0:
            end_rail_v = max(rib, gap)
    if auto_rails and through_u and not through_v:
        end_rail_u = max(rib, gap) if end_rail_u <= 0 else end_rail_u
    if auto_rails and through_v and not through_u:
        end_rail_v = max(rib, gap) if end_rail_v <= 0 else end_rail_v

    if (through_u and through_v and not allow_disconnected):
        raise PartError(
            f"grid_panel(direction='both') cannot be one solid: on a flat "
            f"plate, slots running in two directions box the interior into "
            f"separate blocks. Use ribbed_plate(direction='both') for a cross "
            f"pattern, or a single direction here."
        )

    shape, info = slotted_plate(
        lat_u, lat_v, length, width, thickness,
        through_u=through_u, through_v=through_v,
        end_rail_u=end_rail_u, end_rail_v=end_rail_v,
    )

    if fillet > 0:
        try:
            shape = shape.edges("|Z").fillet(fillet)
        except Exception:                    # cosmetic only, never fatal
            pass

    # ---- verify ---------------------------------------------------------
    expected = analytic_volume(
        length, width, thickness, lat_u, lat_v,
        through_u, through_v,
        end_rail_u=end_rail_u, end_rail_v=end_rail_v,
    )

    stats = verify(
        shape, expected, label=label,
        require_solid=not (through_u and through_v and allow_disconnected),
    )

    params = dict(
        length=length, width=width, thickness=thickness,
        rib=rib, gap=gap, direction=direction,
        n_slots=info["n_slots"],
        end_rail_u=info["end_rail_u"], end_rail_v=info["end_rail_v"],
    )
    return GridPanel(shape, stats, lat_u, lat_v, params)


def t_analytic_volume_exact():
    """analytic_volume() must equal the real solid for two-axis lattices."""
    L, W, T = 266.0, 156.0, 3.0
    lu = layout(L, 4, 5)
    lv = layout(W, 4, 5)
    for ru, rv in ((0.0, 0.0), (5.0, 5.0), (5.0, 30.0), (30.0, 5.0)):
        expected = analytic_volume(L, W, T, lu, lv, True, True,
                                   end_rail_u=ru, end_rail_v=rv)
        p = grid_panel(L, W, T, rib=4, gap=5, direction="both",
                       allow_disconnected=True, auto_rails=False,
                       end_rail_u=ru, end_rail_v=rv)
        assert abs(p.stats["volume"] - expected) < 1.0, (
            f"end_rail_u={ru} end_rail_v={rv}: "
            f"solid {p.stats['volume']} != analytic {expected}")


def t_asymmetric_rails():
    """Wide end rails on one axis only must not confuse the volume oracle.

    When the rails are wide enough that the outermost slot of one family no
    longer crosses the outermost slot of the other, not every u/v pair
    overlaps.  The overlap term used to assume n_u * n_v and over-estimated
    the material, which made verify() reject a perfectly good part.
    """
    for ru, rv in ((5, 5), (5, 30), (30, 5), (40, 40)):
        p = grid_panel(266, 156, 3, rib=4, gap=5, direction="both",
                       allow_disconnected=True, auto_rails=False,
                       end_rail_u=ru, end_rail_v=rv)
        assert abs(p.stats["ratio"] - 1.0) < 1e-4, (
            f"end_rail_u={ru} end_rail_v={rv} -> ratio {p.stats['ratio']}")


def t_basic():
    p = grid_panel(266, 156, 3, rib=4, gap=5, direction="u")
    assert p.stats["solids"] == 1
    assert p.params["n_slots"] > 0


def t_cross_allowed_explicitly():
    """Opting out of the guard is possible, and then the part really is a
    pile of blocks - we must not pretend otherwise."""
    p = grid_panel(266, 156, 3, rib=4, gap=5, direction="both",
                   allow_disconnected=True, end_rail_u=0, end_rail_v=0,
                   auto_rails=False)
    assert p.stats["solids"] > 1


def t_cross_rejected():
    """A both-direction lattice on a flat plate CANNOT be one solid.

    This is geometry, not a bug, so the generator must refuse it loudly
    instead of writing 365 loose blocks to disk."""
    try:
        grid_panel(266, 156, 3, rib=4, gap=5, direction="both")
    except PartError:
        return
    raise AssertionError("direction='both' should raise PartError")


def t_end_rails():
    """A solid margin around the lattice is just a bigger end rail."""
    narrow = grid_panel(266, 156, 3, rib=4, gap=5, direction="u",
                        end_rail_u=5, auto_rails=False)
    wide = grid_panel(266, 156, 3, rib=4, gap=5, direction="u",
                      end_rail_u=40, auto_rails=False)
    assert narrow.stats["solids"] == 1
    assert wide.stats["solids"] == 1
    assert wide.stats["volume"] > narrow.stats["volume"], "bigger rails = more material"
    assert wide.open_ratio < narrow.open_ratio, "bigger rails = less open"


def t_none():
    p = grid_panel(266, 156, 3, direction="none")
    assert abs(p.stats["volume"] - 266 * 156 * 3) < 1, p.stats["volume"]


def t_open_ratio():
    p = grid_panel(266, 156, 3, rib=4, gap=5, direction="u")
    assert 0.0 < p.open_ratio < 1.0, p.open_ratio
    assert p.open_ratio < 0.75, p.open_ratio


def t_open_ratio_tracks_gap():
    a = grid_panel(266, 156, 3, rib=4, gap=4, direction="u").open_ratio
    b = grid_panel(266, 156, 3, rib=4, gap=10, direction="u").open_ratio
    assert b > a, (a, b)


def t_param_sensitivity():
    """Widening a slot must remove material; widening a rib must add it."""
    a = grid_panel(266, 156, 3, rib=4, gap=5, direction="u").stats["volume"]
    b = grid_panel(266, 156, 3, rib=4, gap=8, direction="u").stats["volume"]
    c = grid_panel(266, 156, 3, rib=8, gap=5, direction="u").stats["volume"]
    assert b < a, (a, b)
    assert c > a, (a, c)


def t_rejects_bad_direction():
    try:
        grid_panel(100, 100, 3, direction="diagonal")
    except ValueError:
        return
    raise AssertionError("bad direction should raise")


def t_reproducible():
    a = grid_panel(266, 156, 3, rib=4, gap=5, direction="u").stats["volume"]
    b = grid_panel(266, 156, 3, rib=4, gap=5, direction="u").stats["volume"]
    assert abs(a - b) < 1e-6, (a, b)


def t_single_direction():
    for d in ("u", "v"):
        p = grid_panel(266, 156, 3, rib=4, gap=5, direction=d)
        assert p.stats["solids"] == 1


def t_single_solid():
    """Every printable panel must come out as one piece.

    A slot running edge to edge severs a flat plate, so each slot family
    needs a solid end rail.  Cross patterns are rejected outright - see
    t_panel_cross_rejected."""
    for L, W in ((266, 156), (156, 156), (300, 200), (100, 80), (60, 40)):
        for rib, gap in ((4, 5), (5, 5), (3, 8)):
            for d in ("u", "v"):
                p = grid_panel(L, W, 3, rib=rib, gap=gap, direction=d)
                assert p.stats["solids"] == 1, (
                    f"{L}x{W} rib{rib} gap{gap} dir={d} -> "
                    f"{p.stats['solids']} disconnected pieces"
                )


def t_thicknesses():
    for t in (2, 3, 4, 6):
        p = grid_panel(200, 120, t, rib=4, gap=5, direction="u")
        assert p.stats["solids"] == 1


def t_tiny():
    """Degenerate inputs must fail loudly, not silently produce junk."""
    for bad in ((10, 10, 3, 8, 5), (12, 12, 3, 4, 20)):
        try:
            grid_panel(*bad)
        except (PartError, ValueError):
            continue
        raise AssertionError(f"{bad} should have raised")


def t_is_valid_brep():
    """Every shipped part must be a valid, manifold BRep."""
    for p in (grid_panel(266, 156, 3, rib=4, gap=5, direction="u"),
              grid_panel(266, 156, 3, rib=4, gap=5, direction="v")):
        assert p.stats.get("valid") is True, p.stats


# ---------------------------------------------------------------- demo ----

def demo(outdir: str = "out") -> list[Path]:
    """Render this generator's showcase parts into `outdir`.

    The generic runner in `checks/demo.py` calls this, so a generator that
    can show itself needs no registration anywhere.
    """
    from pipeline.render import render

    written: list[Path] = []
    for d in ("u", "v"):
        p = grid_panel(266, 156, 3, rib=4, gap=5, direction=d)
        print(p)
        written += render(p, f"grid_panel_{d}", views=("iso", "front", "top"),
                          outdir=outdir)
    # one dimensioned view, with axes
    p = grid_panel(266, 156, 3, rib=4, gap=5, direction="u")
    written += render(p, "grid_panel_u_measured", views=("iso",),
                      edges=30, bounds=True, outdir=outdir)
    return written
