"""列出所有可见顶层窗口（标题非空），按进程名标注。用于排查窗口标题问题。"""

from __future__ import annotations

import ctypes
import ctypes.wintypes as wt

u = ctypes.windll.user32
u.SetProcessDPIAware()

PSAPI = ctypes.windll.psapi


@ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
def cb(hwnd, _):
    if not u.IsWindowVisible(hwnd):
        return True
    n = u.GetWindowTextLengthW(hwnd)
    if not n:
        return True
    b = ctypes.create_unicode_buffer(n + 1)
    u.GetWindowTextW(hwnd, b, n + 1)
    pid = wt.DWORD()
    u.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
    # 进程名
    name = "?"
    PROCESS_QUERY_LIMITED_INFORMATION = 0x1000
    h = ctypes.windll.kernel32.OpenProcess(
        PROCESS_QUERY_LIMITED_INFORMATION, False, pid.value
    )
    if h:
        buf = ctypes.create_unicode_buffer(260)
        size = wt.DWORD(260)
        if ctypes.windll.psapi.GetModuleFileNameExW(h, None, buf, 260):
            name = buf.value.split("\\")[-1]
        ctypes.windll.kernel32.CloseHandle(h)
    print(f"{pid.value:>7}  {name:<28}  {b.value}")
    return True


u.EnumWindows(cb, 0)
