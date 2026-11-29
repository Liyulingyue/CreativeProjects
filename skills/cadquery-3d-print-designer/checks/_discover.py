"""Discovery of the generators in `examples/`.

    python -m checks.selftest     # run each generator's own checks
    python -m checks.demo         # render each generator's showcase

The `checks/` package exists so that `examples/` can contain nothing but
self-contained generators.  A generator file carries:

* the generator itself,
* its own checks, as module-level `t_*` functions,
* a `demo(outdir)` function that renders its showcase.

Nothing here knows the list of generators - it is discovered by
convention, so adding a generator means adding one file and touching
nothing else.

This layer sits *above* both `examples/` and `pipeline/`: it is the only
place that knows about both.
"""
from __future__ import annotations

import importlib
import pkgutil
from pathlib import Path
from types import ModuleType

EXAMPLES_DIR = Path(__file__).resolve().parent.parent / "examples"


def generators() -> list[ModuleType]:
    """Every generator module in `examples/`, in alphabetical order.

    A module counts as a generator when it exposes a `demo()` function -
    that is the convention, and it is what keeps a helper module from
    being picked up by accident.
    """
    mods: list[ModuleType] = []
    for info in pkgutil.iter_modules([str(EXAMPLES_DIR)]):
        mod = importlib.import_module(f"examples.{info.name}")
        if hasattr(mod, "demo"):
            mods.append(mod)
    return mods


def checks_of(mod: ModuleType) -> list[tuple[str, object]]:
    """The generator's own checks, as (name, callable) pairs.

    A check is any module-level callable whose name starts with `t_`.
    """
    out = [
        (name, getattr(mod, name))
        for name in sorted(vars(mod))
        if name.startswith("t_") and callable(getattr(mod, name))
    ]
    return out
