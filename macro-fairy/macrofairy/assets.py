"""资源路径解析：模板 / 掩码图在哪。

任务 JSON 里的路径按三种顺序尝试（先到先用）：
1. 相对当前工作目录
2. 相对任务文件所在目录
3. 相对任务目录的上一级（项目根，通常放 assets/）
"""
from __future__ import annotations

from pathlib import Path


def resolve_asset(p: str, task_dir: Path) -> Path:
    """模板路径解析：相对 CWD → 相对任务文件目录 → 相对其上级（项目根）。"""
    candidates = [Path(p), Path(task_dir) / p, Path(task_dir).parent / p]
    for c in candidates:
        if c.exists():
            return c
    raise FileNotFoundError(f"找不到模板/掩码文件: {p}（尝试过 {candidates}）")


def asset_relpath(p: Path, root: Path) -> str:
    """把绝对路径写回任务 JSON 时用的相对路径（相对项目根，尽量短）。"""
    p = Path(p)
    for base in (Path(root), Path(root).parent, Path.cwd()):
        try:
            return p.relative_to(base).as_posix()
        except ValueError:
            continue
    return p.as_posix()
