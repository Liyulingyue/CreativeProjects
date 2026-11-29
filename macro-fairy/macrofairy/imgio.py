"""Unicode 安全的图片读写。

OpenCV 的 cv2.imwrite / cv2.imread 在 Windows 上走 ANSI 路径，中文目录
（任务名「演示任务」、节点名「节点1」）会静默失败——imwrite 返回 False
都不带异常。统一走 imencode + tofile / fromfile + imdecode。
"""
from __future__ import annotations

from pathlib import Path

import cv2
import numpy as np


def imread_u(path: str | Path, flags: int = cv2.IMREAD_COLOR) -> np.ndarray | None:
    """读图，支持中文路径；失败返回 None（与 cv2.imread 语义一致）。"""
    p = Path(path)
    if not p.exists():
        return None
    data = np.fromfile(str(p), dtype=np.uint8)
    return cv2.imdecode(data, flags)


def imwrite_u(path: str | Path, img: np.ndarray) -> bool:
    """写图，支持中文路径；失败抛异常（写模板失败必须暴露）。"""
    p = Path(path)
    p.parent.mkdir(parents=True, exist_ok=True)
    ext = p.suffix or ".png"
    ok, buf = cv2.imencode(ext, img)
    if not ok:
        raise IOError(f"图片编码失败: {p}")
    buf.tofile(str(p))
    return True
