"""发现 examples/ 里的配方。

约定：``examples/<name>.sculta`` 是一个自包含的参数化配方。
可选的头部标注：

    # expect: clip

声明这个配方**期望导出**的部件名（逗号分隔多个）。
这个标注是给检查器看的，也是给读配方的人看的 —— 一眼能知道
这个脚本最终吐出几个部件。

没写 ``# expect:`` 的配方，检查器只做通用断言（严格模式、水密、
非流形、正体积），不检查部件名。
"""

from __future__ import annotations

import re
from dataclasses import dataclass
from pathlib import Path

EXAMPLES_DIR = Path(__file__).resolve().parent.parent / "examples"

_EXPECT_RE = re.compile(r"^\s*#\s*expect:\s*(.+?)\s*$", re.MULTILINE)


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


def discover(examples_dir: Path | None = None) -> list[Example]:
    """找到所有配方，按名字排序。"""
    root = Path(examples_dir) if examples_dir else EXAMPLES_DIR
    out: list[Example] = []
    for path in sorted(root.glob("*.sculta")):
        ex = Example(name=path.stem, path=path)
        out.append(ex)
    return out
