"""CSS hover 存活检测：悬停 doctor 按钮前后对比按钮区域像素。
CSS :hover 由渲染器处理，不依赖 JS；如果悬停无像素变化，说明渲染器主线程卡死。
顺带截图全窗口。"""

import ctypes
import ctypes.wintypes as wt
import time

from PIL import ImageGrab, ImageChops

u = ctypes.windll.user32
u.SetProcessDPIAware()

hwnd = u.FindWindowW(None, "工具箱")
r = wt.RECT()
u.GetWindowRect(hwnd, ctypes.byref(r))
bbox = (r.left + 1, r.top + 1, r.right - 1, r.bottom - 1)

# 光标先移远，取基线
u.SetCursorPos(r.left + 800, r.top + 600)
time.sleep(0.6)
base = ImageGrab.grab(bbox=bbox, all_screens=True)

# 悬停 doctor 按钮（截图坐标 992,176）
u.SetCursorPos(r.left + 992, r.top + 176)
time.sleep(1.0)
hover = ImageGrab.grab(bbox=bbox, all_screens=True)

u.SetCursorPos(r.left + 800, r.top + 600)

diff = ImageChops.difference(base, hover)
bbox2 = diff.getbbox()
print("diff bbox:", bbox2)
if bbox2:
    print("渲染器有响应（悬停产生了像素变化）")
else:
    print("渲染器完全无响应：主线程可能卡死")
hover.save("target/shots/hover-btn.png")
