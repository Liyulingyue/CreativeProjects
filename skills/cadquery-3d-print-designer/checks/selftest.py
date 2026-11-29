"""Run every generator's own checks.

    python -m checks.selftest

Each generator in `examples/` carries its own `t_*` check functions.  This
runner discovers them by convention - there is no list to maintain, so a
new generator needs no registration here.

A generator without checks is a liability: the next person to touch it
has no way to know what "correct" looked like.  A generator that exposes
no `t_*` function is reported as such rather than silently passing.
"""
from __future__ import annotations

import sys

from pipeline._testing import Results

from ._discover import checks_of, generators


def main() -> int:
    r = Results()
    for mod in generators():
        name = mod.__name__.rsplit(".", 1)[-1]
        checks = checks_of(mod)
        print(name)
        if not checks:
            print("  !!   no checks - a generator without checks is a liability")
            r.failures.append(f"{name}: no checks")
            print()
            continue
        for case, fn in checks:
            r.check(f"{name}.{case}", fn)
        print()
    return r.report()


if __name__ == "__main__":
    sys.exit(main())
