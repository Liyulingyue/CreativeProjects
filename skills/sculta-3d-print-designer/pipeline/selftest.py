"""方法层自检：证明 ``pipeline/`` 自己的那套是通的，不依赖任何配方。

这些检查只用手搓的最小脚本，不碰 ``examples/``。
"""

from __future__ import annotations

import json
import re
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from pipeline import sculta  # noqa: E402


def t_find_sculta_returns_a_runnable_command() -> None:
    cmd = sculta.find_sculta()
    assert cmd, "find_sculta() 返回空"
    assert isinstance(cmd, list) and cmd[0], f"命令前缀不合法: {cmd!r}"


def t_spec_is_available_and_short() -> None:
    text = sculta.spec()
    assert "Sculta-Pipe" in text, "spec() 没返回语言参考"
    # 语言参考是用来塞进上下文给模型看的，太长就失去意义了
    assert len(text) < 8000, f"spec() 太长: {len(text)} 字符"


def t_eval_reports_watertight_solid() -> None:
    script = 'units("mm")\nb = box(10, 10, 10, z0=0)\n'
    obs = sculta.run_eval(script)
    assert obs.ok, f"eval 失败: {obs.text}"
    assert obs.parts, "没有部件"
    for name in obs.parts:
        assert obs.is_solid(name), f"{name} 不是合法实体"
        assert obs.volume(name) > 0, f"{name} 体积为 0"


def t_eval_detects_a_broken_model() -> None:
    """故意做个坏件，确认检查器真的会拒绝它。

    这条很重要：没有它，"全部通过"就只是一句空话。
    """
    bad = "units(\"mm\")\nb = box(10, 10, 10, z0=0) | cut(cyl(50, 20, z0=0))\n"
    try:
        obs = sculta.run_eval(bad)
    except sculta.ScultaError:
        return  # 严格模式直接报错，也算正确拒绝
    assert not obs.ok, "坏件竟然通过了严格模式"


def t_lint_finds_intersecting_parts() -> None:
    script = (
        'units("mm")\n'
        'a = box(20, 20, 5, z0=0)\n'
        'b = box(20, 20, 5, z0=0) | move(10, 0, 0)\n'
    )
    report = sculta.run_lint(script)
    assert not report.get("clean", True), "lint 没抓到互相穿插的两个件"
    codes = {f.get("code") for f in report.get("findings", [])}
    assert "PART_INTERSECTION" in codes, f"lint 报告里没有 PART_INTERSECTION: {codes}"


def t_find_print_is_optional_but_consistent() -> None:
    """sculta-print 装了就应该找得到，没装也不该报错。"""
    found = sculta.find_print()
    if found is None:
        return  # 没装是合法状态
    assert Path(found[0]).exists(), f"find_print() 指了个不存在的东西: {found}"


def t_print_check_flags_a_knife_edge() -> None:
    """用 3MF/STL 检查器抓一个零厚度刀刃。

    80×80 的板上挖一个直径 80 的孔 —— 孔壁和板边正好相切，
    切出来是零厚度刀刃，正常设计里绝不会这么干。
    """
    if sculta.find_print() is None:
        return  # 没装后端，跳过
    import tempfile

    with tempfile.TemporaryDirectory() as td:
        stl = Path(td) / "knife.stl"
        script = (
            'units("mm")\n'
            'p = box(80, 80, 4, z0=0) | cut(cyl(40, 20, z0=-2))\n'
        )
        sculta.run_eval(script, out=stl)
        report = sculta.print_check(stl)
        assert not report.get("printable", True), "零厚度刀刃被判成可打印"
        checks = report.get("checks", {})
        assert checks.get("wall_thickness") == "fail", f"壁厚检查没报错: {checks}"


def t_version_is_detectable() -> None:
    """必须能问出实际在跑的版本号。

    上游更新很快，文档是快照、源码才是 ground truth。
    所以"知道自己跑的是哪一版"是第一等能力。
    """
    v = sculta.version()
    assert v, "问不出 Sculta 版本号"
    assert re.match(r"^\d+\.\d+\.\d+$", v), f"版本号格式不对: {v!r}"


def t_version_note_is_empty_only_when_matching() -> None:
    """版本对不上就必须给提醒，对得上就不啰嗦。"""
    v = sculta.version()
    note = sculta.version_note()
    if v == sculta.VERIFIED_SCULTA_VERSION:
        assert note is None, f"版本一致却还在提醒: {note}"
    else:
        assert note, "版本对不上却没有提醒"


def t_sweep_analysis_catches_a_jam() -> None:
    """扫掠结果的分析：能认出"往里压"（夹死）和"响几次"。

    这一层不跑 Sculta，纯逻辑，所以能把各种曲线摆出来试。
    """
    # 干涉随弹性件外移变大 = 弹性件被往里压 = 夹死
    jammed = sculta.Sweep(
        moves=[0.0, 1.0, 2.0],
        flexes=[0.0, 0.5, 1.0],
        matrix=[[1.0, 2.0, 3.0], [2.0, 3.0, 4.0], [3.0, 4.0, 5.0]],
    )
    assert not jammed.only_pushes_out(), "没认出往里压（机构会被夹死）"

    # 干涉随外移变小 = 顶开了
    ok = sculta.Sweep(
        moves=[0.0, 1.0, 2.0],
        flexes=[0.0, 0.5, 1.0],
        matrix=[[3.0, 2.0, 0.0], [3.0, 2.0, 0.0], [0.0, 0.0, 0.0]],
    )
    assert ok.only_pushes_out(), "把正常的顶开误判成夹死"
    assert ok.needed_push(0) == 1.0, f"算错要推开多少: {ok.needed_push(0)}"
    assert ok.needed_push(2) == 0.0, "没有干涉时不该要求让位"
    assert ok.teeth() == 1, f"数错了响几次: {ok.teeth()}"


def t_interference_sweep_measures_a_push() -> None:
    """真跑一次扫掠：立柱带着凸起往上走，横片往外让位。

    这是"运动件顶开弹性件"这类机构的最小复现：
    凸起扫过横片的时候，横片必须被推开，让开后干涉归零。
    """
    script = (
        'units("mm")\n'
        # 立柱 x ∈ [-2,2]，z ∈ [0,20]；凸起往 +x 伸出到 x=6，z ∈ [8,14]
        'post = box(4, 4, 20, z0=0) | add(box(4, 4, 6, z0=8) | move(4, 0, 0))\n'
        # 横片 x ∈ [2,12]，z ∈ [20,22]（尖端 x=2 正好贴着立柱）
        'blade = box(10, 4, 2, z0=20) | move(7, 0, 0)\n'
    )
    sweep = sculta.interference_sweep(
        "post",
        "blade",
        script=script,
        move_axis="z",
        move_range=(0.0, 16.0, 1.0),
        flex_axis="x",
        flex_range=(0.0, 5.0, 0.5),
    )
    profile = sweep.push_profile()
    assert profile[0] == 0.0, f"起点不该有干涉: {profile[0]}"
    assert any(p is not None and p > 0 for p in profile), (
        f"没扫出被顶开的过程: {profile}"
    )
    # 凸起伸出 4mm，横片至少得让出 4mm 才躲得开
    worst = max((p for p in profile if p is not None), default=0.0)
    assert worst >= 3.5, f"算出来的让位量不对: {worst}"
    assert sweep.only_pushes_out(), "把正常的顶开误判成夹死"
    assert sweep.teeth() >= 1, "没数出被顶开的区段"


def _accepted_functions() -> set[str]:
    """问出工具当前认识的所有函数名。

    故意调用一个不存在的函数，报错信息里会列出全部可用函数。
    这是唯一能拿到"权威函数集"的办法 —— 上游文档和本 skill 的速查表
    都可能落后于实际实现。
    """
    proc = subprocess.run(
        sculta.find_sculta() + ["eval", "--strict", "--json"],
        input='units("mm")\nzz = zzz_unknown_fn_probe(1)\n',
        capture_output=True,
        text=True,
        timeout=300,
    )
    m = re.search(r"accepted:\s*([a-z0-9_, ]+)", proc.stdout)
    assert m, "问不出可用函数列表，报错信息变了？"
    return {x.strip() for x in m.group(1).split(",") if x.strip()}


def t_documented_functions_all_exist() -> None:
    """速查表里写的函数必须真的存在；写着"没有"的必须真的没有。

    这条测试是这张表的护栏。本 skill 自己的原则是"文档是快照、
    源码才是 ground truth" —— 那就得有人盯着快照别漂。
    """
    doc = (Path(__file__).resolve().parent.parent / "references" / "sculta-pipe.md")
    text = doc.read_text(encoding="utf-8")
    accepted = _accepted_functions()

    # 只查语言本身那一段；后面 MCP 模式里的工具名不是 Sculta-Pipe 函数
    lang = text.split("## MCP 模式")[0]

    # 1. 正文里写成 `name(` 的，必须都在
    called = set(re.findall(r"`([a-z_][a-z0-9_]*)\(", lang))
    missing = sorted(called - accepted)
    assert not missing, f"速查表写了不存在的函数: {missing}"

    # 2. "可用函数"那一行里的，必须都在
    m = re.search(r"\*\*可用函数\*\*：`([^`]+)`", lang)
    assert m, "速查表里找不到「可用函数」那一行"
    usable = {x.strip() for x in m.group(1).split() if x.strip()}
    bad = sorted(usable - accepted)
    assert not bad, f"速查表说可用的函数其实不存在: {bad}"

    # 2b. "常量"那一行里的，必须真的能求值
    mc = re.search(r"\*\*常量\*\*：`([^`]+)`", lang)
    assert mc, "速查表里找不到「常量」那一行"
    for const in (x.strip() for x in mc.group(1).split()):
        proc = subprocess.run(
            sculta.find_sculta() + ["eval", "--strict", "--json"],
            input=f'units("mm")\np = box({const}, 4, 2, z0=0)\n',
            capture_output=True,
            text=True,
            timeout=300,
        )
        assert '"ok":true' in proc.stdout.replace(" ", ""), f"常量 {const} 求不出值"

    # 3. "没有"那一行里的，必须真的不存在
    m2 = re.search(r"\*\*没有\*\*[^`]*`([^`]+)`", lang)
    assert m2, "速查表里找不到「没有」那一行"
    absent = {x.strip() for x in m2.group(1).split() if x.strip()}
    still_there = sorted(absent & accepted)
    assert not still_there, f"速查表说不存在的函数其实还在: {still_there}"


def _profiles() -> dict | None:
    """取 ``sculta-print profiles --json``，没装后端就返回 None。"""
    if sculta.find_print() is None:
        return None
    proc = subprocess.run(
        sculta.find_print() + ["profiles", "--json"],
        capture_output=True,
        text=True,
        timeout=300,
    )
    try:
        return json.loads(proc.stdout)
    except json.JSONDecodeError:
        return None


def _table_rows(text: str, header: str) -> list[list[str]]:
    """从 markdown 表格里取出数据行（跳过表头和分隔行）。"""
    rows = []
    for line in text.splitlines():
        if not line.startswith("|"):
            continue
        cells = [c.strip() for c in line.strip().strip("|").split("|")]
        if not cells or set("".join(cells)) <= set("-: "):
            continue
        if cells[0] == header.split("|")[0].strip():
            continue  # 表头
        rows.append(cells)
    return rows


def t_print_craft_table_matches_the_profiles() -> None:
    """工艺判据表必须和工具的档位表对得上。

    这张表是本 skill 自己维护的资产 —— 但数字是从上游抄的，
    上游改了档位就得跟着改。抄错了直接坑人：
    给 PETG 件留 0.2mm 间隙，装不上；给 ABS 件留 0.84mm 壁，脆。

    上游的档位表可以随时用 ``sculta-print profiles --json`` 核对。
    """
    profiles = _profiles()
    if profiles is None:
        return  # 没装后端，跳过
    doc = (
        Path(__file__).resolve().parent.parent / "references" / "print-craft.md"
    ).read_text(encoding="utf-8")

    mats = {m["id"]: m for m in profiles.get("materials", [])}
    printers = {p["id"]: p for p in profiles.get("printers", [])}

    problems: list[str] = []

    def section(title: str) -> str:
        """取某个小节的正文（到下一个 ## 为止）。"""
        parts = doc.split("\n## ")
        for part in parts:
            if part.split("\n")[0].strip() == title:
                return part
        return ""

    # --- 材料表：id 工艺 密度 喷嘴 热床 腔温 封闭 硬化嘴 收缩 桥接 悬垂 最小壁 间隙 ---
    for row in _table_rows(section("5. 材料"), "id | 工艺"):
        if len(row) < 13:
            continue
        mid = row[0]
        m = mats.get(mid)
        if m is None:
            problems.append(f"材料 {mid} 不在 sculta-print 的档位表里")
            continue
        for label, got, want in (
            ("密度", float(row[2]), m["density_g_cm3"]),
            ("收缩%", float(row[8]), m["shrinkage_pct"]),
            ("桥接mm", float(row[9]), m["max_bridge_mm"]),
            ("悬垂°", float(row[10]), m["max_overhang_deg"]),
            ("最小壁mm", float(row[11]), m["min_wall_mm"]),
            ("间隙mm", float(row[12]), m["min_clearance_mm"]),
        ):
            if abs(got - want) > 1e-6:
                problems.append(f"材料 {mid} 的{label}：表里写 {got}，工具是 {want}")

    # --- 打印机表：id 工艺 成形空间 最小壁 悬垂 多料槽 备注 ---
    for row in _table_rows(section("6. 打印机档位"), "id | 工艺 | 成形空间"):
        if len(row) < 6:
            continue
        # 一行可能写了好几台（voron_24_250/300/350）
        for pid in (x.strip() for x in row[0].split("/")):
            p = printers.get(pid)
            if p is None:
                problems.append(f"打印机 {pid} 不在 sculta-print 的档位表里")
                continue
            for label, got, want in (
                ("最小壁mm", float(row[3]), p["min_wall_mm"]),
                ("悬垂°", float(row[4]), p["default_overhang_deg"]),
                ("多料槽", float(row[5]), p["multi_material_slots"]),
            ):
                if abs(got - want) > 1e-6:
                    problems.append(f"打印机 {pid} 的{label}：表里写 {got}，工具是 {want}")

    assert not problems, "工艺判据表和上游档位表对不上:\n  - " + "\n  - ".join(problems)


def main() -> int:
    note = sculta.version_note()
    if note:
        print("!" * 70)
        print("版本提醒")
        print("!" * 70)
        print(note)
        print()

    tests = [
        (name, obj)
        for name, obj in sorted(globals().items())
        if name.startswith("t_") and callable(obj)
    ]
    failed = 0
    for name, fn in tests:
        try:
            fn()
        except Exception as exc:  # noqa: BLE001
            failed += 1
            print(f"  FAIL  {name}: {exc}")
        else:
            print(f"  ok    {name}")
    print()
    if failed:
        print(f"{failed} of {len(tests)} method-layer checks failed")
        return 1
    print(f"all method-layer checks passed ({len(tests)})")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
