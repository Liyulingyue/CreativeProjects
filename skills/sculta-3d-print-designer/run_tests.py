"""跑完全部检查，一个退出码。

    python run_tests.py            # 方法层 + 配方层 + 交付
    python run_tests.py --no-print # 跳过需要 sculta-print 的检查
"""
from __future__ import annotations

import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent


def main() -> int:
    sys.path.insert(0, str(ROOT))
    from pipeline import sculta  # noqa: E402

    # 上游是活的。先把版本摆出来，别让人拿过时的文档去套新的行为。
    v = sculta.version()
    pv = sculta.print_version()
    print(f"Sculta {v or '?'} (本 skill 验证过 {sculta.VERIFIED_SCULTA_VERSION})")
    if pv:
        print(
            f"sculta-print {pv} (本 skill 验证过 {sculta.VERIFIED_PRINT_VERSION})"
        )
    note = sculta.version_note()
    if note:
        print()
        print("!" * 70)
        print(note)
        print("!" * 70)
    print()

    suites = [
        ("method layer (pipeline/)", [sys.executable, "-m", "pipeline.selftest"]),
        ("recipes (examples/)", [sys.executable, "-m", "checks.selftest"]),
        ("delivery (out/*.3mf)", [sys.executable, "-m", "checks.deliver", "out"]),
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
