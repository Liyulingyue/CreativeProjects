"""刻漏的装配检查 —— 机构对不对，逐件检查是看不出来的。

四个零件单独看都合规、水密、能印，但拼在一起可能：
  - 浮子在导流孔里塞不进去；
  - 浮子升到顶时立杆底面撞在棘爪下沿上，升不上去也响不完；
  - 棘爪的座子插进下壶的壁里；
  - **立杆的棘齿把棘爪往立杆方向压 —— 棘爪卡死在杆上，机构锁死。**

所以这里做两件事：

1. 把四段源码拼成一个脚本，按装配位置摆好，用 ``clearance()``
   量关键配对的间距。
2. **扫一遍浮子的整个行程**，量每一刻棘爪被立杆顶开多少毫米。
   这是判断机构死活的唯一办法，逐件检查看不出"响不响"。

第 2 条是重点。棘爪是弹性的，静态几何检查看不见它的运动，
所以这里把它当成一根会被顶开的悬臂：让立杆从下往上走一整程，
每一步都问"棘爪得被推开多少，才能不被齿卡住"。

装配坐标（框架自身为基准）：
  框架      (0,0,0)
  下壶      (0,0,2.6)   落在底座定位凹坑里（凹坑底 z=2.5，留 0.1 好判读）
  上壶      (0,0,88.1)  坐在楔形托板上（托板顶面 z=88）
  浮子      (0,0,5.7)   搁在导流孔台肩上（壶底 2.5 + 底板 3 = 5.5，留 0.1 好判读）
  浮子到顶  (0,0,30.7)  行程 25mm
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

# 方法层（驱动 Sculta / sculta-print）住在 skill 里：
#   skills/sculta-3d-print-designer/pipeline/sculta.py
# 这个项目是拿那个 skill 做的，脚本本身不重复造轮子。
SKILL = (
    Path(__file__).resolve().parents[2] / "skills" / "sculta-3d-print-designer"
)
sys.path.insert(0, str(SKILL))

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
#   "contact" = 应该刚好贴合
#   "press"  = 应该微微相交（那是预紧力，不是错误）
PAIRS = [
    ("浮子在导流孔里的滑动间隙", "float", "cup_low", "clear"),
    ("下壶坐在定位凹坑里", "cup_low", "frame", "clear"),
    ("上壶坐在楔形托板上", "cup_top", "frame", "clear"),
    ("棘爪预压在立杆上（微小相交就是预紧力，也是发声的接触面）", "float", "frame", "press"),
]

FLOAT_TOP = 30.7

# ---------------------------------------------------------------- 机构扫掠参数

# 源码里那两个中间变量（下划线开头 = 中间件，不导出）
MECH_TEETH = "_comb"   # 立杆上的棘齿
MECH_PAWL = "_leaf"    # 棘爪

MECH = {
    "float_z": 5.7,   # 浮子最低位
    "stroke": 25.0,   # 行程（再往上浮子的盖子顶到壶口了）
    "step": 0.5,      # 扫掠步长（棘爪被顶开的那段只有 3~4mm 宽，步长要够细）
    "dxs": [-0.2, 0.0, 0.2, 0.4, 0.6, 0.8, 1.0, 1.2, 1.4, 1.6],
    "eps": 0.02,      # 体积阈值：小于这个就算"没有干涉"
    "max_dx": 1.5,    # 棘爪最多能被推开多少毫米（1.5mm 厚 PLA 悬臂的弹性余量）
}


# ---------------------------------------------------------------- 零件装配


def _read(name: str) -> str:
    return (EXAMPLES / name).read_text(encoding="utf-8")


def build_script() -> str:
    chunks = ['units("mm")']
    for name, src, var, _ in PARTS:
        text = _read(src)
        # 两个壶的源文件里都叫 cup，场景按名字去重会丢掉一个。
        # 所以把各自的变量名改掉。
        text = text.replace(f"\n{var} = ", f"\n{name} = ", 1)
        chunks.append(text)
        chunks.append(f"_p_{name} = {name}")
    for name, _, _, (dx, dy, dz) in PARTS:
        chunks.append(f"_asm_{name} = _p_{name} | move({dx}, {dy}, {dz})")
    chunks.append(f"_asm_float_top = _p_float | move(0, 0, {FLOAT_TOP})")
    # 棘爪和立杆单独导出：下面要用它们的下沿高度做数值判据
    chunks.append("pawl = _leaf")
    chunks.append(f"rod_top = _rod | move(0, 0, {FLOAT_TOP})")
    for _, a, b, _ in PAIRS:
        chunks.append(f"clearance(_asm_{a}, _asm_{b})")
    chunks.append("clearance(_asm_float_top, _asm_frame)")
    chunks.append("clearance(_asm_float_top, _asm_cup_low)")
    return "\n".join(chunks)


def build_scene_script() -> str:
    """只含四个装配好的零件 —— 渲染用。

    :func:`build_script` 里还有 `pawl`、`rod_top` 这些给检查用的辅助件，
    拿去渲染会出现重影。这里单独给一份干净的。
    """
    chunks = ['units("mm")']
    for name, src, var, _ in PARTS:
        text = _read(src)
        # 变量名要整个换掉（不只是第一次赋值），否则源码里
        # "frame = frame | add(...)" 的右半边还是旧名字。
        text = re.sub(rf"\b{var}\b", f"_{name}", text)
        chunks.append(text)
    for name, _, _, (dx, dy, dz) in PARTS:
        chunks.append(f"asm_{name} = _{name} | move({dx}, {dy}, {dz})")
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


# ---------------------------------------------------------------- 机构扫掠


def _num(x: float) -> str:
    """把数字变成能当变量名的样子：4.0 -> 4_0, -0.2 -> m0_2。"""
    s = f"{x:.2f}".rstrip("0").rstrip(".")
    return s.replace("-", "m").replace(".", "_")


def _tooth_count() -> int | None:
    """从浮子配方里读出棘齿数量（读不到就返回 None，跳过这项断言）。"""
    m = re.search(r"^\s*teeth\s*=\s*(\d+)", _read("clepsydra_float.sculta"), re.M)
    return int(m.group(1)) if m else None


def mechanism_sweep() -> sculta.Sweep:
    """扫一遍行程：立杆带着棘齿往上走，量棘爪被顶开多少。"""
    script = "\n".join(
        ['units("mm")', _read("clepsydra_frame.sculta"), _read("clepsydra_float.sculta")]
    )
    return sculta.interference_sweep(
        MECH_TEETH,
        MECH_PAWL,
        script=script,
        move_axis="z",
        move_range=(
            MECH["float_z"],
            MECH["float_z"] + MECH["stroke"],
            MECH["step"],
        ),
        flex_axis="x",
        flex_range=(MECH["dxs"][0], MECH["dxs"][-1], MECH["dxs"][1] - MECH["dxs"][0]),
    )


def check_mechanism() -> list[str]:
    """机构能不能响 —— 返回问题列表，空列表 = 通过。

    判据（四条，缺一条机构就是死的）：

    1. **棘爪永远推得开。** 任何一个高度，棘爪都得能在 1.6mm 内脱身，
       否则立杆会被棘爪卡死，浮子升不上去。
    2. **齿只把棘爪往外推，绝不往里压。** 干涉体积必须随棘爪外移单调不增。
       往里压 = 棘爪被夹在斜坡和立杆之间 = 机构锁死。
       （这一条是本项目最贵的一条：棘齿的斜面一开始画反了，
       外高内低，齿把棘爪往立杆方向压，整个机构纹丝不动。）
    3. **棘爪要能回到立杆上。** 棘爪被顶开的量必须回到 0 ——
       回到 0 才意味着它又贴回立杆，那一下撞击就是"啪"。
       如果它一直被顶在外面，就只有"嗡"，一声都不响。
    4. **响的次数 = 齿的个数。** 行程里应该出现和棘齿数量一样多段
       "被顶开"的区间，每段就是一声。
    """
    eps = MECH["eps"]
    try:
        sweep = mechanism_sweep()
    except sculta.ScultaError as exc:
        return [f"机构扫掠跑不起来: {exc}"]

    problems: list[str] = []
    profile = sweep.push_profile(eps)

    for mv, need in zip(sweep.moves, profile):
        if need is None:
            problems.append(
                f"浮子升到 {mv - MECH['float_z']:.1f}mm 时棘爪被卡死："
                f"顶开 {MECH['dxs'][-1]}mm 还脱不开身"
            )

    if not sweep.only_pushes_out():
        problems.append(
            "齿把棘爪往里压了（干涉体积随棘爪外移反而变大）："
            "棘爪会被夹在斜坡和立杆之间，机构锁死"
        )

    open_stretches = sweep.teeth(eps)
    if open_stretches == 0:
        problems.append("棘爪从头到尾都没被顶开过：这机构根本不会响")
    elif not any(need == 0 for need in profile):
        problems.append(
            "棘爪一次也没回到立杆上：一直被齿顶在外面，只会有嗡嗡声，不会啪"
        )

    teeth = _tooth_count()
    if teeth is not None and open_stretches != teeth:
        problems.append(
            f"响 {open_stretches} 次，但立杆上只有 {teeth} 枚棘齿："
            f"要么齿被挡住了，要么一次行程里挤了两次"
        )

    worst = max((n for n in profile if n is not None), default=0.0)
    if worst > MECH["max_dx"]:
        problems.append(
            f"棘爪最多被顶开 {worst:.2f}mm，超过它能弹回去的余量 "
            f"({MECH['max_dx']}mm)：PLA 会折断"
        )

    return problems


def report_mechanism() -> tuple[list[str], str]:
    """跑一遍机构扫掠，返回 (问题列表, 给人看的一段摘要)。"""
    try:
        sweep = mechanism_sweep()
    except sculta.ScultaError as exc:
        return [f"机构扫掠跑不起来: {exc}"], ""
    eps = MECH["eps"]
    profile = sweep.push_profile(eps)
    lines = []
    for mv, row, need in zip(sweep.moves, sweep.matrix, profile):
        peak = max(row)
        if peak <= eps:
            continue
        lines.append(
            f"    浮子 +{mv - MECH['float_z']:4.1f}mm   干涉峰值 {peak:5.2f} mm³   "
            f"棘爪要被顶开 {need if need is not None else '>' + str(MECH['dxs'][-1])}mm"
        )
    summary = "\n".join(lines)
    return check_mechanism(), summary


# ---------------------------------------------------------------- 入口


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
        if expect == "press" and kind not in ("CONTACT", "INTERSECTING"):
            problems.append(f"{label}: 期望预压（贴着），实际 {kind}")
        print(f"  {label}: {kind}")

    # 浮子升到顶的时候：立杆的底面不能撞在棘爪的下沿上
    # （撞上了浮子就升不上去，最后几声也响不完）
    #
    # 这一条不能用 clearance() 判：棘爪本来就预压在立杆上，
    # clearance 一定会报 INTERSECTING，分不清是预紧还是真撞。
    # 所以直接比高度：立杆底面必须还在棘爪下沿下面。
    rod_bottom = obs.part("rod_top")["bbox_min"][2]
    pawl_bottom = obs.part("pawl")["bbox_min"][2]
    if rod_bottom > pawl_bottom - 0.3:
        problems.append(
            f"浮子升到顶时立杆底面（z={rod_bottom:.1f}）撞在棘爪下沿"
            f"（z={pawl_bottom:.1f}）上：升不上去，也响不完"
        )
    print(
        f"  浮子升到顶时立杆底面 z={rod_bottom:.1f} vs 棘爪下沿 z={pawl_bottom:.1f}: "
        f"{'还有余量' if rod_bottom < pawl_bottom - 0.3 else '撞上了'}"
    )

    # 浮子升到顶时仍然要能在导流孔里滑动
    top_cup = results.get("_asm_float_top, _asm_cup_low", "?")
    if top_cup != "CLEAR":
        problems.append(f"浮子升到顶时在导流孔里卡住了: {top_cup}")
    print(f"  浮子升到顶时浮筒 vs 导流孔: {top_cup}")

    print()
    print("  机构扫掠（棘爪被立杆的齿顶开多少）")
    problems_mech, summary = report_mechanism()
    if summary:
        print(summary)
    problems += problems_mech
    if not problems_mech:
        print("    棘爪被顶开 → 弹回 → 啪，一路都对")

    print()
    if problems:
        for p in problems:
            print(f"  FAIL  {p}")
        return 1
    print("  ok    刻漏装配检查通过")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
