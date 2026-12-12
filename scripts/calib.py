"""打印工具箱窗口的 GetWindowRect 与光标位置，校准 ui_click 坐标。"""

import ctypes
import ctypes.wintypes as wt

u = ctypes.windll.user32
u.SetProcessDPIAware()

hwnd = u.FindWindowW(None, "工具箱")
print("find_window:", hwnd)
r = wt.RECT()
u.GetWindowRect(hwnd, ctypes.byref(r))
print(f"rect: left={r.left} top={r.top} right={r.right} bottom={r.bottom}")
w, h = r.right - r.left, r.bottom - r.top
print(f"size: {w}x{h}")
pt = wt.POINT()
u.GetCursorPos(ctypes.byref(pt))
print(f"cursor: {pt.x},{pt.y}")
print(f"rel 0.098,0.101 -> {r.left + int(w*0.098)},{r.top + int(h*0.101)}")
