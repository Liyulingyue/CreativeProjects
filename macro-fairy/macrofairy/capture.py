"""屏幕采集：DXGI Desktop Duplication 封装（bettercam / dxcam 后端）。

坐标约定（全项目统一）：**虚拟桌面全局坐标**，与 Windows 鼠标坐标一致。
- Screen.region / 任务的 recognition.region 都按全局坐标写
- 抓回来的帧是「某块输出内的局部像素」，局部 = 全局 - 该输出原点
- 单屏场景下原点是 (0,0)，与 v0.1 行为完全一致

注意：独占全屏的游戏可能抓到黑屏或失败，游戏建议用「无边框窗口」模式。
"""
from __future__ import annotations

import threading
import time

import numpy as np

from . import monitors

_BACKEND = None


def _load_backend():
    """优先 bettercam（dxcam 的维护分支，新版 Python 有 wheel），回落 dxcam。"""
    global _BACKEND
    if _BACKEND is None:
        try:
            import bettercam as _BACKEND
        except ImportError:
            try:
                import dxcam as _BACKEND
            except ImportError as exc:
                raise ImportError(
                    "缺少屏幕采集后端：pip install bettercam（或 dxcam）"
                ) from exc
    return _BACKEND


class Screen:
    """低频抓屏。感知循环 2~5 fps 足够，无需 start() 视频模式。线程安全。

    output_idx：DXGI 输出序号（macrofairy monitors 可查）。多屏时抓副屏就传它。
    region：全局坐标 (l, t, r, b)；内部换算成该输出的局部坐标再交给后端。
    """

    def __init__(self, region: tuple[int, int, int, int] | None = None,
                 output_color: str = "BGR", output_idx: int | None = None,
                 adapter_idx: int | None = None):
        monitors.set_dpi_awareness()
        self.region = region
        self.output_color = output_color
        self.output_idx = output_idx
        self.adapter_idx = adapter_idx
        self._cam = None
        self._last: np.ndarray | None = None
        self._lock = threading.Lock()
        self._display: monitors.Display | None = None

    # ---- 输出信息 ----

    @property
    def display(self) -> monitors.Display:
        """当前抓的这块输出（分辨率 + 全局原点）。"""
        if self._display is None:
            self._display = self._resolve_display()
        return self._display

    def _resolve_display(self) -> monitors.Display:
        displays = monitors.list_outputs()
        if not displays:
            raise RuntimeError("没有可用的显示输出")
        if self.output_idx is None:
            for d in displays:
                if d.primary:
                    return d
            return displays[0]
        for d in displays:
            if d.index == self.output_idx:
                return d
        raise RuntimeError(
            f"没有编号为 {self.output_idx} 的输出（可用："
            f"{[d.index for d in displays]}，用 macrofairy monitors 查看）"
        )

    @property
    def origin(self) -> tuple[int, int]:
        """该输出在虚拟桌面上的原点（全局坐标）。"""
        return (self.display.left, self.display.top)

    def to_global(self, x: int, y: int) -> tuple[int, int]:
        """帧内局部坐标 → 全局坐标。"""
        left, top = self.origin
        return (int(x) + left, int(y) + top)

    def to_local(self, x: int, y: int) -> tuple[int, int]:
        """全局坐标 → 帧内局部坐标。"""
        left, top = self.origin
        return (int(x) - left, int(y) - top)

    def local_region(self, region: tuple[int, int, int, int] | None):
        """全局 region → 帧内局部 region（越界则夹紧）。"""
        if not region:
            return None
        l, t, r, b = region
        left, top = self.origin
        d = self.display
        return (max(0, l - left), max(0, t - top),
                min(d.width, r - left), min(d.height, b - top))

    # ---- 抓屏 ----

    def _ensure_cam(self):
        if self._cam is None:
            d = self.display
            backend = _load_backend()
            kwargs = {"output_color": self.output_color}
            if self.output_idx is not None:
                kwargs["output_idx"] = d.index
                kwargs["device_idx"] = d.adapter
            self._cam = backend.create(**kwargs)
            if self._cam is None:
                raise RuntimeError("采集后端 create() 失败：屏幕被独占？试试无边框窗口模式")
        return self._cam

    def grab(self, fresh_wait_ms: int = 120) -> np.ndarray:
        """抓一帧 BGR 图（帧内局部坐标）。

        桌面静止时 DXGI 不会推送新帧，grab() 会拿到 None——此时返回
        上一帧缓存即可（内容没变，对感知循环语义正确）。
        """
        with self._lock:
            cam = self._ensure_cam()
            region = self.local_region(self.region)
            frame = cam.grab(region=region)
            if frame is None:
                deadline = time.perf_counter() + fresh_wait_ms / 1000
                while frame is None and time.perf_counter() < deadline:
                    time.sleep(0.008)
                    frame = cam.grab(region=region)
            if frame is not None:
                self._last = frame.copy()
            if self._last is None:
                raise RuntimeError("抓屏失败：从未获取到任何帧")
            return self._last

    def release(self):
        with self._lock:
            if self._cam is not None:
                self._cam.release()
                self._cam = None
                self._last = None
