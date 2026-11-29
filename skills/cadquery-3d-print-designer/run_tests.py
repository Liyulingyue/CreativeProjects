#!/usr/bin/env python3
"""Run every test in the skill.

    .venv/bin/python run_tests.py
    .venv\\Scripts\\python.exe run_tests.py

Three suites, three layers:

    pipeline/selftest.py          the engines: lattice maths, the
                                  analytic-volume oracle, the manifold
                                  gate, the preview renderer
    checks/selftest.py            the generators: each one's own checks,
                                  discovered by convention
    pipeline/three_mf_selftest.py the 3MF round-trip

The suites live apart on purpose.  `pipeline/` is a leaf - it never
imports `examples/` - so a generator bug can never be masked by the
engine it is built on, and the engine can be tested on its own.

Exit code 0 means everything passed.
"""
from __future__ import annotations

import sys
from pathlib import Path

# the skill root must be importable, no matter where this was invoked from
ROOT = Path(__file__).resolve().parent
if str(ROOT) not in sys.path:
    sys.path.insert(0, str(ROOT))


def main() -> int:
    from checks.selftest import main as generator_tests
    from pipeline.selftest import main as engine_tests
    from pipeline.three_mf_selftest import main as three_mf_tests

    print("=" * 70)
    print("engine tests    (pipeline/)")
    print("=" * 70)
    rc = engine_tests()

    print()
    print("=" * 70)
    print("generator tests (examples/, discovered)")
    print("=" * 70)
    rc |= generator_tests()

    print()
    print("=" * 70)
    print("3MF round-trip  (pipeline/)")
    print("=" * 70)
    rc |= three_mf_tests()

    print()
    if rc:
        print("FAILED")
    else:
        print("everything passed")
    return rc


if __name__ == "__main__":
    sys.exit(main())
