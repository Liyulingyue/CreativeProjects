"""跑完全部检查，一个退出码。

    python run_tests.py            # 方法层 + 配方层
    python run_tests.py --no-print # 跳过需要 sculta-print 的检查
"""
from __future__ import annotations

import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent


def main() -> int:
    suites = [
        ("method layer (pipeline/)", [sys.executable, "-m", "pipeline.selftest"]),
        ("recipes (examples/)", [sys.executable, "-m", "checks.selftest"]),
    ]
    failed = []
    for title, cmd in suites:
        print("=" * 70)
        print(title)
        print("=" * 70)
        sys.stdout.flush()
        proc = subprocess.run(cmd, cwd=ROOT)
        if proc.returncode != 0:
            failed.append(title)
        print()
    print("=" * 70)
    if failed:
        print("FAILED:", ", ".join(failed))
        return 1
    print("everything passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
