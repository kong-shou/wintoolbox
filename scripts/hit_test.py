"""检查屏幕点 (628,333)+窗口偏移处命中的是哪个窗口（WindowFromPoint）。"""

import ctypes
import ctypes.wintypes as wt

u = ctypes.windll.user32
u.SetProcessDPIAware()

hwnd_main = u.FindWindowW(None, "工具箱")
r = wt.RECT()
u.GetWindowRect(hwnd_main, ctypes.byref(r))

for label, sx, sy in [
    ("插件项", r.left + 158, r.top + 109),
    ("doctor按钮", r.left + 993, r.top + 176),
    ("标题栏", r.left + 400, r.top + 20),
]:
    pt = wt.POINT(sx, sy)
    hit = u.WindowFromPoint(pt)
    pid = wt.DWORD()
    u.GetWindowThreadProcessId(hit, ctypes.byref(pid))
    cls = ctypes.create_unicode_buffer(256)
    u.GetClassNameW(hit, cls, 256)
    # 父窗口
    parent = u.GetAncestor(hit, 1)  # GA_PARENT
    print(f"{label}: screen=({sx},{sy}) hit hwnd={hit} pid={pid.value} cls={cls.value} parent={parent} main={hwnd_main}")
