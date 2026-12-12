"""最小化调试控制台窗口（CASCADIA_HOSTING_WINDOW_CLASS 且标题含 toolbox-app.exe）。"""

import ctypes
import ctypes.wintypes as wt

u = ctypes.windll.user32
u.SetProcessDPIAware()
SW_MINIMIZE = 6


@ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
def cb(hwnd, _):
    n = u.GetWindowTextLengthW(hwnd)
    if not n:
        return True
    b = ctypes.create_unicode_buffer(n + 1)
    u.GetWindowTextW(hwnd, b, n + 1)
    if "toolbox-app.exe" in b.value:
        u.ShowWindow(hwnd, SW_MINIMIZE)
        print(f"minimized: {b.value}")
        return False
    return True


u.EnumWindows(cb, 0)
