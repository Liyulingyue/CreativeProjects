"""把每个配方的展示件渲染到 out/。

用法：
    python -m checks.demo [outdir]
"""

from __future__ import annotations

import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from checks import _discover  # noqa: E402
from pipeline import sculta  # noqa: E402


def main(outdir: str | Path = "out") -> int:
    out = Path(outdir)
    out.mkdir(parents=True, exist_ok=True)
    examples = _discover.discover()
    if not examples:
        print("examples/ 里没有配方")
        return 1

    failed = 0
    for ex in examples:
        expected = ex.expects()
        scene = len(expected) > 1
        try:
            sculta.run_eval(
                ex.path,
                out=out / f"{ex.name}.stl",
                render=out / f"{ex.name}.png",
                view="quad",
                scene=scene,
            )
        except sculta.ScultaError as exc:
            failed += 1
            print(f"  FAIL  {ex.name}: {exc}")
            continue
        print(f"  ok    {ex.name}  ->  {out / f'{ex.name}.stl'}, {out / f'{ex.name}.png'}")

    # 刻漏是四件套，单独看零件看不出机构对不对，额外渲染一张装配图
    try:
        from checks import clepsydra_assembly
    except ImportError:
        clepsydra_assembly = None
    if clepsydra_assembly is not None:
        script = "\n".join(
            line
            for line in clepsydra_assembly.build_script().split("\n")
            if not line.startswith("clearance(")
        )
        try:
            sculta.run_eval(
                script,
                out=out / "clepsydra_assembly.stl",
                render=out / "clepsydra_assembly.png",
                view="quad",
                scene=True,
            )
        except sculta.ScultaError as exc:
            failed += 1
            print(f"  FAIL  clepsydra assembly: {exc}")
        else:
            print(
                f"  ok    clepsydra assembly  ->  "
                f"{out / 'clepsydra_assembly.stl'}, {out / 'clepsydra_assembly.png'}"
            )

    print()
    if failed:
        print(f"{failed} demos failed")
        return 1
    print(f"rendered {len(examples)} showcases into {out}/")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
