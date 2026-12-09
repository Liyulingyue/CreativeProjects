"""刻漏的装配检查 —— 机构对不对，逐件检查是看不出来的。

四个零件单独看都合规、水密、能印，但拼在一起可能：
  - 浮子在导流孔里塞不进去；
  - 浮子升到顶时立杆底面撞在棘爪下沿上，升不上去也响不完；
  - 棘爪的座子插进下壶的壁里。

所以这里把四段源码拼成一个脚本，按装配位置摆好，用 ``clearance()``
量关键配对的间距。

装配坐标（框架自身为基准）：
  框架      (0,0,0)
  下壶      (0,0,2.6)   落在底座定位凹坑里（凹坑底 z=2.5，留 0.1 好判读）
  上壶      (0,26,88.1) 坐在楔形托板上（托板顶面 z=88）
  浮子      (0,0,5.6)   搁在导流孔台肩上（壶底 2.5 + 底板 3 = 5.5，留 0.1 好判读）
  浮子到顶  (0,0,35.5)  行程 30mm
"""

from __future__ import annotations

import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from pipeline import sculta  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
EXAMPLES = ROOT / "examples"

# 零件名 -> (源文件, 源文件里的变量名, 装配位移)
PARTS = [
    ("frame", "clepsydra_frame.sculta", "frame", (0, 0, 0)),
    ("cup_low", "clepsydra_cup_lower.sculta", "cup", (0, 0, 2.6)),
    ("cup_top", "clepsydra_cup_upper.sculta", "cup", (0, 24, 88.1)),
    ("float", "clepsydra_float.sculta", "float", (0, 0, 5.7)),
]

# 关键配对：(说明, 甲, 乙, 期望的 clearance 判定)
#   "clear"  = 应该有正间隙
#   "contact" = 应该刚好贴合（棘爪顶在立杆上）
PAIRS = [
    ("浮子在导流孔里的滑动间隙", "float", "cup_low", "clear"),
    ("下壶坐在定位凹坑里", "cup_low", "frame", "clear"),
    ("上壶坐在楔形托板上", "cup_top", "frame", "clear"),
    ("棘爪预压在立杆上（微小相交就是预紧力，也是发声的接触面）", "float", "frame", "press"),
]

FLOAT_TOP = 35.5


def build_script() -> str:
    chunks = ['units("mm")']
    for name, src, var, _ in PARTS:
        text = (EXAMPLES / src).read_text(encoding="utf-8")
        # 两个壶的源文件里都叫 cup，场景按名字去重会丢掉一个。
        # 所以把各自的变量名改掉。
        text = text.replace(f"\n{var} = ", f"\n{name} = ", 1)
        chunks.append(text)
        chunks.append(f"_p_{name} = {name}")
    for name, _, _, (dx, dy, dz) in PARTS:
        chunks.append(f"_asm_{name} = _p_{name} | move({dx}, {dy}, {dz})")
    chunks.append(f"_asm_float_top = _p_float | move(0, 0, {FLOAT_TOP})")
    for _, a, b, _ in PAIRS:
        chunks.append(f"clearance(_asm_{a}, _asm_{b})")
    chunks.append("clearance(_asm_float_top, _asm_frame)")
    chunks.append("clearance(_asm_float_top, _asm_cup_low)")
    return "\n".join(chunks)


def _parse_clearances(text: str) -> dict[str, str]:
    """从观测文本里抠出 clearance 的判定结果。

    观测文本里的行长这样：
        clearance(_asm_float, _asm_frame): CONTACT (min_dist=0.0000, ...)
    """
    out = {}
    for line in text.splitlines():
        if "clearance(" not in line:
            continue
        body = line.split("clearance(")[-1]
        key, rest = body.split("):", 1)
        kind = rest.strip().split()[0]
        out[key.strip().strip("()")] = kind
    return out


def main() -> int:
    script = build_script()
    obs = sculta.run_eval(script)
    if not obs.ok:
        print("装配脚本失败:\n" + obs.text)
        return 1

    results = _parse_clearances(obs.text)
    problems: list[str] = []

    for label, a, b, expect in PAIRS:
        kind = results.get(f"_asm_{a}, _asm_{b}", "?")
        if expect == "clear" and kind != "CLEAR":
            problems.append(f"{label}: 期望有间隙，实际 {kind}")
        if expect == "contact" and kind not in ("CONTACT", "CLEAR"):
            problems.append(f"{label}: 期望贴合，实际 {kind}")
        if expect == "press" and kind != "INTERSECTING":
            problems.append(f"{label}: 期望预压（相交），实际 {kind}")
        print(f"  {label}: {kind}")

    # 浮子升到顶的时候：立杆不能撞在棘爪下沿上（那样就升不上去、也响不完）
    top_frame = results.get("_asm_float_top, _asm_frame", "?")
    if top_frame == "INTERSECTING":
        problems.append("浮子升到顶时立杆撞在棘爪下沿上：升不上去，也响不完")
    print(f"  浮子升到顶时立杆 vs 棘爪: {top_frame}")

    # 浮子升到顶时仍然要能在导流孔里滑动
    top_cup = results.get("_asm_float_top, _asm_cup_low", "?")
    if top_cup != "CLEAR":
        problems.append(f"浮子升到顶时在导流孔里卡住了: {top_cup}")
    print(f"  浮子升到顶时浮筒 vs 导流孔: {top_cup}")

    print()
    if problems:
        for p in problems:
            print(f"  FAIL  {p}")
        return 1
    print("  ok    刻漏装配检查通过")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
