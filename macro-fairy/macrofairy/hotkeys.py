"""全局热键：F12 急停 / F11 暂停-继续。

若目标游戏以管理员运行，本进程也需要管理员，否则收不到全局热键。
"""
from __future__ import annotations

from pynput import keyboard


class Hotkeys:
    def __init__(self, stop_event, pause_event=None):
        self.stop_event = stop_event
        self.pause_event = pause_event
        handlers = {"<f12>": stop_event.set}
        if pause_event is not None:
            def _toggle():
                if pause_event.is_set():
                    pause_event.clear()
                    print("▶ 继续")
                else:
                    pause_event.set()
                    print("⏸ 已暂停（F11 继续）")
            handlers["<f11>"] = _toggle
        self._listener = keyboard.GlobalHotKeys(handlers)

    def __enter__(self):
        self._listener.start()
        print("热键：F12 急停 / F11 暂停")
        return self

    def __exit__(self, *exc):
        self._listener.stop()
