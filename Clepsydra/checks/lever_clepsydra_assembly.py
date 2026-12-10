"""刻漏 V2（浮力杠杆版）的装配 + 机构检查。

V1 是棘齿棘爪，V2 换成浮力杠杆：接水壶里的"钟"被水顶起来，
顶着杠杆长段的下沿；杠杆从"长段下垂 10°"慢慢被顶平，
短段（折了 5°）的坡度反号，小球顺着滑槽滚到杆端掉下去 = 啪嗒。

这套检查回答两个问题，逐件检查都看不出来：

1. **装得上吗**：零件按装配位置摆好，用 ``clearance()`` 量关键配对。
2. **会不会提前掉球 / 会不会根本掉不了**：这是整套机构最要命的地方。
   杠杆能从静止角转到多少度，是浮子的浮力和它自重掰手腕的结果；
   这个角度够不够让短段反号，是"啪嗒"能不能响的前提。

装配坐标（摆台自身为基准，Z 向上，y 向前）：
   摆台        (0, 0, 0)
   支点        (0, 0, 38)
   杠杆        绕支点静止角 -10°（长段下垂 10°）
   浮子        顶在杠杆长段末端的下方，泡在接水壶里
   滴水壶      托板上，跟接水壶同一条竖线
   接水壶      底板凹坑里
"""

from __future__ import annotations

import math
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

# ---- 装配常量（改配方的时候这里要跟着改）----
REST_DEG = 10.0               # 静止时长段下垂角
BALL_D = 4.0                  # 小球直径（钢珠）
BALL_RHO = 7.85               # 钢的密度 g/cm³
WATER_RHO = 1.0               # 水的密度 g/cm³

PARTS = [
    ("stand", "lever_clepsydra_stand.sculta", "stand"),
    ("lever", "lever_clepsydra_lever.sculta", "lever"),
    ("float", "lever_clepsydra_float.sculta", "float"),
    ("cup_top", "lever_clepsydra_cup_top.sculta", "cup_top"),
    ("cup_low", "lever_clepsydra_cup_low.sculta", "cup_low"),
]


def _read(name: str) -> str:
    return (EXAMPLES / name).read_text(encoding="utf-8")


def _param(name: str, key: str) -> float:
    """从配方里读一个参数。"""
    m = re.search(rf"^\s*{key}\s*=\s*([-\d.]+)", _read(name), re.M)
    if not m:
        raise KeyError(f"{name} 里找不到参数 {key}")
    return float(m.group(1))


_VOL_CACHE: dict[str, float] = {}


def _vol(part: str) -> float:
    """某个零件的体积（装配里的变换不改变体积，直接读配方）。"""
    if part not in _VOL_CACHE:
        src, var = next((s, v) for n, s, v in PARTS if n == part.lstrip("_"))
        obs = sculta.run_eval(f"examples/{src}")
        _VOL_CACHE[part] = obs.parts[var]["volume"]
    return _VOL_CACHE[part]


# ---------------------------------------------------------------- 几何


class Geo:
    """装配里所有关键位置（都从配方参数算出来，不许手填）。"""

    def __init__(self) -> None:
        lever = "lever_clepsydra_lever.sculta"
        stand = "lever_clepsydra_stand.sculta"
        flt = "lever_clepsydra_float.sculta"

        self.long_len = _param(lever, "long_len")
        self.arm_w = _param(lever, "arm_w")
        self.arm_t = _param(lever, "arm_t")
        self.bend = _param(lever, "bend")
        self.groove_x0 = _param(lever, "groove_x0")
        self.short_len = _param(lever, "short_len")

        self.pivot_z = _param(stand, "pivot_z")
        self.stop_z = _param(stand, "stop_z")
        self.stop_x0 = _param(stand, "stop_x0")
        self.stop_x1 = _param(stand, "stop_x1")
        self.shelf_z = _param(stand, "shelf_z")
        self.shelf_t = _param(stand, "shelf_t")
        self.cup_x = _param(stand, "cup_x")
        self.hole_y = _param(stand, "hole_y")
        self.base_t = _param(stand, "base_t")
        self.ball_x = _param(stand, "ball_x")

        self.float_r = _param(flt, "r_out")
        self.float_h = _param(flt, "h")
        self.float_cap = _param(flt, "cap_t")

        self.cup_low_h = _param("lever_clepsydra_cup_low.sculta", "h")
        self.cup_low_r = _param("lever_clepsydra_cup_low.sculta", "r_out")
        self.cup_low_wall = _param("lever_clepsydra_cup_low.sculta", "wall")
        self.cup_top_h = _param("lever_clepsydra_cup_top.sculta", "h")

        # 杠杆的下表面（在装配里）：静止时最低的那一点决定限位销的高度
        rad = math.radians(-REST_DEG)
        # 打印坐标里的点 (x, y, z) -> 装配 (x, z, -y) -> 再绕支点转 -10°
        def place(x: float, y: float, z: float) -> tuple[float, float, float]:
            ax, ay, az = x, z, -y
            nx = ax * math.cos(rad) + az * math.sin(rad)
            nz = -ax * math.sin(rad) + az * math.cos(rad)
            return nx, ay, self.pivot_z + nz

        self.arm_end = place(-self.long_len, self.arm_w / 2, 0)   # 长段末端下沿
        self.stop_pt = place(self.stop_x0, self.arm_w / 2, 0)     # 限位销顶面
        self.tip = place(self.short_len * math.cos(math.radians(self.bend)),
                         self.arm_w / 2, 0)                        # 短段杆端

        # 浮子：帽顶正好顶在长段末端的下沿上
        self.float_top = self.arm_end[2]
        self.float_mouth_z = self.float_top - (self.float_h + self.float_cap)
        self.float_x = self.arm_end[0]

        # 壶
        self.cup_low_z = self.base_t - 2                            # 凹坑底
        self.cup_rim_z = self.cup_low_z + self.cup_low_h
        self.cup_floor_z = self.cup_low_z + 2                       # 壶底 2mm
        self.cup_top_z = self.shelf_z + self.shelf_t

    def lever_at(self, deg: float):
        """杠杆转成 deg（长段下垂角）时，长段末端下沿的位置。"""
        rad = math.radians(-deg)
        x, y, z = -self.long_len, self.arm_w / 2, 0
        ax, ay, az = x, z, -y
        return (
            ax * math.cos(rad) + az * math.sin(rad),
            ay,
            self.pivot_z + (-ax * math.sin(rad) + az * math.cos(rad)),
        )


# ---------------------------------------------------------------- 装配


def build_script(prefix: str = "_") -> str:
    """把五段源码拼成一个装配好的场景。

    ``prefix="_"`` 出来的都是局部变量（不进 scene.parts），
    给检查用；``prefix="v2_"`` 的是具名部件，给 ``--scene`` 导出用。
    """
    g = Geo()
    chunks = ['units("mm")']
    for name, src, var in PARTS:
        text = _read(src)
        # 变量名要整个换掉（不只是第一次赋值），
        # 否则 "frame = frame | add(...)" 的右半边还是旧名字。
        text = re.sub(rf"\b{var}\b", f"{prefix}{name}", text)
        chunks.append(text)

    chunks.append(
        f"{prefix}lever = {prefix}lever | rot(-90, 0, 0) | rot(0, -{REST_DEG}, 0) "
        f"| move(0, 0, {g.pivot_z})"
    )
    chunks.append(
        f"{prefix}float = {prefix}float | move({g.float_x:.4f}, 0, {g.float_mouth_z:.4f})"
    )
    # 留 0.05mm 的缝：正好贴着的两个件，clearance 会判成"相交"，
    # 分不清是"贴上了"还是"真穿模了"。留一条缝才能当装配检查用。
    chunks.append(
        f"{prefix}cup_top = {prefix}cup_top | move({g.cup_x}, 0, {g.cup_top_z + 0.05})"
    )
    chunks.append(
        f"{prefix}cup_low = {prefix}cup_low | move({g.cup_x}, 0, {g.cup_low_z + 0.05})"
    )
    return "\n".join(chunks)


def build_scene_script() -> str:
    """装配好的场景，部件都具名 —— 渲染用。"""
    return build_script(prefix="v2_")


# ---------------------------------------------------------------- 判据


def mechanism(g: Geo, float_volume: float) -> list[str]:
    """机构对不对 —— 返回问题列表，空列表 = 通过。"""
    problems: list[str] = []

    # ---- 浮子能顶多少度 ----
    area = math.pi * g.float_r ** 2                     # 钟的截面积
    float_mass = float_volume * 1.24                    # PLA，g/cm³ -> mg
    ball_vol = 4 / 3 * math.pi * (BALL_D / 2) ** 3
    ball_mass = ball_vol * BALL_RHO
    ball_arm = g.groove_x0 + 1.0                        # 球停在卡口上，离支点多远

    # 平衡条件（都用"排水量 mm³"当单位）：
    #   浮力 = 浮子自重 + 小球力矩折算过来的等效力
    v_req = float_mass / WATER_RHO + ball_mass * ball_arm / g.long_len

    # 钟是倒扣着的：淹没到嘴（离口 h）时排开的水 = 截面积 × h
    h_eq = v_req / area
    travel_deg = math.degrees(h_eq / g.long_len)

    if travel_deg <= g.bend:
        problems.append(
            f"浮子只能把杠杆顶 {travel_deg:.1f}°，短段折了 {g.bend:.0f}° —— "
            f"坡度反不了号，小球永远滚不出去"
        )
    if travel_deg > REST_DEG + 3:
        problems.append(
            f"浮子能把杠杆顶 {travel_deg:.1f}°，超过了静止角 {REST_DEG:.0f}° 太多："
            f"杠杆会一路翻过去，短段的坡度变得太陡，球会摔得很凶"
        )

    # ---- 水位 ----
    trigger_z = g.float_mouth_z + h_eq           # 浮子开始浮起来的水位
    release_z = trigger_z + math.radians(g.bend) * g.long_len   # 小球滚出去的水位
    if release_z > g.cup_rim_z:
        problems.append(
            f"小球滚出去的时候水位是 {release_z:.1f}mm，"
            f"接水壶的沿只有 {g.cup_rim_z:.1f}mm：水会先溢出去"
        )
    if g.float_mouth_z < g.cup_floor_z + 1:
        problems.append(
            f"浮子的杯口离接水壶底只有 {g.float_mouth_z - g.cup_floor_z:.1f}mm："
            f"浮子浮不起来"
        )
    if g.float_top > g.cup_rim_z:
        problems.append(
            f"浮子的顶已经高出接水壶的沿（{g.float_top:.1f} > {g.cup_rim_z:.1f}）："
            f"浮子会从壶里跳出来"
        )

    # ---- 限位销：杠杆静止时正好顶在上面 ----
    if abs(g.stop_z - g.stop_pt[2]) > 0.05:
        problems.append(
            f"限位销顶面在 z={g.stop_z}，但杠杆静止时下沿最低点是 z={g.stop_pt[2]:.2f}："
            f"限位销不是顶死静止角，就是把杆架空"
        )

    # ---- 浮子跟杠杆的接触点必须在壶的正上方 ----
    if abs(g.float_x - g.cup_x) > 3:
        problems.append(
            f"浮子顶在杠杆的 x={g.float_x:.1f}，接水壶在 x={g.cup_x}："
            f"浮子不在壶里"
        )

    # ---- 滴水壶的滴孔要躲开浮子和杠杆 ----
    bell_clear = g.hole_y - g.float_r
    arm_clear = g.hole_y - (g.arm_t + 0)   # 杠杆最厚的地方就是头部
    if bell_clear < 1.0:
        problems.append(
            f"滴孔离浮子的中心只有 {bell_clear:.1f}mm（浮子半径 {g.float_r}）："
            f"水会滴在浮子上"
        )
    if arm_clear < 1.0:
        problems.append(
            f"滴孔离杠杆只有 {arm_clear:.1f}mm：水会滴在杆上"
        )

    print(f"    浮子自重 {float_mass:.0f}mg，小球 {ball_mass:.0f}mg")
    print(f"    平衡所需排水量 {v_req:.0f}mm³（钟口淹没 {h_eq:.1f}mm）")
    print(f"    杠杆能转 {travel_deg:.1f}°（短段折 {g.bend:.0f}°，需要 > {g.bend:.0f}°）")
    print(f"    起跑水位 {trigger_z:.1f}mm，掉球水位 {release_z:.1f}mm，壶沿 {g.cup_rim_z:.1f}mm")
    print(f"    壶里到掉球时大概 {math.pi * (g.cup_low_r - g.cup_low_wall) ** 2 * (release_z - g.cup_floor_z) / 1000:.1f} 毫升水")
    return problems


# ---------------------------------------------------------------- 入口


def main() -> int:
    g = Geo()
    script = build_script()
    obs = sculta.run_eval(script)
    if not obs.ok:
        print("装配脚本失败:\n" + obs.text)
        return 1

    float_vol = sculta.run_eval(
        "examples/lever_clepsydra_float.sculta"
    ).parts.get("float", {}).get("volume", 0.0)
    if float_vol <= 0:
        print("读不到浮子的体积")
        return 1

    # 关键配对：期望都是"应该有间隙"
    pairs = [
        ("浮子在接水壶里", "_float", "_cup_low", ("CLEAR",)),
        ("杠杆和接水壶", "_lever", "_cup_low", ("CLEAR",)),
        ("杠杆和滴水壶", "_lever", "_cup_top", ("CLEAR",)),
        ("滴水壶坐在托板上", "_cup_top", "_stand", ("CLEAR",)),
    ]
    problems: list[str] = []
    for label, a, b, want in pairs:
        obs2 = sculta.run_eval(script + f"\nclearance({a}, {b})")
        m = re.search(r"clearance\([^)]*\):\s*(\w+)", obs2.text)
        kind = m.group(1) if m else "?"
        if kind not in want:
            problems.append(f"{label}: 期望 {'/'.join(want)}，实际 {kind}")
        print(f"  {label}: {kind}")

    # 该"贴上"的配对：靠干涉体积判断（贴在一起的体积应该是 0，
    # 真穿模了才会明显大于 0）
    touching = [
        ("杠杆架在限位销上", "_lever", "_stand", 5.0),
        ("接水壶坐在底板凹坑里", "_cup_low", "_stand", 2.0),
    ]
    for label, a, b, limit in touching:
        # 两个件正好贴在一起的时候，布尔结果不是流形的，
        # 严格模式会直接报错，所以这一步关掉严格模式。
        obs3 = sculta.run_eval(script + f"\nzz_union = {a} | add({b})", strict=False)
        vol = obs3.parts.get("zz_union", {}).get("volume")
        if vol is None:
            problems.append(f"{label}: 算不出干涉体积")
            continue
        # 干涉体积 = A + B - A∪B
        inter = _vol(a) + _vol(b) - vol
        if inter > limit:
            problems.append(f"{label}: 干涉体积 {inter:.1f}mm³（允许 {limit}）")
        print(f"  {label}: 干涉 {inter:.2f}mm³")

    print()
    print("  机构（浮子能不能把小球甩出去）")
    problems += mechanism(g, float_vol)

    print()
    if problems:
        for p in problems:
            print(f"  FAIL  {p}")
        return 1
    print("  ok    刻漏 V2 装配 + 机构检查通过")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
