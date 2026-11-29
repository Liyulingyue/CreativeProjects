"""Render every generator's showcase part.

    python -m checks.demo [outdir]

Each generator in `examples/` exposes a `demo(outdir)` function that
renders its own showcase.  This runner discovers them by convention, so
a new generator needs no registration here.

The default output directory is `out/`.
"""
from __future__ import annotations

import sys
from pathlib import Path

from ._discover import generators


def main(outdir: str | Path = "out") -> int:
    out = Path(outdir)
    out.mkdir(parents=True, exist_ok=True)
    for mod in generators():
        name = mod.__name__.rsplit(".", 1)[-1]
        print(f"=== {name} ===")
        written = mod.demo(str(out))
        for f in written or ():
            print("   ", f)
        print()
    print(f"outputs in: {out}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1] if len(sys.argv) > 1 else "out"))
