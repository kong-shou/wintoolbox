"""实测「立即关屏 → 立即开屏」，用于验证 SetThreadExecutionState / SendMessageW 真的生效。

屏幕会黑约 1.2 秒。若开屏失败，移动鼠标或按任意键即可唤醒（Windows 的
SC_MONITORPOWER 不会锁死显示器）。

按钮位置按当前布局（窗口 1080x720）量出，用相对比例定位，窗口移动或缩放仍可用。
清单变了要重新量。
"""

from __future__ import annotations

import ctypes
import ctypes.wintypes as wt
import time
from pathlib import Path

from PIL import ImageGrab

user32 = ctypes.windll.user32
user32.SetProcessDPIAware()

# 关屏助手详情页标题栏右侧的四个按钮，取前两个（立即关屏 / 立即开屏）
BTN_OFF = (947 / 1618, 127 / 1078)
BTN_ON = (1020 / 1618, 127 / 1078)


def find_window(keyword: str) -> int | None:
    found: list[int] = []

    @ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
    def cb(hwnd, _):
        if not user32.IsWindowVisible(hwnd):
            return True
        n = user32.GetWindowTextLengthW(hwnd)
        if n:
            buf = ctypes.create_unicode_buffer(n + 1)
            user32.GetWindowTextW(hwnd, buf, n + 1)
            if keyword in buf.value:
                found.append(hwnd)
                return False
        return True

    user32.EnumWindows(cb, 0)
    return found[0] if found else None


def click(rect: wt.RECT, rel: tuple[float, float]) -> tuple[int, int]:
    w, h = rect.right - rect.left, rect.bottom - rect.top
    x, y = rect.left + int(w * rel[0]), rect.top + int(h * rel[1])
    user32.SetCursorPos(x, y)
    time.sleep(0.12)
    user32.mouse_event(0x0002, 0, 0, 0, 0)
    time.sleep(0.05)
    user32.mouse_event(0x0004, 0, 0, 0, 0)
    return x, y


def main() -> int:
    out = Path("target/shots/after-monitor-on.png")
    out.parent.mkdir(parents=True, exist_ok=True)

    hwnd = find_window("工具箱")
    if hwnd is None:
        print("[FAIL] 没找到窗口")
        return 1
    user32.SetForegroundWindow(hwnd)
    time.sleep(0.4)

    rect = wt.RECT()
    user32.GetWindowRect(hwnd, ctypes.byref(rect))

    p1 = click(rect, BTN_OFF)
    print(f"clicked 立即关屏 @{p1}")
    time.sleep(1.4)  # 黑屏期间不做任何截图

    p2 = click(rect, BTN_ON)
    print(f"clicked 立即开屏 @{p2}")
    time.sleep(1.0)

    img = ImageGrab.grab(
        bbox=(rect.left + 1, rect.top + 1, rect.right - 1, rect.bottom - 1),
        all_screens=True,
    )
    img.save(out)
    print(f"[OK] {out} {img.width}x{img.height}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
