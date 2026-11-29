"""A tiny test harness shared by the two self-test suites.

It lives in `pipeline/` because it is part of the engine layer's own
tooling, and it must stay dependency-free: **nothing here may import an
example**, otherwise `pipeline/` would stop being a leaf.

    from pipeline._testing import Results

    r = Results()
    r.check("layout counts", lambda: layout(100, 4, 5))
    raise SystemExit(r.report())
"""
from __future__ import annotations

import traceback

PASS = "  ok  "
FAIL = " FAIL "


class Results:
    """Collects the outcome of a batch of checks.

    A check is any zero-argument callable.  It passes when it returns
    without raising, and fails when it raises - the message is printed
    under the test name so a failure says what went wrong without a
    traceback wall.
    """

    def __init__(self) -> None:
        self.failures: list[str] = []
        self.passed = 0

    def check(self, name: str, fn) -> None:
        try:
            fn()
        except Exception as e:
            self.failures.append(f"{name}: {e}")
            print(f"{FAIL} {name}\n         {e}")
            if not isinstance(e, AssertionError):
                print("         " + "".join(
                    traceback.format_exception_only(type(e), e)).rstrip())
        else:
            self.passed += 1
            print(f"{PASS} {name}")

    def report(self) -> int:
        """Print the summary and return the process exit code."""
        print()
        if self.failures:
            print(f"{len(self.failures)} FAILED")
            return 1
        print(f"all checks passed ({self.passed})")
        return 0
