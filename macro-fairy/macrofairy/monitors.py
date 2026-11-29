"""显示器与 DPI：把「屏幕坐标」这件事说清楚。

本项目里所有坐标统一为 **虚拟桌面全局坐标**（跟 Windows 鼠标坐标一致）：
主屏在左上时是 (0,0)-(1920,1080)，副屏在左侧可能是 (-1920,0)-(0,1080)。

三条硬约束：

1. DPI 感知必须开（PER_MONITOR_AWARE_V2）：否则 DXGI 抓回来的像素尺寸和
   SetCursorPos 用的逻辑坐标在不同缩放比例下对不上，模板全对不上。
2. DXGI 的输出（output_idx）与 Windows 的显示器（HMONITOR）是两套编号，
   这里用 bettercam 的 Output.desc 把它们对上（DesktopCoordinates 给出
   该输出在虚拟桌面上的原点）。
3. pydirectinput 的鼠标坐标是按主屏归一化的，跨屏必错——鼠标动作走
   actions.py 里的 Win32 原生路径。
"""
from __future__ import annotations

import ctypes
import ctypes.wintypes as wintypes
import logging
from dataclasses import dataclass

log = logging.getLogger(__name__)

_user32 = ctypes.windll.user32
_dpi_done = False


@dataclass(frozen=True)
class Display:
    """一块显示器 / 一个 DXGI 输出。"""

    index: int          # 展平后的输出序号（display 列表下标）
    device: str         # \\.\DISPLAY1
    width: int
    height: int
    left: int           # 虚拟桌面全局原点
    top: int
    primary: bool = False
    dpi: int = 96       # 每英寸点数，96 = 100% 缩放
    adapter: int = 0    # DXGI adapter 序号（多显卡时用）

    @property
    def right(self) -> int:
        return self.left + self.width

    @property
    def bottom(self) -> int:
        return self.top + self.height

    @property
    def scale(self) -> float:
        return self.dpi / 96.0

    @property
    def rect(self) -> tuple[int, int, int, int]:
        return (self.left, self.top, self.right, self.bottom)

    def contains(self, x: int, y: int) -> bool:
        return self.left <= x < self.right and self.top <= y < self.bottom

    def describe(self) -> str:
        return (f"[{self.index}] {self.device} {self.width}x{self.height} @ "
                f"({self.left},{self.top}) 缩放 {self.scale:.0%}"
                f"{'  主屏' if self.primary else ''}")


def set_dpi_awareness() -> bool:
    """把进程设为「每显示器 DPI 感知 v2」。幂等；返回是否成功。

    必须在抓屏/取坐标之前调用。Windows 10 1703+ 用 SetProcessDpiAwarenessContext，
    更老的系统回落 shcore.SetProcessDpiAwareness(2)。
    """
    global _dpi_done
    if _dpi_done:
        return True
    try:
        # -4 == DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2
        user32 = ctypes.windll.user32
        if hasattr(user32, "SetProcessDpiAwarenessContext"):
            user32.SetProcessDpiAwarenessContext.argtypes = [ctypes.c_void_p]
            user32.SetProcessDpiAwarenessContext.restype = ctypes.c_bool
            if user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4)):
                _dpi_done = True
                return True
    except Exception as exc:  # pragma: no cover - 老系统兜底
        log.debug("SetProcessDpiAwarenessContext 不可用: %s", exc)
    try:
        ctypes.windll.shcore.SetProcessDpiAwareness(2)
        _dpi_done = True
        return True
    except Exception as exc:  # pragma: no cover
        log.warning("无法设置 DPI 感知（缩放≠100%% 时坐标可能错位）: %s", exc)
        return False


class MONITORINFO(ctypes.Structure):
    _fields_ = [
        ("cbSize", wintypes.DWORD),
        ("rcMonitor", wintypes.RECT),
        ("rcWork", wintypes.RECT),
        ("dwFlags", wintypes.DWORD),
    ]


def _monitor_rects() -> list[tuple[int, int, int, int, wintypes.HMONITOR]]:
    """EnumDisplayMonitors：列出所有显示器的矩形（全局坐标）。"""
    rects: list[tuple[int, int, int, int, wintypes.HMONITOR]] = []

    MONITORENUMPROC = ctypes.WINFUNCTYPE(
        wintypes.BOOL, wintypes.HMONITOR, wintypes.HDC,
        ctypes.POINTER(wintypes.RECT), wintypes.LPARAM)

    def _cb(hmon, hdc, lprc, lparam):
        info = MONITORINFO()
        info.cbSize = ctypes.sizeof(MONITORINFO)
        if _user32.GetMonitorInfoW(hmon, ctypes.byref(info)):
            r = info.rcMonitor
            rects.append((r.left, r.top, r.right, r.bottom, hmon))
        return True

    _user32.EnumDisplayMonitors(None, None, MONITORENUMPROC(_cb), 0)
    return rects


def _dpi_for_monitor(hmon) -> int:
    """GetDpiForMonitor（shcore）；拿不到就返回 96。"""
    try:
        dpi = wintypes.UINT(0)
        # MDT_EFFECTIVE_DPI = 0
        if ctypes.windll.shcore.GetDpiForMonitor(hmon, 0,
                                                 ctypes.byref(dpi), None) == 0:
            return int(dpi.value)
    except Exception:  # pragma: no cover
        pass
    try:
        # Windows 10 1607+：GetDpiForWindow 需要窗口，GetDpiForSystem 是全局值
        return int(_user32.GetDpiForSystem())
    except Exception:  # pragma: no cover
        return 96


def list_displays() -> list[Display]:
    """列出所有显示器（Windows 侧），按主屏优先、其余按 left/top 排序。

    与 list_outputs()（DXGI 侧）互为补充：DXGI 决定「抓哪块」，
    这里回答「桌面上有几块、各自多大、坐标从哪开始」。
    """
    set_dpi_awareness()
    primary = _user32.GetSystemMetrics(0)  # SM_CXSCREEN 只是主屏宽，不够用
    out: list[Display] = []
    for i, (l, t, r, b, hmon) in enumerate(_monitor_rects()):
        out.append(Display(
            index=i, device=f"DISPLAY{i + 1}", width=r - l, height=b - t,
            left=l, top=t, primary=(l == 0 and t == 0),
            dpi=_dpi_for_monitor(hmon),
        ))
    out.sort(key=lambda d: (not d.primary, d.left, d.top))
    return out


def list_outputs() -> list[Display]:
    """列出 DXGI 输出（bettercam 可抓的屏），带虚拟桌面原点与缩放。

    DXGI 的 output_idx 就是 bettercam create(output_idx=...) 的参数。
    """
    set_dpi_awareness()
    try:
        import bettercam
    except ImportError:
        try:
            import dxcam as bettercam  # type: ignore
        except ImportError:
            raise ImportError(
                "缺少屏幕采集后端：pip install bettercam（或 dxcam）"
            ) from None

    factory = getattr(bettercam, "__factory", None) or getattr(bettercam, "_factory", None)
    if factory is None:  # pragma: no cover - 后端结构变了
        return []

    displays = list_displays()
    out: list[Display] = []
    for dev_idx, outputs in enumerate(factory.outputs):
        for out_idx, output in enumerate(outputs):
            desc = output.desc
            left = desc.DesktopCoordinates.left
            top = desc.DesktopCoordinates.top
            width, height = output.resolution
            dpi = 96
            hmon = getattr(output, "hmonitor", None)
            if hmon:
                dpi = _dpi_for_monitor(hmon)
            primary = bool(desc.DesktopCoordinates.left == 0
                           and desc.DesktopCoordinates.top == 0)
            if dpi == 96 and displays:
                # 拿不到 per-monitor DPI 时用尺寸比例粗估（1440p/1080p 常见）
                for d in displays:
                    if d.width == width and d.height == height:
                        dpi = d.dpi
                        break
            out.append(Display(index=out_idx, device=desc.DeviceName,
                               width=width, height=height, left=left, top=top,
                               primary=primary, dpi=dpi, adapter=dev_idx))
    if not out:
        return displays
    out.sort(key=lambda d: (not d.primary, d.left, d.top))
    # 重新编号成连续的 0..n-1（多 adapter 情况下 output_idx 是 (device,output)）
    for i, d in enumerate(out):
        out[i] = Display(index=i, device=d.device, width=d.width, height=d.height,
                         left=d.left, top=d.top, primary=d.primary, dpi=d.dpi,
                         adapter=d.adapter)
    return out


def output_for_point(x: int, y: int) -> Display | None:
    """找包含该全局坐标的那块输出；找不到就返回主屏。"""
    displays = list_outputs()
    for d in displays:
        if d.contains(x, y):
            return d
    for d in displays:
        if d.primary:
            return d
    return displays[0] if displays else None


def virtual_screen() -> tuple[int, int, int, int]:
    """虚拟桌面整体矩形 (left, top, right, bottom)。"""
    displays = list_displays()
    if not displays:
        return (0, 0, 1920, 1080)
    return (min(d.left for d in displays), min(d.top for d in displays),
            max(d.right for d in displays), max(d.bottom for d in displays))
