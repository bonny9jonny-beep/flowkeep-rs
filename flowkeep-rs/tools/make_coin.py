#!/usr/bin/env python3
"""Рисует анимацию подбрасывания монетки: assets/coin_heads.mp4 (итог «Орёл») и
assets/coin_tails.mp4 (итог «Решка»). Нужны Pillow, numpy и ffmpeg.
Запуск: python3 tools/make_coin.py"""
import math, shutil, subprocess, sys, tempfile
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFont

SIZE = 512            # размер кадра
R = 150               # радиус монеты
FPS = 30
TOSS_SEC = 2.0        # полёт
BOUNCE_SEC = 0.45     # отскок после приземления
HOLD_SEC = 1.0        # финальная пауза
BG_TOP = np.array([28, 36, 48], dtype=np.float32)
BG_BOTTOM = np.array([14, 18, 26], dtype=np.float32)
FONT = "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"
OUT = Path(__file__).resolve().parent.parent / "assets"


def background() -> Image.Image:
    t = np.linspace(0, 1, SIZE, dtype=np.float32)[:, None, None]
    arr = BG_TOP * (1 - t) + BG_BOTTOM * t
    arr = np.repeat(arr, SIZE, axis=1)
    return Image.fromarray(arr.astype(np.uint8), "RGB")


def metal_disc(size: int, light, dark) -> Image.Image:
    """Круг с объёмным металлическим градиентом (блик сверху слева)."""
    yy, xx = np.mgrid[0:size, 0:size].astype(np.float32)
    cx = cy = size / 2
    dist = np.sqrt((xx - cx) ** 2 + (yy - cy) ** 2) / (size / 2)
    hx, hy = cx - size * 0.22, cy - size * 0.22
    hl = np.clip(1 - np.sqrt((xx - hx) ** 2 + (yy - hy) ** 2) / (size * 0.75), 0, 1)
    k = np.clip(0.35 + 0.65 * hl - 0.25 * dist, 0, 1)[..., None]
    rgb = np.array(dark, np.float32) * (1 - k) + np.array(light, np.float32) * k
    alpha = (dist <= 1.0).astype(np.uint8) * 255
    img = Image.fromarray(np.dstack([rgb.astype(np.uint8), alpha]), "RGBA")
    return img


def face(kind: str) -> Image.Image:
    d = 2 * R
    light, dark = (236, 214, 150), (176, 134, 52)       # золото
    img = metal_disc(d, light, dark)
    g = ImageDraw.Draw(img)
    # ободок и внутреннее кольцо
    g.ellipse([4, 4, d - 5, d - 5], outline=(120, 86, 28, 255), width=6)
    g.ellipse([26, 26, d - 27, d - 27], outline=(124, 90, 32, 255), width=3)
    # звёздочки по кругу
    for i in range(24):
        a = 2 * math.pi * i / 24
        x, y = R + (R - 15) * math.cos(a), R + (R - 15) * math.sin(a)
        g.ellipse([x - 3, y - 3, x + 3, y + 3], fill=(124, 90, 32, 255))
    ink = (110, 78, 20, 255)
    if kind == "heads":
        big, small = ImageFont.truetype(FONT, 78), ImageFont.truetype(FONT, 30)
        g.text((R, R - 8), "ОРЁЛ", font=big, fill=ink, anchor="mm")
        g.text((R, R + 62), "★ ★ ★", font=small, fill=ink, anchor="mm")
    else:
        big, mid = ImageFont.truetype(FONT, 118), ImageFont.truetype(FONT, 46)
        g.text((R, R - 22), "1", font=big, fill=ink, anchor="mm")
        g.text((R, R + 66), "РЕШКА", font=mid, fill=ink, anchor="mm")
    return img


def render(result: str, out_file: Path) -> None:
    heads, tails = face("heads"), face("tails")
    bg = background()
    toss = int(TOSS_SEC * FPS)
    bounce = int(BOUNCE_SEC * FPS)
    hold = int(HOLD_SEC * FPS)
    total_turn = 6 * math.pi + (math.pi if result == "tails" else 0)   # орёл — чётное число полуоборотов
    base_y = SIZE * 0.62
    height = 170
    tmp = Path(tempfile.mkdtemp(prefix="coin_"))
    n = 0

    def frame(theta: float, y: float, lift: float) -> None:
        nonlocal n
        img = bg.copy().convert("RGBA")
        # тень на полу: меньше и бледнее, когда монета выше
        sh_w = int(R * (1.55 - 0.5 * lift))
        sh_h = int(R * 0.30 * (1.2 - 0.5 * lift))
        shadow = Image.new("RGBA", img.size, (0, 0, 0, 0))
        ImageDraw.Draw(shadow).ellipse(
            [SIZE / 2 - sh_w, base_y + R * 0.95 - sh_h, SIZE / 2 + sh_w, base_y + R * 0.95 + sh_h],
            fill=(0, 0, 0, int(120 * (1 - 0.6 * lift))))
        img = Image.alpha_composite(img, shadow)
        c = math.cos(theta)
        face_img = heads if c >= 0 else tails
        h = max(3, int(2 * R * abs(c)))
        edge = int(16 * (1 - abs(c)) + 5)
        # ребро монеты (тёмное золото) сзади лицевой стороны
        edge_layer = Image.new("RGBA", img.size, (0, 0, 0, 0))
        ed = ImageDraw.Draw(edge_layer)
        cy = int(y)
        sign = 1 if c >= 0 else -1
        ed.ellipse([SIZE / 2 - R, cy - h // 2 + sign * edge, SIZE / 2 + R, cy + h // 2 + sign * edge],
                   fill=(132, 96, 34, 255))
        img = Image.alpha_composite(img, edge_layer)
        scaled = face_img.resize((2 * R, h), Image.LANCZOS)
        # затемняем, когда монета повёрнута ребром
        shade = int(255 * (0.55 + 0.45 * abs(c)))
        dark = Image.new("RGBA", scaled.size, (0, 0, 0, 255 - shade))
        scaled = Image.alpha_composite(scaled, Image.composite(dark, Image.new("RGBA", scaled.size, (0, 0, 0, 0)), scaled.split()[3]))
        img.alpha_composite(scaled, (int(SIZE / 2 - R), int(cy - h / 2)))
        img.convert("RGB").save(tmp / f"f_{n:04d}.png")
        n += 1

    for i in range(toss):
        s = i / (toss - 1)
        eased = 1 - (1 - s) ** 2.2                       # быстрое вращение в начале, затухание к концу
        theta = total_turn * eased
        lift = 4 * s * (1 - s)                           # парабола полёта
        frame(theta, base_y - height * lift, lift)
    for i in range(bounce):
        s = i / (bounce - 1)
        lift = 0.18 * abs(math.sin(math.pi * 2 * s)) * (1 - s)
        frame(total_turn, base_y - height * lift, lift)
    for _ in range(hold):
        frame(total_turn, base_y, 0)

    out_file.parent.mkdir(parents=True, exist_ok=True)
    subprocess.run([
        "ffmpeg", "-y", "-v", "error", "-framerate", str(FPS), "-i", str(tmp / "f_%04d.png"),
        "-c:v", "libx264", "-pix_fmt", "yuv420p", "-crf", "22", "-preset", "slow",
        "-movflags", "+faststart", "-an", str(out_file)], check=True)
    shutil.rmtree(tmp, ignore_errors=True)
    print(f"{out_file.name}: {out_file.stat().st_size // 1024} КБ, {n} кадров")


if __name__ == "__main__":
    if not shutil.which("ffmpeg"):
        sys.exit("нужен ffmpeg")
    render("heads", OUT / "coin_heads.mp4")
    render("tails", OUT / "coin_tails.mp4")
