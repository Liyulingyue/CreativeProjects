"""键鼠录制（pynput 全局钩子）→ replay 任务 JSON。

- F10 结束录制（不写入事件流）；按住不放的自动重复键会被去抖
- 每次点击顺带截屏到 shots/<任务名>/，之后用 `macrofairy crop` 裁成识别模板，
  把盲重放的 replay 升级成带感知的 pipeline
- v0 不录鼠标移动轨迹：重放时 click 自带 moveTo
- 多屏：点击落在哪块屏就抓哪块屏，并在事件里记下该屏的全局原点，
  之后 `macrofairy draft` 能把全局坐标换算回帧内坐标
"""
from __future__ import annotations

import json
import time
from datetime import datetime
from pathlib import Path

import cv2
from pynput import keyboard as kb
from pynput import mouse as ms

from . import monitors
from .capture import Screen
from .imgio import imwrite_u

STOP_KEY = kb.Key.f10
REPEAT_DEBOUNCE_S = 0.08


class Recorder:
    def __init__(self, out_path: Path, save_shots: bool = True,
                 shot_dir: Path | None = None, screen: Screen | None = None):
        self.out_path = Path(out_path)
        self.save_shots = save_shots
        self.shot_dir = Path(shot_dir) if shot_dir else Path("shots") / self.out_path.stem
        self.screen = screen or Screen()
        self._screens: dict[int, Screen] = {}

    def _screen_for(self, x: int, y: int) -> tuple[Screen, tuple[int, int]]:
        """点击所在那块屏的抓屏对象 + 该屏的全局原点。"""
        disp = monitors.output_for_point(int(x), int(y))
        if disp is None:
            return self.screen, (0, 0)
        scr = self._screens.get(disp.index)
        if scr is None:
            scr = Screen(output_idx=disp.index)
            self._screens[disp.index] = scr
        return scr, (disp.left, disp.top)

    def start(self):
        self.events: list[dict] = []
        self.t0 = time.perf_counter()
        self._last_down: dict[str, float] = {}
        self._click_idx = 0
        self._stop = False
        self.shot_dir.mkdir(parents=True, exist_ok=True)

        self._m = ms.Listener(on_click=self._on_click, on_scroll=self._on_scroll)
        self._k = kb.Listener(on_press=self._on_press, on_release=self._on_release)
        self._m.start()
        self._k.start()

        print(f"● 录制中……按 F10 结束（输出 {self.out_path}）")
        try:
            while not self._stop:
                time.sleep(0.05)
        except KeyboardInterrupt:
            pass
        finally:
            self._m.stop()
            self._k.stop()
            self._save()

    # ---- 事件回调 ----

    def _now(self) -> float:
        return round(time.perf_counter() - self.t0, 3)

    @staticmethod
    def _key_name(key) -> str | None:
        if isinstance(key, kb.Key):
            return key.name
        if getattr(key, "char", None):
            return key.char
        return None

    def _on_press(self, key):
        if key == STOP_KEY:
            self._stop = True
            return
        name = self._key_name(key)
        if name is None:
            return
        now = time.perf_counter()
        if now - self._last_down.get(name, 0.0) < REPEAT_DEBOUNCE_S:
            return  # 按住不放的自动重复
        self._last_down[name] = now
        self.events.append({"t": self._now(), "type": "key_down", "key": name})

    def _on_release(self, key):
        if key == STOP_KEY:
            return
        name = self._key_name(key)
        if name is not None:
            self.events.append({"t": self._now(), "type": "key_up", "key": name})

    def _on_click(self, x, y, button, pressed):
        if not pressed:
            return
        ev = {"t": self._now(), "type": "click",
              "x": int(x), "y": int(y), "button": button.name}
        print(f"  [{self._now():7.2f}s] click ({x},{y}) {button.name}")
        if self.save_shots:
            self._click_idx += 1
            scr, origin = self._screen_for(int(x), int(y))
            shot = scr.grab()
            ev["origin"] = [int(origin[0]), int(origin[1])]
            imwrite_u(self.shot_dir / f"click_{self._click_idx:03d}.png", shot)
        self.events.append(ev)

    def _on_scroll(self, x, y, dx, dy):
        self.events.append({"t": self._now(), "type": "scroll", "dy": int(dy)})

    def _save(self):
        doc = {
            "name": self.out_path.stem,
            "kind": "replay",
            "created": datetime.now().isoformat(timespec="seconds"),
            "notes": "点击时刻的截屏在 shots/ 下；用 macrofairy crop 裁模板，再把 replay 升级成 pipeline",
            "events": self.events,
        }
        self.out_path.parent.mkdir(parents=True, exist_ok=True)
        self.out_path.write_text(json.dumps(doc, ensure_ascii=False, indent=2),
                                 encoding="utf-8")
        print(f"■ 录制完成：{len(self.events)} 个事件 → {self.out_path}")
