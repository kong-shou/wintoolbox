"""悬停测试：把光标移到「插件」上，截图看 hover 样式是否变化。
校验合成输入是否真的到达 WebView。"""

import ctypes
import ctypes.wintypes as wt
import time

from PIL import ImageGrab

u = ctypes.windll.user32
u.SetProcessDPIAware()

hwnd = u.FindWindowW(None, "工具箱")
r = wt.RECT()
u.GetWindowRect(hwnd, ctypes.byref(r))
x = r.left + 158
y = r.top + 109
print(f"window rect=({r.left},{r.top},{r.right},{r.bottom}), hovering ({x},{y})")

u.SetCursorPos(x, y)
time.sleep(1.0)

pt = wt.POINT()
u.GetCursorPos(ctypes.byref(pt))
print(f"cursor now: {pt.x},{pt.y}")

img = ImageGrab.grab(bbox=(r.left + 1, r.top + 1, r.right - 1, r.bottom - 1), all_screens=True)
img.save("target/shots/hover-test.png")
print("saved target/shots/hover-test.png")
