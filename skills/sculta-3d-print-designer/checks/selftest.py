"""每个配方的自检：做出来、验成实体、再验能打印。

三条通用断言，加上可选的 ``# expect:`` 部件名断言：

1. ``sculta eval --strict`` 通过（严格模式本身就拒绝非流形结果）
2. 每个部件水密、非流形、体积为正、包围盒不退化
3. 有 ``sculta-print`` 的话，DFM 审计判为 printable

第 3 条是这套东西和普通建模库的区别：不是"模型合法"，是"这玩意儿印得出来"。
"""

from __future__ import annotations

import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from checks import _discover  # noqa: E402
from pipeline import sculta  # noqa: E402

# 打印可行性审计器在不在？不在就跳过第 3 条
_HAS_PRINT = sculta.find_print() is not None


def check_example(ex: _discover.Example) -> list[str]:
    """跑一个配方，返回问题列表（空列表 = 通过）。"""
    problems: list[str] = []

    obs = sculta.run_eval(ex.path)
    if not obs.ok:
        return [f"eval 失败: {obs.text.strip()[:300]}"]

    # --- 通用几何断言 ---
    for name, part in obs.parts.items():
        if name.startswith("_"):
            problems.append(f"局部变量 {name!r} 泄漏成导出部件（应该用 _ 前缀）")
        if not part.get("watertight"):
            problems.append(f"{name}: 不是水密实体")
        if part.get("non_manifold_edges", 0):
            problems.append(f"{name}: {part['non_manifold_edges']} 条非流形边")
        if part.get("non_manifold_verts", 0):
            problems.append(f"{name}: {part['non_manifold_verts']} 个非流形顶点")
        if not part.get("volume", 0) > 0:
            problems.append(f"{name}: 体积为 {part.get('volume')}")
        size = part.get("size", [])
        if len(size) != 3 or min(size) <= 0:
            problems.append(f"{name}: 包围盒退化 {size}")

    # --- 期望的部件名 ---
    expected = ex.expects()
    if expected:
        got = set(obs.parts)
        if got != set(expected):
            problems.append(f"导出部件是 {sorted(got)}，期望 {sorted(expected)}")

    # --- 打印可行性（逐件）---
    if _HAS_PRINT:
        waived = set(ex.expects_dfm())
        with tempfile.TemporaryDirectory() as td:
            parts = list(expected) or list(obs.parts)
            for part in parts:
                stl = Path(td) / f"{ex.name}_{part}.stl"
                sculta.run_eval(ex.path, out=stl, only=part)
                report = sculta.print_check(stl)
                failed = [
                    k for k, v in report.get("checks", {}).items() if v != "pass"
                ]
                if not report.get("printable", False):
                    hard = [k for k in failed if k not in waived]
                    if hard:
                        issues = report.get("issues", [])
                        detail = "; ".join(
                            f"{i.get('check')}: {i.get('message')}" for i in issues[:3]
                        )
                        problems.append(
                            f"DFM 判 {part} 不可打印 (失败项 {hard}) {detail}"
                        )
                elif waived:
                    print(
                        f"        note: {part} 需要支撑，已在配方里声明豁免 "
                        f"{sorted(waived)}"
                    )

    return problems


def main() -> int:
    note = sculta.version_note()
    if note:
        print("!" * 70)
        print(note)
        print("!" * 70)
        print()

    examples = _discover.discover()
    if not examples:
        print("examples/ 里没有配方")
        return 1
    print(f"{len(examples)} recipes\n")
    failed = 0
    for ex in examples:
        problems = check_example(ex)
        if problems:
            failed += 1
            print(f"  FAIL  {ex.name}")
            for p in problems:
                print(f"        - {p}")
        else:
            print(f"  ok    {ex.name}")
    print()
    if failed:
        print(f"{failed} of {len(examples)} recipes failed")
        return 1
    extra = "" if _HAS_PRINT else "  (sculta-print 未安装，跳过 DFM 审计)"
    print(f"all recipe checks passed ({len(examples)}){extra}")

    # 装配检查：机构对不对，逐件检查是看不出来的
    from checks import clepsydra_assembly  # noqa: E402
    from checks import lever_clepsydra_assembly  # noqa: E402

    print()
    print("刻漏 V1（棘齿棘爪）装配检查")
    print("-" * 70)
    if clepsydra_assembly.main() != 0:
        return 1

    print()
    print("刻漏 V2（浮力杠杆）装配检查")
    print("-" * 70)
    if lever_clepsydra_assembly.main() != 0:
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
