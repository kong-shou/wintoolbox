"""点一次「+ 添加一项」，验证 array-of-object 的行内表单渲染。"""

from __future__ import annotations

import ctypes
import ctypes.wintypes as wt
import time
from pathlib import Path

from PIL import ImageGrab

u = ctypes.windll.user32
u.SetProcessDPIAware()

ADD_BTN = (699 / 1618, 285 / 1078)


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
    u.SetForegroundWindow(hwnd)
    time.sleep(0.35)

    r = wt.RECT()
    u.GetWindowRect(hwnd, ctypes.byref(r))
    w, h = r.right - r.left, r.bottom - r.top
    x = r.left + int(w * ADD_BTN[0])
    y = r.top + int(h * ADD_BTN[1])

    u.SetCursorPos(x, y)
    time.sleep(0.15)
    u.mouse_event(0x0002, 0, 0, 0, 0)
    time.sleep(0.06)
    u.mouse_event(0x0004, 0, 0, 0, 0)
    time.sleep(0.9)

    out = Path("target/shots/wc-row.png")
    out.parent.mkdir(parents=True, exist_ok=True)
    img = ImageGrab.grab(
        bbox=(r.left + 1, r.top + 1, r.right - 1, r.bottom - 1), all_screens=True
    )
    img.save(out)
    print(f"[OK] {out} clicked=({x},{y})")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
