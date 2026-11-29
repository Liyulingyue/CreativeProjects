"""输入注入。

分工：
- **键盘**走 pydirectinput（DirectInput 扫描码）：pyautogui 那套虚拟键事件
  很多游戏不认，扫描码才认得。
- **鼠标**走 Win32 原生路径：pydirectinput 的 moveTo 用 GetSystemMetrics 把
  坐标归一化到「主屏尺寸」，副屏 / 负坐标必错；这里改成 SetCursorPos 定位
  （支持虚拟桌面全局坐标），再用 SendInput 发按下/抬起。

其他约定：
- 若游戏以管理员运行，本进程也需要管理员，否则输入无效。
- 中文输入需要 IME，不支持。
- 关闭 pyautogui 式「鼠标甩到左上角就中止」的 FAILSAFE：游戏里拖到屏幕
  边缘太常见了，会误触发；急停统一交给 F12 热键。
"""
from __future__ import annotations

import ctypes
import random
import time

import pydirectinput

pydirectinput.PAUSE = 0.02
pydirectinput.FAILSAFE = False

_user32 = ctypes.windll.user32

MOUSEEVENTF_LEFTDOWN = 0x0002
MOUSEEVENTF_LEFTUP = 0x0004
MOUSEEVENTF_RIGHTDOWN = 0x0008
MOUSEEVENTF_RIGHTUP = 0x0010
MOUSEEVENTF_MIDDLEDOWN = 0x0020
MOUSEEVENTF_MIDDLEUP = 0x0040
MOUSEEVENTF_WHEEL = 0x0800

WHEEL_DELTA = 120

_BUTTON_FLAGS = {
    "left": (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
    "right": (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
    "middle": (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
}


def _jitter_xy(x: int, y: int, jitter_px: int) -> tuple[int, int]:
    return (int(x) + random.randint(-jitter_px, jitter_px),
            int(y) + random.randint(-jitter_px, jitter_px))


def move_to(x: int, y: int):
    """移动鼠标到全局坐标（支持负坐标 / 副屏）。"""
    _user32.SetCursorPos(int(x), int(y))


def _mouse_event(flags: int, data: int = 0):
    _user32.mouse_event(flags, 0, 0, int(data), 0)


def click(x: int, y: int, button: str = "left", clicks: int = 1,
          interval: float = 0.08, jitter_px: int = 3, human: bool = True):
    """点击。默认加 ±3px 抖动：一半是拟人，一半是动画本身就需要容差。"""
    if human and jitter_px > 0:
        x, y = _jitter_xy(x, y, jitter_px)
    down, up = _BUTTON_FLAGS.get(button, _BUTTON_FLAGS["left"])
    move_to(x, y)
    time.sleep(0.02)
    for i in range(max(1, int(clicks))):
        _mouse_event(down)
        time.sleep(0.02)
        _mouse_event(up)
        if i + 1 < clicks:
            time.sleep(interval)


def double_click(x: int, y: int, **kw):
    click(x, y, clicks=2, **kw)


def right_click(x: int, y: int, **kw):
    click(x, y, button="right", **kw)


def key(name: str, presses: int = 1, interval: float = 0.08):
    pydirectinput.press(name, presses=presses, interval=interval)


def key_down(name: str):
    pydirectinput.keyDown(name)


def key_up(name: str):
    pydirectinput.keyUp(name)


def scroll(amount: int):
    """滚动。正值向上（与 pynput 的 dy 方向一致）。

    pydirectinput 没有滚轮实现，这里直接走 mouse_event。
    """
    _mouse_event(MOUSEEVENTF_WHEEL, amount * WHEEL_DELTA)


def swipe(x1: int, y1: int, x2: int, y2: int, duration_ms: int = 300, steps: int = 12):
    """按住拖拽（鼠标轨迹用固定时长 + 均匀步进，够用）。"""
    move_to(x1, y1)
    time.sleep(0.05)
    _mouse_event(MOUSEEVENTF_LEFTDOWN)
    try:
        step_delay = max(0.005, duration_ms / 1000 / steps)
        for i in range(1, steps + 1):
            t = i / steps
            move_to(round(x1 + (x2 - x1) * t), round(y1 + (y2 - y1) * t))
            time.sleep(step_delay)
    finally:
        time.sleep(0.05)
        _mouse_event(MOUSEEVENTF_LEFTUP)
