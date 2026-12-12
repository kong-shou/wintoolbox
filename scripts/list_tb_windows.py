"""只打印与 toolbox 相关的顶层窗口（含不可见的）。"""

import ctypes
import ctypes.wintypes as wt

u = ctypes.windll.user32
u.SetProcessDPIAware()


@ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
def cb(hwnd, _):
    n = u.GetWindowTextLengthW(hwnd)
    b = ctypes.create_unicode_buffer(max(n, 1) + 1)
    if n:
        u.GetWindowTextW(hwnd, b, n + 1)
    cls = ctypes.create_unicode_buffer(256)
    u.GetClassNameW(hwnd, cls, 256)
    pid = wt.DWORD()
    u.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
    text = b.value or "(no title)"
    if "toolbox" in text.lower() or "toolbox" in cls.value.lower() or "conhost" in cls.value.lower():
        r = wt.RECT()
        u.GetWindowRect(hwnd, ctypes.byref(r))
        vis = u.IsWindowVisible(hwnd)
        print(f"hwnd={hwnd} pid={pid.value} vis={vis} cls={cls.value} rect=({r.left},{r.top},{r.right},{r.bottom}) title={text!r}")
    return True


u.EnumWindows(cb, 0)
print("--- done ---")
