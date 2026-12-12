"""截取工具箱窗口，用于开发期自检。

为什么不用 Add-Type 调 user32：本机安全策略禁止现场编译 C#。
ctypes + Pillow 的 ImageGrab 是纯解释执行，无编译步骤。

用法：
    python scripts/shot.py [输出路径]
不给路径则写到 target/shots/shot-<时间>.png
"""

from __future__ import annotations

import ctypes
import ctypes.wintypes as wt
import sys
import time
from pathlib import Path

from PIL import ImageGrab

TITLE_KEYWORD = "工具箱"

user32 = ctypes.windll.user32
user32.SetProcessDPIAware()


def find_window(keyword: str) -> int | None:
    """按标题关键字找可见顶层窗口，返回 HWND。"""
    found: list[int] = []

    @ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
    def enum_proc(hwnd, _lparam):
        if not user32.IsWindowVisible(hwnd):
            return True
        length = user32.GetWindowTextLengthW(hwnd)
        if length == 0:
            return True
        buf = ctypes.create_unicode_buffer(length + 1)
        user32.GetWindowTextW(hwnd, buf, length + 1)
        if keyword in buf.value:
            found.append(hwnd)
            return False
        return True

    user32.EnumWindows(enum_proc, 0)
    return found[0] if found else None


def window_rect(hwnd: int) -> tuple[int, int, int, int] | None:
    rect = wt.RECT()
    if not user32.GetWindowRect(hwnd, ctypes.byref(rect)):
        return None
    # GetWindowRect 含不可见边框（Win10/11 的 DWM 阴影），略收一点
    inset = 1
    return (
        rect.left + inset,
        rect.top + inset,
        rect.right - inset,
        rect.bottom - inset,
    )


def main() -> int:
    out = (
        Path(sys.argv[1])
        if len(sys.argv) > 1
        else Path("target/shots") / time.strftime("shot-%H%M%S.png")
    )
    out.parent.mkdir(parents=True, exist_ok=True)

    hwnd = find_window(TITLE_KEYWORD)
    if hwnd is None:
        print(f"[FAIL] 没找到标题含「{TITLE_KEYWORD}」的可见窗口")
        return 1

    user32.SetForegroundWindow(hwnd)
    time.sleep(0.35)  # 等窗口完成重绘，否则截到上一帧

    box = window_rect(hwnd)
    if box is None:
        print("[FAIL] GetWindowRect 失败")
        return 1

    img = ImageGrab.grab(bbox=box, all_screens=True)
    img.save(out)
    print(f"[OK] {out}  {img.width}x{img.height}  hwnd={hwnd}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
