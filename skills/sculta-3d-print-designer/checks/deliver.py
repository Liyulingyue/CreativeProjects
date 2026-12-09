"""交付关：把配方导成能直接进切片器的 .3mf。

三道关里最容易糊弄过去的就是这一关 —— 丢个 STL 给人家，
人家还得自己猜打印机、猜材料、猜朝向。

``sculta-print export`` 写出的 3MF 带完整切片器元数据：
  Metadata/model_settings.config   每件 extruder 分配
  Metadata/project_settings.config 耗材颜色/类型/温度
  Metadata/plate_1.json            排版
  Metadata/Slic3r_PE_model.config  Prusa
  Metadata/plate_1.png             缩略图

配方头部写 ``# deliver: bambu_p1s, PLA`` 的才导 —— 没写的不猜。
"""

from __future__ import annotations

import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from checks import _discover  # noqa: E402
from pipeline import sculta  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
EXAMPLES = ROOT / "examples"


def main(outdir: str | Path = "out") -> int:
    out = Path(outdir)
    out.mkdir(parents=True, exist_ok=True)

    if sculta.find_print() is None:
        print("sculta-print 没装，跳过 .3mf 交付（装法见 README）")
        return 0

    examples = _discover.discover()
    todo = [ex for ex in examples if ex.delivers()[0]]
    if not todo:
        print("没有配方声明 # deliver:，没什么可交付的")
        return 0

    failed = 0
    for ex in todo:
        printer, material = ex.delivers()
        parts = list(ex.expects()) or [ex.name]
        for part in parts:
            stl = out / f"{ex.name}_{part}.stl"
            mf = out / f"{ex.name}_{part}.3mf"
            try:
                sculta.run_eval(ex.path, out=stl, only=part)
                report = sculta.print_export(
                    stl,
                    mf,
                    printer=printer,
                    material=material,
                )
            except sculta.ScultaError as exc:
                failed += 1
                print(f"  FAIL  {ex.name}/{part}: {exc}")
                continue
            size = report.get("bytes") or (mf.stat().st_size if mf.exists() else 0)
            print(f"  ok    {ex.name}/{part} -> {mf} ({size} bytes, {printer}/{material})")

    print()
    if failed:
        print(f"{failed} 个件交付失败")
        return 1
    print(f"交付了 {len(todo)} 个配方的 .3mf")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
