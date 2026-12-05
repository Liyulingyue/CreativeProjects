"""When the OCR runs.

The recognition uses the same cores as the model, so it does not run
all day: it runs in a window, the way the picture index does. Inside
the window the worker goes; at the end of it the worker stops.

The window is not a limit on how long a book takes. The worker gives
the cores back between pages and stands down while somebody is
talking, so the window is about when the machine is allowed to be
busy, not about how long one document may take.
"""

import logging
import threading
from datetime import datetime
from typing import Optional

from .indexer import ACTIVE_HOURS_ALL, _in_active_hours, _parse_window
from .ocr_worker import ocr_worker

log = logging.getLogger(__name__)

DEFAULT_WINDOW = "all"

# How often the schedule looks at the clock. Ten seconds, so a short
# window is not missed between two ticks.
TICK_SECONDS = 10


def _sane_window(window: str) -> bool:
    if not window or window == ACTIVE_HOURS_ALL:
        return True
    parsed = _parse_window(window)
    return parsed is not None


class OcrScheduler:
    """Starts and stops the recognition with the window."""

    def __init__(self, worker=None):
        self._thread: Optional[threading.Thread] = None
        self._stop_event = threading.Event()
        self._window_started = False
        self._worker = worker

    @property
    def worker(self):
        if self._worker is None:
            self._worker = ocr_worker
        return self._worker

    def start(self) -> None:
        if self._thread and self._thread.is_alive():
            return
        self._stop_event.clear()
        self._thread = threading.Thread(target=self._run, name="ocr-schedule", daemon=True)
        self._thread.start()

    def stop(self) -> None:
        self._stop_event.set()
        self.worker.stop()

    def _run(self) -> None:
        while not self._stop_event.wait(TICK_SECONDS):
            try:
                self._tick()
            except Exception:
                log.exception("the OCR schedule failed")

    def _tick(self) -> None:
        from .deps import state

        settings = state.get_settings()
        window = (settings.ocr_window or DEFAULT_WINDOW).strip()
        if window != ACTIVE_HOURS_ALL and not _sane_window(window):
            log.error("扫描件识别的时间窗口 %r 解析不了，改用默认窗口 %s", window, DEFAULT_WINDOW)
            window = DEFAULT_WINDOW
        now = datetime.now()

        if not settings.ocr_enabled:
            # Turning the schedule off stops the recognition it
            # started. One the user started by hand is left alone --
            # that one is theirs.
            if self._window_started:
                self.worker.stop()
                self._window_started = False
            return

        if not self._window_started:
            if _in_active_hours(window, now):
                started = self.worker.start()
                if started.get("started"):
                    self._window_started = True
                    log.info("OCR window opened, starting the recognition")
            return

        if window == ACTIVE_HOURS_ALL:
            # No closing time: the recognition runs to the end.
            return

        if not _in_active_hours(window, now):
            self.worker.stop()
            self._window_started = False
            log.info("OCR window closed, stopping the recognition")


ocr_schedule = OcrScheduler()
