"""生成 Tauri 需要的占位图标（以后可替换为正式设计稿）。

用法: python scripts/gen-icons.py
输出: crates/toolbox-app/icons/{32x32,128x128,128x128@2x,icon}.png 与 icon.ico
"""

from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parents[1]
ICON_DIR = ROOT / "crates" / "toolbox-app" / "icons"

BASE = 512
BG = (12, 68, 124)        # 深蓝，与技术方案配色一致
FG = (181, 212, 244)      # 浅蓝
ACCENT = (93, 202, 165)   # 青绿


def draw_icon(size: int) -> Image.Image:
    img = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)

    pad = size * 0.06
    radius = size * 0.22
    d.rounded_rectangle(
        [pad, pad, size - pad, size - pad], radius=radius, fill=BG
    )

    # 工具箱主体：下方一个圆角矩形，上方一个提手
    bw = size * 0.52
    bh = size * 0.34
    bx = (size - bw) / 2
    by = size * 0.48
    d.rounded_rectangle([bx, by, bx + bw, by + bh], radius=size * 0.05, fill=FG)

    # 提手：两条竖线 + 一条横线
    hw = size * 0.24
    hx = (size - hw) / 2
    hy = size * 0.30
    thickness = max(2, int(size * 0.055))
    d.line([hx, by, hx, hy + hw * 0.3], fill=ACCENT, width=thickness)
    d.line(
        [hx + hw, by, hx + hw, hy + hw * 0.3], fill=ACCENT, width=thickness
    )
    d.line(
        [hx, hy + hw * 0.3, hx + hw, hy + hw * 0.3], fill=ACCENT, width=thickness
    )

    # 锁扣
    cw = size * 0.10
    d.rounded_rectangle(
        [size * 0.5 - cw / 2, by - size * 0.02, size * 0.5 + cw / 2, by + size * 0.09],
        radius=size * 0.02,
        fill=ACCENT,
    )
    return img


def main() -> None:
    ICON_DIR.mkdir(parents=True, exist_ok=True)
    base = draw_icon(BASE)

    for name, px in [
        ("32x32.png", 32),
        ("128x128.png", 128),
        ("128x128@2x.png", 256),
        ("icon.png", 512),
        ("Square30x30Logo.png", 30),
        ("Square44x44Logo.png", 44),
        ("Square71x71Logo.png", 71),
        ("Square89x89Logo.png", 89),
        ("Square107x107Logo.png", 107),
        ("Square142x142Logo.png", 142),
        ("Square150x150Logo.png", 150),
        ("Square284x284Logo.png", 284),
        ("Square310x310Logo.png", 310),
        ("StoreLogo.png", 50),
    ]:
        base.resize((px, px), Image.LANCZOS).save(ICON_DIR / name)

    base.save(
        ICON_DIR / "icon.ico",
        sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)],
    )
    print(f"图标已生成: {ICON_DIR}")


if __name__ == "__main__":
    main()
