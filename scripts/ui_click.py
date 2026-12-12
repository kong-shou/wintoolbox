"""按相对坐标点击工具箱窗口内的一点，然后截图。

用途：开发期自动验证界面交互。
相比 mouse_event 裸调用，这里加了**前台激活兜底**——Windows 的
`SetForegroundWindow` 对后台进程有限制，调用会静默失败，后续点击就落到
别的窗口上（表现是"点了没反应"）。先模拟一次 Alt 键可以解除该限制。

用法：
    python scripts/ui_click.py 0.432 0.264 [输出名]
坐标是窗口内的相对比例（0~1），从截图上量。
"""

from __future__ import annotations

import ctypes
import ctypes.wintypes as wt
import sys
import time
from pathlib import Path

from PIL import ImageGrab

u = ctypes.windll.user32
u.SetProcessDPIAware()


# ── SendInput 结构体 ────────────────────────────────────────
# 用 SendInput 而不是 mouse_event：后者是 2001 年的旧接口，部分环境下
# 合成事件会被 WebView2 / UIPI 丢弃，表现是"坐标对了但按钮没反应"。
class MOUSEINPUT(ctypes.Structure):
    _fields_ = [
        ("dx", ctypes.c_long),
        ("dy", ctypes.c_long),
        ("mouseData", ctypes.c_ulong),
        ("dwFlags", ctypes.c_ulong),
        ("time", ctypes.c_ulong),
        ("dwExtraInfo", ctypes.POINTER(ctypes.c_ulong)),
    ]


class _INPUTunion(ctypes.Union):
    _fields_ = [("mi", MOUSEINPUT)]


class INPUT(ctypes.Structure):
    _fields_ = [("type", ctypes.c_ulong), ("u", _INPUTunion)]


INPUT_MOUSE = 0
LEFTDOWN = 0x0002
LEFTUP = 0x0004


def click(x: int, y: int) -> None:
    u.SetCursorPos(x, y)
    time.sleep(0.12)
    inputs = (INPUT * 2)()
    for i, flag in enumerate((LEFTDOWN, LEFTUP)):
        inputs[i].type = INPUT_MOUSE
        inputs[i].u.mi = MOUSEINPUT(x, y, 0, flag, 0, None)
    sent = u.SendInput(2, inputs, ctypes.sizeof(INPUT))
    if sent != 2:
        print(f"[WARN] SendInput 只发送了 {sent}/2 个事件")
    time.sleep(0.05)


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


def activate(hwnd: int) -> bool:
    if u.GetForegroundWindow() == hwnd:
        return True
    # Alt 按下再抬起：解除 SetForegroundWindow 的前台锁定
    u.keybd_event(0x12, 0, 0, 0)
    u.keybd_event(0x12, 0, 2, 0)
    u.SetForegroundWindow(hwnd)
    time.sleep(0.35)
    return u.GetForegroundWindow() == hwnd


def main() -> int:
    if len(sys.argv) < 3:
        print(__doc__)
        return 2

    rx, ry = float(sys.argv[1]), float(sys.argv[2])
    name = sys.argv[3] if len(sys.argv) > 3 else "ui-click.png"

    hwnd = find_window("工具箱")
    if hwnd is None:
        print("[FAIL] 没找到窗口")
        return 1

    fg = activate(hwnd)
    print(f"foreground ok = {fg}  (hwnd={hwnd}, fg={u.GetForegroundWindow()})")

    r = wt.RECT()
    u.GetWindowRect(hwnd, ctypes.byref(r))
    w, h = r.right - r.left, r.bottom - r.top
    x, y = r.left + int(w * rx), r.top + int(h * ry)

    u.SetCursorPos(x, y)
    time.sleep(0.15)
    click(x, y)
    time.sleep(0.9)

    out = Path("target/shots") / name
    out.parent.mkdir(parents=True, exist_ok=True)
    img = ImageGrab.grab(
        bbox=(r.left + 1, r.top + 1, r.right - 1, r.bottom - 1), all_screens=True
    )
    img.save(out)
    print(f"[OK] clicked=({x},{y}) -> {out} {img.width}x{img.height}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
