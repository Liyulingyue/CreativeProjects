"""坐标换算测试：全局坐标 ↔ 帧内局部坐标（多屏）。"""
import unittest

from macrofairy.capture import Screen
from macrofairy.monitors import Display


def screen_with(display: Display) -> Screen:
    s = Screen()
    s._display = display          # 注入假显示器，避免依赖真实硬件
    return s


class TestCoordinates(unittest.TestCase):
    def setUp(self):
        # 副屏在主屏左侧：全局坐标是负的
        self.secondary = Display(index=1, device="\\\\.\\DISPLAY2", width=1920,
                                 height=1080, left=-1920, top=0)
        self.primary = Display(index=0, device="\\\\.\\DISPLAY1", width=1920,
                               height=1080, left=0, top=0, primary=True)

    def test_origin(self):
        s = screen_with(self.secondary)
        self.assertEqual(s.origin, (-1920, 0))

    def test_global_to_local(self):
        s = screen_with(self.secondary)
        self.assertEqual(s.to_local(-1000, 300), (920, 300))

    def test_local_to_global(self):
        s = screen_with(self.secondary)
        self.assertEqual(s.to_global(920, 300), (-1000, 300))

    def test_roundtrip(self):
        s = screen_with(self.secondary)
        x, y = s.to_global(*s.to_local(-1234, 567))
        self.assertEqual((x, y), (-1234, 567))

    def test_local_region_clamps(self):
        s = screen_with(self.secondary)
        # 全局 (-2000, -100) - (100, 200) → 局部 (-80, 0) - (1920, 200)，左边越界夹到 0
        self.assertEqual(s.local_region((-2000, -100, 100, 200)), (0, 0, 1920, 200))

    def test_local_region_primary_is_identity(self):
        s = screen_with(self.primary)
        self.assertEqual(s.local_region((10, 20, 30, 40)), (10, 20, 30, 40))

    def test_display_helpers(self):
        d = self.secondary
        self.assertEqual(d.right, 0)
        self.assertEqual(d.bottom, 1080)
        self.assertTrue(d.contains(-1900, 500))
        self.assertFalse(d.contains(100, 500))
        self.assertAlmostEqual(d.scale, 1.0)


if __name__ == "__main__":
    unittest.main()
