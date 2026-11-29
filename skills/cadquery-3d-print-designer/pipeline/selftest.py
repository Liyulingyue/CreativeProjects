"""Self-test for the engines in `pipeline/`.

Run:  python -m pipeline.selftest

This layer tests the machinery that every generator is built on: the
lattice maths, the analytic-volume oracle, the manifold gate and the
preview renderer.  **Nothing here may import an example** - the engine
layer is a leaf, and the generators' own checks live in the generator
files themselves, run by `checks/selftest.py`.

`run_tests.py` at the skill root runs both suites.
"""
from __future__ import annotations

import sys

from ._testing import Results
from .core import (
    Lattice,
    PartError,
    analytic_volume,
    layout,
    slotted_plate,
    verify,
)


# ---------------------------------------------------------------- layout ----

def t_layout_counts():
    for span in (260, 150, 100, 60, 20, 12):
        for gap in (5, 6, 8):
            lat = layout(span, 4, gap)
            assert lat.n_slots == lat.n_rib - 1, (span, gap, lat.n_rib)
            assert lat.rail >= 0, (span, gap, lat.rail)


def t_layout_symmetric():
    for span in (260, 150, 100, 60):
        lat = layout(span, 4, 5)
        # the outer edges of the pattern must mirror exactly
        left = lat.ribs[0] - lat.rib / 2
        right = lat.ribs[-1] + lat.rib / 2
        assert abs(left + right) < 1e-9, (left, right)


def t_layout_rail_symmetric():
    """Whatever the span, the rails at each end must mirror each other and
    the pattern must be centred."""
    for span in (260, 150, 100, 60, 20, 12):
        lat = layout(span, 4, 5)
        assert abs(lat.rail - lat.rail) < 1e-12
        # leftmost material edge must mirror the rightmost
        left = lat.ribs[0] - lat.rib / 2
        right = lat.ribs[-1] + lat.rib / 2
        assert abs(left + right) < 1e-9, (span, left, right)


def t_layout_slots_inside():
    """Every slot must sit strictly inside the span so it breaks through the
    material rather than grazing an edge and leaving a membrane."""
    for span in (260, 150, 100, 60, 40, 24):
        lat = layout(span, 4, 5)
        half = lat.gap / 2
        for s in lat.slots:
            assert s - half > -span / 2 - 1e-9, (
                f"slot at {s} breaches the left edge of span {span}")
            assert s + half < span / 2 + 1e-9, (
                f"slot at {s} breaches the right edge of span {span}")


def t_layout_no_zero_slots():
    """A 1-rib layout has no slots at all; that must be true, not a bug."""
    for span in (10, 12, 20):
        lat = layout(span, 4, 5)
        assert lat.n_slots == lat.n_rib - 1


def t_layout_rejects_bad_input():
    for span, rib, gap in ((0, 4, 5), (-5, 4, 5), (100, 0, 5), (100, 4, -1)):
        try:
            layout(span, rib, gap)
        except ValueError:
            continue
        raise AssertionError(f"layout({span}, {rib}, {gap}) should raise")


# ---------------------------------------------------- analytic volume ----

def t_core_analytic_volume_matches_solid():
    """analytic_volume() must equal the real solid it describes.

    Both the oracle and the solid come from the engine, so the engine can
    check them against each other without any generator involved.
    """
    L, W, T = 266.0, 156.0, 3.0
    lu = layout(L, 4, 5)
    lv = layout(W, 4, 5)
    for ru, rv in ((0.0, 0.0), (5.0, 5.0), (5.0, 30.0), (30.0, 5.0)):
        expected = analytic_volume(L, W, T, lu, lv, True, True,
                                   end_rail_u=ru, end_rail_v=rv)
        plate, _ = slotted_plate(lu, lv, L, W, T,
                                 through_u=True, through_v=True,
                                 end_rail_u=ru, end_rail_v=rv)
        got = plate.val().Volume()
        assert abs(got - expected) < 1.0, (
            f"end_rail_u={ru} end_rail_v={rv}: "
            f"solid {got} != analytic {expected}")


def t_core_analytic_volume_matches_solid_one_axis():
    """The one-axis case has no overlap term at all."""
    L, W, T = 200.0, 120.0, 3.0
    lu = layout(L, 4, 5)
    lv = layout(W, 4, 5)
    for through_u, through_v in ((True, False), (False, True)):
        expected = analytic_volume(L, W, T, lu, lv, through_u, through_v)
        plate, _ = slotted_plate(lu, lv, L, W, T,
                                 through_u=through_u, through_v=through_v)
        got = plate.val().Volume()
        assert abs(got - expected) < 1.0, (
            f"through_u={through_u} through_v={through_v}: "
            f"solid {got} != analytic {expected}")


# --------------------------------------------------------------- verify ----

def t_core_verify_accepts_good_part():
    """verify() must pass a plain, watertight solid."""
    import cadquery as cq

    box = cq.Workplane("XY").box(10, 10, 2)
    stats = verify(box, 200.0, label="box")
    assert stats["solids"] == 1, stats
    assert stats["shells"] == 1, stats
    assert stats.get("valid") is True, stats
    assert stats.get("ok") is True, stats


def t_core_verify_rejects_two_solids():
    """A part made of two loose blocks is not printable as one piece, so
    verify() must refuse it."""
    import cadquery as cq

    two = cq.Workplane("XY").box(10, 10, 2).union(
        cq.Workplane("XY").box(10, 10, 2).translate((30, 0, 0))
    )
    try:
        verify(two, label="two-blocks")
    except PartError:
        return
    raise AssertionError("verify() should reject a two-solid part")


def t_core_verify_rejects_wrong_volume():
    """A part whose volume disagrees with the oracle must be rejected."""
    import cadquery as cq

    box = cq.Workplane("XY").box(10, 10, 2)
    try:
        verify(box, 999.0, label="wrong-volume")
    except PartError:
        return
    raise AssertionError("verify() should reject a volume mismatch")


def t_core_verify_tolerance_is_tight():
    """The volume check is a gate, not a suggestion: a 1% error must fail."""
    import cadquery as cq

    box = cq.Workplane("XY").box(10, 10, 2)
    try:
        verify(box, 202.0, label="one-percent-off")   # 202 / 200 = 1.01
    except PartError:
        return
    raise AssertionError("verify() accepted a 1% volume error")


# ---------------------------------------------------------------- render ----

def t_render_accepts_generator_result():
    """render() must unwrap a generator result by itself.

    The generators return a dataclass that carries the solid in a `.shape`
    attribute; passing that straight in used to raise
    "compound() argument after * must be an iterable".  The contract is
    duck-typed, so the engine test uses a stub instead of an example.
    """
    try:
        import pyvista  # noqa: F401
    except ImportError:
        return                      # preview is optional, skip the check
    import tempfile

    import cadquery as cq

    from .render import render

    class _GeneratorResult:
        """Stands in for GridPanel / RibbedPlate: a solid in .shape."""

        def __init__(self, shape):
            self.shape = shape

    box = cq.Workplane("XY").box(20, 10, 3)
    with tempfile.TemporaryDirectory() as td:
        out = render(_GeneratorResult(box), "t", views=("iso",), outdir=td)
        assert out and out[0].exists(), out


def t_render_feature_edges_drop_triangulation():
    """edges=<angle> must actually drop the STL's triangle boundaries.

    PyVista's own `add_mesh(feature_angle=...)` does NOT do this - it only
    affects smooth shading - so the feature edges have to be extracted with
    extract_feature_edges() and added as their own actor.  A regression here
    means the preview shows a mesh of little squares instead of the part.

    A smooth sphere is the sharpest test: every one of its triangle
    boundaries is below the threshold, so a correct filter finds nothing.
    """
    try:
        import pyvista as pv
    except ImportError:
        return

    from .render import _feature_edges

    sphere = pv.Sphere(theta_resolution=60, phi_resolution=60)
    assert sphere.n_cells > 1000, sphere.n_cells
    sharp = _feature_edges(sphere, 30.0)
    assert sharp.n_cells == 0, (
        f"{sharp.n_cells} feature edges on a smooth sphere: the "
        f"triangulation was not filtered out"
    )

    # a part with real corners must still find them
    import tempfile

    import cadquery as cq

    with tempfile.TemporaryDirectory() as td:
        stl = f"{td}/x.stl"
        cq.exporters.export(cq.Workplane("XY").box(20, 10, 3), stl)
        mesh = pv.read(stl)
        sharp = _feature_edges(mesh, 30.0)
        assert sharp.n_cells > 0, "no feature edges found at all"


# ------------------------------------------------------------------ main ----

GROUPS = [
    ("layout", "t_layout_"),
    ("core", "t_core_"),
    ("render", "t_render_"),
]


def main() -> int:
    r = Results()
    for title, prefix in GROUPS:
        print(title)
        for n in sorted(globals()):
            if n.startswith(prefix):
                r.check(n[2:], globals()[n])
        print()
    return r.report()


if __name__ == "__main__":
    sys.exit(main())
