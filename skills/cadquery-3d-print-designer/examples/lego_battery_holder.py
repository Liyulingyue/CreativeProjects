"""lego_battery_holder - a LEGO-style battery holder.

    from examples.lego_battery_holder import lego_battery_holder
    p = lego_battery_holder(stud_cols=3, stud_rows=3)
    p.save("battery_holder.stl")
    print(p)

What it makes
-------------
A holder that drops onto the studs of a LEGO-style baseplate and keeps AA
and AAA cells upright in wells.  The default build sits on a 3 x 3 stud grid
(75 x 75 mm) and holds 24 cells - 14 AA and 10 AAA - in a symmetric
4 / 3+2 / 6 / 3+2 / 4 pyramid of rows.

Design notes
------------
* **The wells are the part; the skirt is the interface.**  Everything above
  the skirt is battery well, everything below is the plug that meets the
  baseplate.  The two never overlap in Z, so a well may sit anywhere over
  the studs without thinking about them.
* **The skirt is 5 mm and that is the whole engagement.**  A Ø16 socket
  swallows the Ø15 stud over its 5 mm depth; the stud that is left over
  simply stops the part from sinking further, so the holder rides the
  studs 5 mm above the plate.  Nothing collides - the stud rests on the
  bottom of its socket.
* **The pyramid is laid out, not hand-placed.**  Each row of cells is
  packed to its own width and centred; the vertical pitch of two rows is
  then derived from their actual horizontal offset,

      dy = max over cell pairs { sqrt((r1 + r2 + gap)^2 - dx^2) }

  so no two cells can ever overlap, whatever mix of sizes a row holds.
  The in-row wall thickness is then searched for the value that makes the
  whole block as short as it can be.
* **The mixed rows are 3 AA + 2 AAA, AA inboard.**  With the AA cells at
  the ends of the row they would sit right under the AA row above and
  cost 2 mm of height the 75 mm footprint does not have.

Coordinate convention: the holder's bottom face sits on z=0, the top on
z=total_height.
"""
from __future__ import annotations

import itertools
import math
from dataclasses import dataclass, field
from pathlib import Path

import cadquery as cq

from pipeline.core import PartError, report, verify

# ------------------------------------------------------------------ specs ---

#: nominal cell diameter in mm (the length does not matter - the wells are
#: much shallower than the cells, the cells stick out for their contacts)
CELL_DIA = {"AA": 14.5, "AAA": 10.5}

#: the three row shapes of the pyramid, from the outside in
_ROW_4_AA = ["AA"] * 4
_ROW_3AA_2AAA = ["AAA", "AA", "AA", "AA", "AAA"]
_ROW_6_AAA = ["AAA"] * 6

#: the row cycle of the pyramid, outermost first
_LEVELS = (_ROW_4_AA, _ROW_3AA_2AAA, _ROW_6_AAA)


def _plan(n_rows: int) -> list[list[str]]:
    """A symmetric pyramid of `n_rows` cell rows.

    The levels come from the cycle 4 AA / 3+2 / 6 AAA, taken from the
    outside in and mirrored, so the result is symmetric about both axes.
    """
    half = (n_rows + 1) // 2
    left = [_LEVELS[i % len(_LEVELS)] for i in range(half)]
    if n_rows % 2:
        return left + left[-2::-1]
    return left + left[::-1]


def _describe(spec: list[str]) -> str:
    """A row of cells as "3xAA+2xAAA"."""
    parts = []
    for k in ("AA", "AAA"):
        n = spec.count(k)
        if n:
            parts.append(f"{n}x{k}")
    return "+".join(parts)


@dataclass
class LegoBatteryHolder:
    shape: cq.Workplane
    stats: dict
    params: dict = field(default_factory=dict)
    layout: list[dict] = field(default_factory=list)

    def save(self, path) -> None:
        cq.exporters.export(self.shape, str(path))

    def save_3mf(self, path: "str | Path" = "out/lego_battery_holder.3mf") -> Path:
        """Write a 3MF (one object) that Bambu Studio / OrcaSlicer open
        directly."""
        from pipeline.three_mf import write_3mf

        return write_3mf(
            {self.stats["label"]: self.shape},
            path,
            title="LEGO-style battery holder",
            application="opencode lego_battery_holder",
        )

    def __str__(self) -> str:
        p = self.params
        counts = p["cell_counts"]
        return (
            f"{self.stats['label']}  {p['body_x']}x{p['body_y']}x{p['total_height']}  "
            f"studs {p['stud_cols']}x{p['stud_rows']}  "
            f"cells {sum(counts.values())} "
            f"({', '.join(f'{k} {v}' for k, v in counts.items())})\n{report(self.stats)}"
        )

    @property
    def cells(self) -> list[tuple[float, float, float]]:
        """(x, y, radius) of every cell well, in holder coordinates."""
        return [(x, row["y"], rad)
                for row in self.layout
                for x, rad in zip(row["xs"], row["rs"])]


# --------------------------------------------------------------- geometry ---


def _row_dy(prev: dict, xs: list[float], rs: list[float], gap: float) -> float:
    """Smallest vertical distance that keeps two rows of cells apart.

        dy = max over cell pairs { sqrt((r1 + r2 + gap)^2 - dx^2) }

    A pair that is already further apart horizontally than the sum of the
    radii needs no vertical separation at all, so the square root is
    clamped at zero.
    """
    dy = 0.0
    for x1, r1 in zip(prev["xs"], prev["rs"]):
        for x2, r2 in zip(xs, rs):
            need = (r1 + r2 + gap) ** 2 - (x2 - x1) ** 2
            dy = max(dy, math.sqrt(max(need, 0.0)))
    return dy


def _place_row(spec: list[str], gap: float, dia: dict[str, float],
               clear: float) -> tuple[list[float], list[float]]:
    """Centre one row of cells and return its (x, radius) pairs."""
    rs = [(dia[k] + 2 * clear) / 2 for k in spec]
    total = sum(2 * r for r in rs) + gap * (len(rs) - 1)
    xs, x = [], -total / 2
    for r in rs:
        xs.append(x + r)
        x += 2 * r + gap
    return xs, rs


def _rows(specs: list[list[str]], gaps: list[float], dia: dict[str, float],
          clear: float, gap: float) -> list[dict]:
    rows: list[dict] = []
    y = 0.0
    for spec, g in zip(specs, gaps):
        xs, rs = _place_row(spec, g, dia, clear)
        dy = 0.0 if not rows else _row_dy(rows[-1], xs, rs, gap)
        y += dy
        rows.append({"kind": spec, "xs": xs, "rs": rs, "y": y, "dy": dy, "gap": g})
    return rows


def _height(rows: list[dict]) -> float:
    """Overall height of the block of cells."""
    top = rows[0]["y"] - max(rows[0]["rs"])
    bot = rows[-1]["y"] + max(rows[-1]["rs"])
    return bot - top


def _optimize(specs: list[list[str]], dia: dict[str, float], clear: float,
               gap: float, usable_x: float) -> tuple[list[dict], float]:
    """Search each row's in-row wall thickness for the shortest block.

    The search keeps the block left-right symmetric (the rows stay
    centred) and only accepts a wall thickness that keeps the row inside
    the usable width.
    """
    gaps = [gap] * len(specs)
    best = _height(_rows(specs, gaps, dia, clear, gap))
    candidates = [round(gap + 0.05 * k, 2) for k in range(0, 61)]
    for _ in range(6):
        improved = False
        for i, spec in enumerate(specs):
            for g in candidates:
                xs, rs = _place_row(spec, g, dia, clear)
                if max(abs(x + r) for x, r in zip(xs, rs)) > usable_x / 2 + 1e-9:
                    continue
                trial = list(gaps)
                trial[i] = g
                h = _height(_rows(specs, trial, dia, clear, gap))
                if h < best - 1e-9:
                    best, gaps, improved = h, trial, True
        if not improved:
            break
    return _rows(specs, gaps, dia, clear, gap), best


# ------------------------------------------------------------------ build ---


def lego_battery_holder(
    stud_cols: int = 3,
    stud_rows: int = 3,
    *,
    cell_clear: float = 0.15,
    cell_gap: float = 1.0,
    notch_dia: float = 16.0,
    notch_depth: float = 5.0,
    notch_relief: float = 0.0,
    notch_relief_dia: float = 17.6,
    stud_pitch: float = 25.0,
    stud_dia: float = 15.0,
    stud_height: float = 10.0,
    well_depth: float = 10.0,
    separator: float = 4.5,
    wall: float = 2.0,
    corner_radius: float = 6.0,
    cell_dia: dict[str, float] | None = None,
    label: str = "lego_battery_holder",
) -> LegoBatteryHolder:
    """Build a LEGO-style battery holder.

    stud_cols/rows   size of the stud grid it plugs onto; the footprint is
                     one stud pitch per cell of that grid
    cell_clear       radial clearance around a cell (well = cell + 2x)
    cell_gap         wall thickness between two neighbouring wells
    notch_dia        diameter of the socket that grips a stud
    notch_depth      how deep the socket is (the part rides on the studs
                     when the studs are taller than this)
    notch_relief     extra depth of a wider relief bore above the socket
    notch_relief_dia diameter of that relief bore
    stud_pitch       centre distance of the baseplate studs
    stud_dia         diameter of the baseplate studs
    stud_height      how far the studs stand above the plate - only used to
                     report how high the holder rides
    well_depth       depth of a cell well
    separator        solid floor between the sockets and the wells
    wall             material between the outermost well and the outline
    corner_radius    rounding of the four outline corners
    cell_dia         override of the cell diameters (mm), keyed "AA"/"AAA"

    Raises PartError if the result is not one watertight solid.
    """
    if stud_cols < 1 or stud_rows < 1:
        raise ValueError(f"stud_cols/stud_rows must be >= 1, got "
                         f"{stud_cols}x{stud_rows}")
    for name, v in (("cell_clear", cell_clear), ("cell_gap", cell_gap),
                    ("notch_dia", notch_dia), ("notch_depth", notch_depth),
                    ("notch_relief", notch_relief), ("notch_relief_dia",
                                                    notch_relief_dia),
                    ("stud_pitch", stud_pitch), ("stud_dia", stud_dia),
                    ("well_depth", well_depth), ("separator", separator),
                    ("wall", wall)):
        if v < 0:
            raise ValueError(f"{name} must be >= 0, got {v}")
    if notch_dia <= 0 or stud_pitch <= 0 or stud_dia <= 0:
        raise ValueError("notch_dia, stud_pitch and stud_dia must be > 0")
    if notch_dia <= stud_dia:
        raise ValueError(f"a {notch_dia:g}mm socket cannot grip a "
                         f"{stud_dia:g}mm stud")
    if corner_radius < 0:
        raise ValueError(f"corner_radius must be >= 0, got {corner_radius}")

    dia = dict(CELL_DIA if cell_dia is None else cell_dia)
    body_x = stud_cols * stud_pitch
    body_y = stud_rows * stud_pitch
    usable_x = body_x - 2 * wall
    usable_y = body_y - 2 * wall

    # ---- the pyramid of cell rows ---------------------------------------
    # the widest plan that fits the footprint wins
    specs: list[list[str]] = []
    layout: list[dict] = []
    for n_rows in range(9, 0, -1):
        cand = _plan(n_rows)
        rows, h = _optimize(cand, dia, cell_clear, cell_gap, usable_x)
        if h <= usable_y:
            specs, layout = cand, rows
            break
    if not specs:
        raise PartError(
            f"{label}: no cell row fits a {body_x:g}x{body_y:g}mm footprint"
        )

    # centre the block on the holder
    top = layout[0]["y"] - max(layout[0]["rs"])
    bot = layout[-1]["y"] + max(layout[-1]["rs"])
    shift = -(top + bot) / 2
    for r in layout:
        r["y"] += shift

    # ---- the outline ----------------------------------------------------
    total_h = notch_depth + notch_relief + separator + well_depth
    body = (
        cq.Workplane("XY")
        .rect(body_x, body_y)
        .extrude(total_h)
        .edges("|Z")
        .fillet(corner_radius)
    )

    # ---- the cell wells --------------------------------------------------
    for row in layout:
        for x, r in zip(row["xs"], row["rs"]):
            pocket = (
                cq.Workplane("XY")
                .workplane(offset=notch_depth + notch_relief + separator)
                .center(x, row["y"])
                .circle(r)
                .extrude(well_depth + 1)
            )
            body = body.cut(pocket)

    # ---- the sockets onto the studs -------------------------------------
    # the stud grid is centred, exactly like the baseplate's
    socket_xs = [(i - (stud_cols - 1) / 2) * stud_pitch
                 for i in range(stud_cols)]
    socket_ys = [(j - (stud_rows - 1) / 2) * stud_pitch
                 for j in range(stud_rows)]
    for x in socket_xs:
        for y in socket_ys:
            socket = (
                cq.Workplane("XY")
                .workplane(offset=-1)
                .center(x, y)
                .circle(notch_dia / 2)
                .extrude(notch_depth + 1)
            )
            body = body.cut(socket)
            if notch_relief > 0:
                relief = (
                    cq.Workplane("XY")
                    .workplane(offset=notch_depth)
                    .center(x, y)
                    .circle(notch_relief_dia / 2)
                    .extrude(notch_relief)
                )
                body = body.cut(relief)

    stats = verify(body, label=label)

    counts: dict[str, int] = {}
    for row in layout:
        for k in row["kind"]:
            counts[k] = counts.get(k, 0) + 1

    params = dict(
        stud_cols=stud_cols, stud_rows=stud_rows,
        body_x=body_x, body_y=body_y, total_height=total_h,
        notch_depth=notch_depth, notch_relief=notch_relief,
        notch_dia=notch_dia, separator=separator, well_depth=well_depth,
        wall=wall, corner_radius=corner_radius,
        cell_clear=cell_clear, cell_gap=cell_gap,
        stud_pitch=stud_pitch, stud_dia=stud_dia, stud_height=stud_height,
        socket_xs=socket_xs, socket_ys=socket_ys,
        # how high the holder rides on studs taller than its socket
        ride_height=max(0.0, stud_height - notch_depth),
        plan=[_describe(r["kind"]) for r in layout],
        cell_counts=counts,
        block_height=_height(layout),
    )
    return LegoBatteryHolder(body, stats, params, layout)


# ----------------------------------------------------------------- checks ---


def t_cell_counts_follow_the_plan():
    """The number of each cell size must be what the row plan asks for."""
    p = lego_battery_holder()
    counts = p.params["cell_counts"]
    assert counts == {"AA": 14, "AAA": 10}, counts
    assert sum(counts.values()) == 24, counts
    assert p.stats["solids"] == 1


def t_default_layout():
    """The default build sits on a 3x3 stud grid with a 5 row pyramid."""
    p = lego_battery_holder()
    assert (p.params["body_x"], p.params["body_y"]) == (75.0, 75.0), p.params
    assert p.params["total_height"] == 19.5, p.params
    assert p.params["plan"] == ["4xAA", "3xAA+2xAAA", "6xAAA",
                                "3xAA+2xAAA", "4xAA"], p.params["plan"]


def t_no_two_cells_overlap():
    """No two wells may touch - there must be a wall between them."""
    p = lego_battery_holder()
    cells = p.cells
    worst = min(
        math.hypot(a[0] - b[0], a[1] - b[1]) - a[2] - b[2]
        for a, b in itertools.combinations(cells, 2)
    )
    assert worst >= 0.8, worst


def t_plan_is_symmetric():
    """The block of wells is symmetric about both axes of the holder."""
    p = lego_battery_holder()
    cells = p.cells
    for x, y, r in cells:
        assert any(abs(abs(xx) - abs(x)) < 1e-6 and abs(yy - y) < 1e-6
                   for xx, yy, _ in cells), (x, y)
        assert any(abs(abs(xx) - abs(x)) < 1e-6 and abs(yy + y) < 1e-6
                   for xx, yy, _ in cells), (x, y)


def t_rides_on_taller_studs():
    """A socket shallower than the stud means the holder rides up by the
    difference - the stud rests on the bottom of its socket, it does not
    have to be swallowed."""
    p = lego_battery_holder(stud_height=10.0)
    assert p.params["ride_height"] == 5.0, p.params
    q = lego_battery_holder(stud_height=5.0)
    assert q.params["ride_height"] == 0.0, q.params


def t_sockets_sit_on_the_stud_grid():
    """Every socket must be over a stud of the baseplate, and the grid of
    sockets must be centred - also when the count is even."""
    p = lego_battery_holder(stud_cols=3, stud_rows=3)
    assert p.params["socket_xs"] == [-25.0, 0.0, 25.0], p.params["socket_xs"]
    assert p.params["socket_ys"] == [-25.0, 0.0, 25.0], p.params["socket_ys"]
    assert p.params["notch_dia"] > p.params["stud_dia"], p.params

    q = lego_battery_holder(stud_cols=3, stud_rows=4)
    assert q.params["socket_ys"] == [-37.5, -12.5, 12.5, 37.5], q.params["socket_ys"]
    # centred: the sockets sit symmetrically about the holder centre
    assert abs(q.params["socket_ys"][0] + q.params["socket_ys"][-1]) < 1e-9


def t_wells_stay_inside_the_outline():
    """The outermost well must keep the requested wall of material."""
    p = lego_battery_holder()
    for x, y, r in p.cells:
        assert abs(x) + r <= p.params["body_x"] / 2 - p.params["wall"] + 1e-6, (x, y)
        assert abs(y) + r <= p.params["body_y"] / 2 - p.params["wall"] + 1e-6, (x, y)


def t_scales():
    """A bigger stud grid gives a bigger part."""
    a = lego_battery_holder(stud_cols=3, stud_rows=3).stats["volume"]
    b = lego_battery_holder(stud_cols=3, stud_rows=4).stats["volume"]
    c = lego_battery_holder(stud_cols=4, stud_rows=4).stats["volume"]
    assert b > a, (a, b)
    assert c > b, (b, c)


def t_rejects_bad_input():
    for kw in ({"stud_cols": 0}, {"stud_rows": 0}, {"notch_dia": 0.0},
               {"cell_gap": -1.0}, {"wall": -1.0}, {"corner_radius": -1.0},
               {"notch_dia": 10.0}):
        try:
            lego_battery_holder(**kw)
        except ValueError:
            continue
        raise AssertionError(f"{kw} should raise ValueError")


def t_watertight():
    """The holder must be one closed solid - it is printed as one piece."""
    p = lego_battery_holder()
    assert p.stats["solids"] == 1 and p.stats["shells"] == 1, p.stats


# ------------------------------------------------------------------ demo ----


def demo(outdir: str = "out") -> list[Path]:
    """Render this generator's showcase part into `outdir`."""
    from pipeline.render import render

    p = lego_battery_holder()
    print(p)
    return render(p, "lego_battery_holder", views=("iso", "top"),
                  edges=30, outdir=outdir)
