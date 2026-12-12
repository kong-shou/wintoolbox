"""诊断：打印窗口矩形，并在全屏截图上标出将要点击的位置。

用来查"坐标算对了但点不中"这类问题——把几何关系画出来，比反复猜快。
"""

from __future__ import annotations

import ctypes
import ctypes.wintypes as wt
from pathlib import Path

from PIL import ImageDraw, ImageGrab

u = ctypes.windll.user32
u.SetProcessDPIAware()

REL = (0.432, 0.264)  # 「+ 添加一项」


def find_window(keyword: str) -> int | None:
    found: list[int] = []

    @ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
    def cb(hwnd, _):
        if not u.IsWindowVisible(hwnd):
            return True
        n = u.GetWindowTextLengthW(hwnd)
        if n:
            b = ctypes.create_unicode_buffer(n + 1)
            u.GetWindowTextW(hwnd, b, n + 1)
            if keyword in b.value:
                found.append(hwnd)
                return False
        return True

    u.EnumWindows(cb, 0)
    return found[0] if found else None


def main() -> int:
    hwnd = find_window("工具箱")
    if hwnd is None:
        print("[FAIL] no window")
        return 1

    r = wt.RECT()
    u.GetWindowRect(hwnd, ctypes.byref(r))
    w, h = r.right - r.left, r.bottom - r.top
    x = r.left + int(w * REL[0])
    y = r.top + int(h * REL[1])
    print(f"rect = ({r.left},{r.top})-({r.right},{r.bottom})  size={w}x{h}")
    print(f"target point = ({x},{y})")

    screen = ImageGrab.grab(all_screens=True)
    print(f"screen = {screen.width}x{screen.height}")

    d = ImageDraw.Draw(screen)
    d.rectangle([r.left, r.top, r.right, r.bottom], outline=(0, 255, 0), width=3)
    cx, cy = x, y
    d.line([cx - 14, cy, cx + 14, cy], fill=(255, 0, 0), width=2)
    d.line([cx, cy - 14, cx, cy + 14], fill=(255, 0, 0), width=2)

    out = Path("target/shots/probe.png")
    out.parent.mkdir(parents=True, exist_ok=True)
    screen.save(out)
    print(f"[OK] {out}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
