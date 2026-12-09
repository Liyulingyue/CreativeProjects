"""发现 examples/ 里的配方。

约定：``examples/<name>.sculta`` 是一个自包含的参数化配方。
可选的头部标注：

    # expect: clip
    # expect-dfm: bridges
    # deliver: bambu_p1s, PLA

``# expect:`` 声明这个配方**期望导出**的部件名（逗号分隔多个）。
这个标注是给检查器看的，也是给读配方的人看的 —— 一眼能知道
这个脚本最终吐出几个部件。

``# expect-dfm:`` 声明 DFM 审计可以豁免的项（见 :meth:`Example.expects_dfm`）。

``# deliver:`` 声明交付用的打印机和材料。写了这个标注的配方，
``checks/deliver.py`` 会把它导成带完整切片器元数据的 .3mf ——
交付关不能只丢个 STL 给人家。

没写 ``# expect:`` 的配方，检查器只做通用断言（严格模式、水密、
非流形、正体积），不检查部件名。
"""

from __future__ import annotations

import re
from dataclasses import dataclass
from pathlib import Path

EXAMPLES_DIR = Path(__file__).resolve().parent.parent / "examples"

_EXPECT_RE = re.compile(r"^\s*#\s*expect:\s*(.+?)\s*$", re.MULTILINE)
_EXPECT_DFM_RE = re.compile(r"^\s*#\s*expect-dfm:\s*(.+?)\s*$", re.MULTILINE)
_DELIVER_RE = re.compile(r"^\s*#\s*deliver:\s*(.+?)\s*$", re.MULTILINE)


@dataclass
class Example:
    """一个配方。"""

    name: str
    path: Path
    expected: tuple[str, ...] = ()

    @property
    def source(self) -> str:
        return self.path.read_text(encoding="utf-8")

    def expects(self) -> tuple[str, ...]:
        """从头部标注里解析出期望的部件名。"""
        m = _EXPECT_RE.search(self.source)
        if not m:
            return ()
        return tuple(x.strip() for x in m.group(1).split(",") if x.strip())

    def expects_dfm(self) -> tuple[str, ...]:
        """从头部标注里解析出 DFM 审计可以豁免的检查项。

        ``# expect-dfm: support`` 表示"这个件合法地需要支撑"，
        于是 bridges 这项的失败不算问题 —— 但其它项该失败还得失败。

        什么东西会合法地需要支撑？水平悬臂。它底面天生朝下，
        1.5mm 厚的薄片悬臂在切片器里给一点支撑很正常，
        不该被当成设计缺陷。
        """
        m = _EXPECT_DFM_RE.search(self.source)
        if not m:
            return ()
        return tuple(x.strip() for x in m.group(1).split(",") if x.strip())

    def delivers(self) -> tuple[str | None, str | None]:
        """从头部标注里解析出交付用的打印机和材料。

        ``# deliver: bambu_p1s, PLA`` → ("bambu_p1s", "PLA")。
        没写就返回 (None, None) —— 这个配方不做 .3mf 交付。
        """
        m = _DELIVER_RE.search(self.source)
        if not m:
            return (None, None)
        bits = [x.strip() for x in m.group(1).split(",") if x.strip()]
        printer = bits[0] if bits else None
        material = bits[1] if len(bits) > 1 else None
        return (printer, material)


def discover(examples_dir: Path | None = None) -> list[Example]:
    """找到所有配方，按名字排序。"""
    root = Path(examples_dir) if examples_dir else EXAMPLES_DIR
    out: list[Example] = []
    for path in sorted(root.glob("*.sculta")):
        ex = Example(name=path.stem, path=path)
        out.append(ex)
    return out
