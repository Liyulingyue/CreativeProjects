"""方法层自检：证明 ``pipeline/`` 自己的那套是通的，不依赖任何配方。

这些检查只用手搓的最小脚本，不碰 ``examples/``。
"""

from __future__ import annotations

import re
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
