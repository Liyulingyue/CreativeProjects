"""lego_baseplate - a LEGO-style studded baseplate.

    from examples.lego_baseplate import lego_baseplate
    p = lego_baseplate(plate=225.0, thickness=5.0, pitch=25.0,
                       stud_dia=15.0, stud_height=10.0)
    p.save("baseplate.stl")
    print(p)

What it makes
-------------
A square base plate with a regular grid of cylindrical studs on top - the
shape every LEGO plate has, but with the dimensions you choose.  The default
build is a 225 x 225 mm plate, 5 mm thick, carrying a 9 x 9 grid of
15 mm studs standing 10 mm proud of the surface (25 mm pitch).

Design notes
------------
* **Stud grid is centred.**  The n x n studs are laid out symmetrically about
  the plate centre, so the border between the outermost stud and the plate
  edge is the same on all four sides.  A 225 mm plate on a 25 mm pitch gives
  9 studs per axis with a 5 mm border.
* **The fillet is not decoration.**  A stud that meets the plate at a sharp
  90 deg edge is a stress riser and a nozzle trap; the concave fillet at the
  root adds material (it is a real fillet, not a chamfer) and lets the head
  start the next layer without a blob.
* **The top chamfer** is what makes the stud read as a LEGO stud and gives
  the nozzle a clean edge to start the top face on.
* **Everything is optional.**  Set fillet_base=0 / chamfer_top=0 for the raw
  shape, corner_radius>0 for rounded plate corners.

Coordinate convention: the plate bottom sits on z=0, the plate top on
z=thickness, the studs run from there to z=thickness+stud_height.
"""
from __future__ import annotations

import math
from dataclasses import dataclass, field
from pathlib import Path

import cadquery as cq
from cadquery.selectors import BoxSelector, TypeSelector

from pipeline.core import PartError, report, verify


@dataclass
class LegoBaseplate:
    shape: cq.Workplane
    stats: dict
    params: dict = field(default_factory=dict)

    def save(self, path) -> None:
        cq.exporters.export(self.shape, str(path))

    def save_3mf(self, path: "str | Path" = "out/lego_baseplate.3mf") -> Path:
        """Write a 3MF (one object) that Bambu Studio / OrcaSlicer open
        directly - handy because those slicers get the scale and the
        orientation right without any import settings."""
        from pipeline.three_mf import write_3mf

        return write_3mf(
            {self.stats["label"]: self.shape},
            path,
            title="LEGO-style baseplate",
            application="opencode lego_baseplate",
        )

    def __str__(self) -> str:
        p = self.params
        return (
            f"{self.stats['label']}  {p['plate']}x{p['plate']}x{p['thickness']}  "
            f"studs {p['n_x']}x{p['n_y']}  pitch {p['pitch']}  "
            f"dia {p['stud_dia']}  h {p['stud_height']}  "
            f"total h {p['total_height']}\n{report(self.stats)}"
        )

    @property
    def stud_positions(self) -> list[tuple[float, float]]:
        """(x, y) centre of every stud, in plate coordinates."""
        p = self.params
        xs = [(i - (p["n_x"] - 1) / 2) * p["pitch"] for i in range(p["n_x"])]
        ys = [(j - (p["n_y"] - 1) / 2) * p["pitch"] for j in range(p["n_y"])]
        return [(x, y) for x in xs for y in ys]


def _fit_count(span: float, pitch: float, radius: float, n: int | None) -> int:
    """How many studs fit across `span` on `pitch`, keeping a real border.

    A stud of radius `radius` sits on a pitch lattice; the outermost stud
    edge must stay inside the plate edge, otherwise the plate loses its
    border (and the stud overhangs into air).
    """
    if n is None:
        n = max(1, int(round(span / pitch)))
    while n > 1 and (n - 1) * pitch / 2 + radius > span / 2 - 0.5:
        n -= 1
    if (n - 1) * pitch / 2 + radius > span / 2 - 0.5:
        raise PartError(
            f"a {2 * radius:g}mm stud does not fit on a {span:g}mm span "
            f"with a {pitch:g}mm pitch"
        )
    return n


def _fillet_volume(radius: float, fillet: float) -> float:
    """Material added by the concave fillet at the root of one stud.

    The fillet surface is a torus of tube radius `fillet` tangent to the
    plate top and to the stud wall.  In the radial half-plane the added
    region is the square of side `fillet` at the corner minus the quarter
    disc inscribed in it, revolved about the stud axis:

        area      = f^2 (1 - pi/4)
        first moment about the axis = (r + f) * area - f^3/6
        volume    = 2 pi * that
    """
    f = fillet
    area = f * f * (1.0 - math.pi / 4.0)
    moment = (radius + f) * area - f ** 3 / 6.0
    return 2.0 * math.pi * moment


def _chamfer_volume(radius: float, chamfer: float) -> float:
    """Material removed by the 45 deg chamfer on top of one stud.

    The chamfer turns the top `c` mm of the cylinder into a frustum that
    tapers from `radius` to `radius - c`, so the net loss is the full
    cylinder slice minus that frustum:

        pi r^2 c - (pi c / 3)(r^2 + r(r-c) + (r-c)^2) = pi c^2 (r - c/3)

    Note this is much smaller than the frustum itself - the chamfer only
    shaves the outer corner off.
    """
    c = chamfer
    return math.pi * c * c * (radius - c / 3.0)


def _analytic_volume(
    plate: float,
    thickness: float,
    n_studs: int,
    radius: float,
    stud_height: float,
    chamfer: float,
    fillet: float,
    corner_radius: float,
) -> float:
    """Exact material volume of the finished part."""
    area = plate * plate
    if corner_radius > 0:
        area -= (4.0 - math.pi) * corner_radius ** 2
    v = area * thickness

    per_stud = math.pi * radius ** 2 * stud_height
    if chamfer > 0:
        per_stud -= _chamfer_volume(radius, chamfer)
    if fillet > 0:
        per_stud += _fillet_volume(radius, fillet)
    return v + n_studs * per_stud


def _circles_at_z(shape: cq.Workplane, z: float, radius: float,
                  reach: float) -> cq.Workplane:
    """Every circular edge of the given radius whose centre sits at height `z`.

    The radius filter matters: with rounded plate corners there are more
    circles at the same height (the corner arcs), and those must not be
    filleted or chamfered along with the studs.
    """
    tol = 1e-3
    sel = (
        BoxSelector((-reach, -reach, z - tol), (reach, reach, z + tol))
        & TypeSelector("CIRCLE")
    )
    edges = [e for e in shape.edges(sel).vals() if abs(e.radius() - radius) < 1e-3]
    if not edges:
        raise PartError(
            f"no circular edge of radius {radius:g} found at z={z:g} - "
            f"the stud grid was not built as expected"
        )
    return shape.newObject(edges)


def lego_baseplate(
    plate: float = 225.0,
    thickness: float = 5.0,
    pitch: float = 25.0,
    stud_dia: float = 15.0,
    stud_height: float = 10.0,
    *,
    n_x: int | None = None,
    n_y: int | None = None,
    chamfer_top: float = 1.0,
    fillet_base: float = 1.2,
    corner_radius: float = 0.0,
    label: str = "lego_baseplate",
) -> LegoBaseplate:
    """Build a LEGO-style studded baseplate.

    plate        edge length of the square base plate
    thickness    plate thickness (the "ground" height)
    pitch        centre-to-centre distance of the stud grid
    stud_dia     diameter of each stud
    stud_height  how far a stud stands above the plate surface
    n_x / n_y    grid size; derived from `plate` and `pitch` when omitted
    chamfer_top  45 deg chamfer on the stud top edge (0 disables it)
    fillet_base  concave fillet where a stud meets the plate (0 disables it)
    corner_radius rounding of the four plate corners (0 keeps them square)

    Raises PartError if the result is not one watertight solid or if its
    volume disagrees with the analytic value.
    """
    for name, v in (("plate", plate), ("thickness", thickness), ("pitch", pitch),
                    ("stud_dia", stud_dia), ("stud_height", stud_height)):
        if v <= 0:
            raise ValueError(f"{name} must be > 0, got {v}")
    if chamfer_top < 0 or fillet_base < 0 or corner_radius < 0:
        raise ValueError("chamfer_top / fillet_base / corner_radius must be >= 0")

    r = stud_dia / 2.0
    n_x = _fit_count(plate, pitch, r, n_x)
    n_y = _fit_count(plate, pitch, r, n_y)

    # the chamfer must not eat the whole stud top, and the fillet must not
    # swallow the stud or collide with its neighbours
    if chamfer_top >= r:
        raise ValueError(f"chamfer_top {chamfer_top:g} is too big for a "
                         f"{stud_dia:g}mm stud")
    if fillet_base >= r:
        raise ValueError(f"fillet_base {fillet_base:g} is too big for a "
                         f"{stud_dia:g}mm stud")
    if 2 * fillet_base > pitch - stud_dia:
        raise ValueError(
            f"fillet_base {fillet_base:g} makes neighbouring studs touch "
            f"on a {pitch:g}mm pitch with {stud_dia:g}mm studs"
        )
    if fillet_base >= stud_height:
        raise ValueError("fillet_base must be shorter than stud_height")
    if corner_radius > plate / 2:
        raise ValueError("corner_radius must be smaller than half the plate")

    # ---- the plate ------------------------------------------------------
    if corner_radius > 0:
        base = (
            cq.Workplane("XY")
            .rect(plate, plate)
            .extrude(thickness)
            .edges("|Z")
            .fillet(corner_radius)
        )
    else:
        base = cq.Workplane("XY").box(
            plate, plate, thickness, centered=(True, True, False)
        )

    # ---- the studs ------------------------------------------------------
    xs = [(i - (n_x - 1) / 2) * pitch for i in range(n_x)]
    ys = [(j - (n_y - 1) / 2) * pitch for j in range(n_y)]
    studs = (
        cq.Workplane("XY")
        .workplane(offset=thickness)
        .pushPoints([(x, y) for x in xs for y in ys])
        .circle(r)
        .extrude(stud_height)
    )

    shape = base.union(studs)

    # ---- cosmetic + printability ---------------------------------------
    if fillet_base > 0:
        shape = _circles_at_z(shape, thickness, r, plate).fillet(fillet_base)
    if chamfer_top > 0:
        shape = _circles_at_z(
            shape, thickness + stud_height, r, plate
        ).chamfer(chamfer_top)

    # ---- verify ---------------------------------------------------------
    expected = _analytic_volume(
        plate, thickness, n_x * n_y, r, stud_height,
        chamfer_top, fillet_base, corner_radius,
    )
    stats = verify(shape, expected, label=label)

    params = dict(
        plate=plate, thickness=thickness, pitch=pitch,
        stud_dia=stud_dia, stud_height=stud_height,
        n_x=n_x, n_y=n_y,
        chamfer_top=chamfer_top, fillet_base=fillet_base,
        corner_radius=corner_radius,
        total_height=thickness + stud_height,
    )
    return LegoBaseplate(shape, stats, params)


def t_chamfer_removes_material():
    """A chamfer on the stud top cuts the corner off, so it removes."""
    plain = lego_baseplate(chamfer_top=0.0).stats["volume"]
    chamfered = lego_baseplate(chamfer_top=1.0).stats["volume"]
    assert chamfered < plain, (plain, chamfered)


def t_corner_radius_not_touched_by_fillet():
    """The rounded corner arcs must not be filleted along with the studs -
    they are circles at the same height but a different radius."""
    p = lego_baseplate(corner_radius=6.0, fillet_base=1.2, chamfer_top=1.0)
    q = lego_baseplate(corner_radius=0.0, fillet_base=1.2, chamfer_top=1.0)
    # the only difference may be the material the rounded corners remove
    removed = (4 - math.pi) * 6.0 ** 2 * 5.0
    assert abs((q.stats["volume"] - p.stats["volume"]) - removed) < 1e-3, (
        q.stats["volume"] - p.stats["volume"], removed)


def t_default_layout():
    """The default build is a 225x225 plate with a 9x9 grid of studs."""
    p = lego_baseplate()
    assert p.params["n_x"] == 9 and p.params["n_y"] == 9, p.params
    assert p.params["total_height"] == 15.0, p.params
    assert p.stats["solids"] == 1


def t_fillet_adds_material():
    """A fillet at the root of a stud is concave, so it ADDS material."""
    plain = lego_baseplate(fillet_base=0.0).stats["volume"]
    filleted = lego_baseplate(fillet_base=1.2).stats["volume"]
    assert filleted > plain, (plain, filleted)


def t_rejects_bad_input():
    for kw in ({"plate": 0.0}, {"thickness": -1.0}, {"pitch": 0.0},
               {"stud_dia": 0.0}, {"stud_height": 0.0}):
        try:
            lego_baseplate(**kw)
        except ValueError:
            continue
        raise AssertionError(f"{kw} should raise ValueError")
    for kw in ({"chamfer_top": 9.0}, {"fillet_base": 9.0},
               {"fillet_base": 6.0}, {"corner_radius": 200.0}):
        try:
            lego_baseplate(**kw)
        except ValueError:
            continue
        raise AssertionError(f"{kw} should raise ValueError")


def t_scales():
    """A bigger plate must give a bigger part."""
    a = lego_baseplate(plate=225.0).stats["volume"]
    b = lego_baseplate(plate=300.0).stats["volume"]
    assert b > a, (a, b)


def t_stud_grid_centred():
    """The stud grid must be symmetric about the plate centre on both axes."""
    p = lego_baseplate()
    xs = sorted({round(x, 6) for x, _ in p.stud_positions})
    ys = sorted({round(y, 6) for _, y in p.stud_positions})
    assert abs(xs[0] + xs[-1]) < 1e-9, xs
    assert abs(ys[0] + ys[-1]) < 1e-9, ys
    # 25mm pitch between neighbours
    for a, b in zip(xs, xs[1:]):
        assert abs((b - a) - 25.0) < 1e-9, (a, b)


def t_studs_inside_plate():
    """No stud may overhang the plate edge."""
    p = lego_baseplate()
    r = p.params["stud_dia"] / 2
    for x, y in p.stud_positions:
        assert abs(x) + r <= p.params["plate"] / 2 + 1e-9, (x, y)


def t_volume_matches():
    """Every combination of the optional features must hit the analytic
    volume exactly - the chamfer removes a sliver and the fillet adds one,
    so a wrong sign anywhere shows up here."""
    for cr in (0.0, 6.0):
        for fl in (0.0, 1.2):
            for ch in (0.0, 1.0):
                p = lego_baseplate(corner_radius=cr, fillet_base=fl,
                                   chamfer_top=ch)
                assert abs(p.stats["ratio"] - 1.0) < 1e-6, (cr, fl, ch, p.stats)


# ---------------------------------------------------------------- demo ----

def demo(outdir: str = "out") -> list[Path]:
    """Render this generator's showcase part into `outdir`."""
    from pipeline.render import render

    p = lego_baseplate()
    print(p)
    return render(p, "lego_baseplate", views=("iso", "front", "top"),
                  edges=30, outdir=outdir)
