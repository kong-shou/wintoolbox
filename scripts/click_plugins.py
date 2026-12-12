"""点击「插件」导航项后截图。

开发期自检用：验证插件列表是否渲染、schema 表单是否生成。
用比例定位而不是硬编码像素——窗口尺寸和 DPI 缩放都会变。
"""

from __future__ import annotations

import ctypes
import ctypes.wintypes as wt
import sys
import time
from pathlib import Path

from PIL import ImageGrab

user32 = ctypes.windll.user32
user32.SetProcessDPIAware()

# 侧栏「插件」按钮在窗口内的相对位置（按 1080x720 的布局量出来的）
NAV_PLUGINS = (48 / 1080, 105 / 720)


def find_window(keyword: str) -> int | None:
    found: list[int] = []

    @ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
    def enum_proc(hwnd, _):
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

    user32.EnumWindows(enum_proc, 0)
    return found[0] if found else None


def click(x: int, y: int) -> None:
    user32.SetCursorPos(x, y)
    time.sleep(0.12)
    user32.mouse_event(0x0002, 0, 0, 0, 0)  # LEFTDOWN
    time.sleep(0.05)
    user32.mouse_event(0x0004, 0, 0, 0, 0)  # LEFTUP


def main() -> int:
    out = Path(sys.argv[1]) if len(sys.argv) > 1 else Path("target/shots/plugins.png")
    out.parent.mkdir(parents=True, exist_ok=True)

    hwnd = find_window("工具箱")
    if hwnd is None:
        print("[FAIL] 没找到窗口")
        return 1

    user32.SetForegroundWindow(hwnd)
    time.sleep(0.4)

    rect = wt.RECT()
    user32.GetWindowRect(hwnd, ctypes.byref(rect))
    w, h = rect.right - rect.left, rect.bottom - rect.top

    x = rect.left + int(w * NAV_PLUGINS[0])
    y = rect.top + int(h * NAV_PLUGINS[1])
    click(x, y)
    time.sleep(0.9)  # 等 IPC 返回 + 渲染

    img = ImageGrab.grab(
        bbox=(rect.left + 1, rect.top + 1, rect.right - 1, rect.bottom - 1),
        all_screens=True,
    )
    img.save(out)
    print(f"[OK] {out}  {img.width}x{img.height}  clicked=({x},{y})")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
