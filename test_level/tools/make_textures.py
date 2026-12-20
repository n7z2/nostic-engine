"""Draws the textures of the test apartment.

    python3 test_level/tools/make_textures.py      (needs Pillow and numpy)

Tiling ones cover 1 metre. They are drawn at 22 px per cm and scaled down to the
density below. Run make_furniture.py afterwards: models contain their textures.
"""
import math
import random

import numpy as np
from PIL import Image, ImageDraw, ImageFont

from assets import asset

# Pixels per cm. The test rooms of make_texture_test.py compare others.
WORLD = 5
HERO = 10  # things the player holds or reads

N = 2200  # 1 metre at 22 px per cm
CM = N / 100


def noise(rng, cell, amount):
    """Smooth repeating noise with spots of `cell` pixels."""
    n = max(2, round(N / cell))
    small = rng.normal(0, 1, (n, n)).astype(np.float32)
    small = np.pad(small, 2, mode="wrap")
    size = round(N * (n + 4) / n)
    image = Image.fromarray(small).resize((size, size), Image.BICUBIC)
    edge = round(N * 2 / n)
    return np.asarray(image)[edge : edge + N, edge : edge + N] * amount


def surface(colour, layers, seed=1):
    rng = np.random.default_rng(seed)
    grey = sum(noise(rng, cell, amount) for cell, amount in layers)
    return Image.fromarray(np.clip(np.array(colour, np.float32) + grey[..., None], 0, 255).astype(np.uint8))


def shade(colour, amount):
    return tuple(max(0, min(255, int(c * amount))) for c in colour)


def box(draw, x0, y0, x1, y1, fill):
    draw.rectangle([x0 * CM, y0 * CM, x1 * CM - 1, y1 * CM - 1], fill=fill)


def planks(colour, rows):
    rng = random.Random(7)
    image = Image.new("RGB", (N, N), colour)
    draw = ImageDraw.Draw(image)
    height = 100 / rows
    for row in range(rows):
        top = row * height
        tone = shade(colour, rng.uniform(0.8, 1.1))
        box(draw, 0, top, 100, top + height, tone)
        for _ in range(int(260 * height / 12)):  # grain
            x, y = rng.uniform(-20, 100), top + rng.uniform(0, height)
            length, wave = rng.uniform(5, 45), rng.uniform(-0.3, 0.3)
            points = [((x + length * t / 8) * CM, (y + wave * math.sin(t * 0.8)) * CM) for t in range(9)]
            for shift in (0, N):  # wrap around
                moved = [(px + shift, py) for px, py in points]
                draw.line(moved, fill=shade(tone, rng.uniform(0.72, 1.14)), width=rng.choice((1, 2, 2, 4)))
        for _ in range(2):  # knots
            x, y = rng.uniform(6, 94), top + rng.uniform(0.3, 0.7) * height
            for r in (1.5, 1.1, 0.7, 0.35):
                draw.ellipse([(x - r * 1.6) * CM, (y - r) * CM, (x + r * 1.6) * CM, (y + r) * CM], outline=shade(tone, 0.6), width=3)
        box(draw, 0, top, 100, top + 0.35, shade(colour, 0.3))
        joint = rng.uniform(5, 95)
        box(draw, joint, top, joint + 0.35, top + height, shade(colour, 0.3))
        for nail in (joint - 1.2, joint + 1.5):
            for y in (top + 0.2 * height, top + 0.8 * height):
                draw.ellipse([(nail - 0.2) * CM, (y - 0.2) * CM, (nail + 0.2) * CM, (y + 0.2) * CM], fill=shade(colour, 0.35))
    return grain(image, 4)


def grain(image, amount, cell=2, seed=3):
    rng = np.random.default_rng(seed)
    data = np.asarray(image, np.float32) + noise(rng, cell, amount)[..., None]
    return Image.fromarray(np.clip(data, 0, 255).astype(np.uint8))


def tiles(colour, count, grout):
    rng = random.Random(5)
    image = surface(colour, [(300, 6), (40, 2)])
    draw = ImageDraw.Draw(image)
    size = 100 / count
    for row in range(count):
        for column in range(count):
            x, y = column * size, row * size
            box(draw, x + 0.5, y + 0.5, x + size - 0.3, y + 0.8, shade(colour, 1.16))
            box(draw, x + 0.5, y + 0.5, x + 0.8, y + size - 0.3, shade(colour, 1.1))
            if rng.random() < 0.3:  # crack
                px, py = x + rng.uniform(0.2, 0.8) * size, y + 0.6
                while py < y + size - 0.6:
                    nx, ny = px + rng.uniform(-0.6, 0.6), py + rng.uniform(0.3, 0.9)
                    draw.line([px * CM, py * CM, nx * CM, ny * CM], fill=shade(colour, 0.6), width=2)
                    px, py = nx, ny
            box(draw, x, y, x + size, y + 0.5, grout)
            box(draw, x, y, x + 0.5, y + size, grout)
    return grain(image, 4)


def wallpaper(colour, stripe):
    image = surface(colour, [(400, 5), (60, 2)])
    draw = ImageDraw.Draw(image, "RGBA")
    for i in range(4):
        x = i * 25
        box(draw, x, 0, x + 9, 100, (*stripe, 90))
        for line in (0.5, 8.2):
            box(draw, x + line, 0, x + line + 0.25, 100, (*stripe, 200))
        for j in range(4):
            cx, cy = x + 17, j * 25 + 12.5
            for turn in range(8):  # flower
                a = turn * math.pi / 4
                px, py, r = cx + 2 * math.cos(a), cy + 2 * math.sin(a), 1.15
                draw.ellipse([(px - r) * CM, (py - r) * CM, (px + r) * CM, (py + r) * CM], fill=(*stripe, 120), outline=(*stripe, 255), width=3)
            draw.ellipse([(cx - 0.7) * CM, (cy - 0.7) * CM, (cx + 0.7) * CM, (cy + 0.7) * CM], fill=(*shade(stripe, 0.7), 255))
            box(draw, cx - 0.1, cy + 3.2, cx + 0.1, cy + 7, (*stripe, 220))
    return grain(image, 4)


def fabric(colour, quilt):
    data = np.asarray(surface(colour, [(300, 6), (3, 5)]), np.float32)
    y, x = np.mgrid[0:N, 0:N]
    thread = N / 400  # 2.5 mm
    over = ((x // (N / 400)).astype(int) + (y // thread).astype(int)) % 2
    round_ = np.where(over == 0, np.sin(np.pi * (x % thread) / thread), np.sin(np.pi * (y % thread) / thread))
    data *= (0.72 + 0.36 * round_)[..., None]
    if quilt:
        period = N / 10
        seam = np.minimum(np.abs((x + y) % period - period / 2), np.abs((x - y) % period - period / 2))
        data *= (1 - 0.4 * np.exp(-((seam / (0.35 * CM)) ** 2)))[..., None]
    return Image.fromarray(np.clip(data, 0, 255).astype(np.uint8))


def metal(colour):
    rng = np.random.default_rng(9)
    brushed = np.repeat(rng.normal(0, 7, (N, 1)), N, axis=1)
    data = np.asarray(surface(colour, [(400, 4), (2, 3)]), np.float32) + brushed[..., None]
    return Image.fromarray(np.clip(data, 0, 255).astype(np.uint8))


def vhs_tape(density, last_line="Tape 3 of 9,  SP,  180 min"):
    """The front of a cassette (18.8 x 10.3 cm) above a 2.5 cm strip for its
    sides, at `density` pixels per cm. Drawn large and scaled down, so every
    density shows the same tape. `last_line` is written at the label's bottom."""
    big = 60
    image = Image.new("RGB", (int(18.8 * big), int(12.8 * big)), (22, 22, 25))
    draw = ImageDraw.Draw(image)
    cm = lambda *v: [int(x * big) for x in v]
    text = lambda x, y, s, size, ink: draw.text(cm(x, y), s, ink, ImageFont.load_default(size * big))
    for i in range(48):
        y = 0.4 + i * 0.2
        draw.line(cm(0.3, y, 18.5, y), fill=(30, 30, 34), width=4)
    draw.rounded_rectangle(cm(0.15, 0.15, 18.65, 10.15), big // 4, outline=(52, 52, 58), width=8)
    for x in (3.0, 15.8):  # windows with the reels
        draw.rounded_rectangle(cm(x - 2.2, 2.6, x + 2.2, 7.6), big // 3, fill=(48, 40, 36), outline=(70, 70, 76), width=8)
        draw.ellipse(cm(x - 1.9, 3.2, x + 1.9, 7.0), fill=(30, 22, 20))
        draw.ellipse(cm(x - 1.2, 3.9, x + 1.2, 6.3), fill=(206, 204, 196))
        draw.ellipse(cm(x - 0.75, 4.35, x + 0.75, 5.85), fill=(26, 26, 28))
        for i in range(6):
            a = math.radians(i * 60 + 15)
            draw.line(cm(x + 0.75 * math.cos(a), 5.1 + 0.75 * math.sin(a), x + 0.4 * math.cos(a), 5.1 + 0.4 * math.sin(a)), fill=(206, 204, 196), width=14)
    draw.rectangle(cm(5.6, 1.2, 13.2, 8.8), fill=(214, 205, 180))
    draw.rectangle(cm(5.6, 1.2, 13.2, 2.4), fill=(168, 44, 40))
    text(5.8, 1.35, "VHS  E-180", 0.8, (240, 232, 214))
    for y in (4.2, 5.5, 6.8):
        draw.line(cm(5.9, y, 12.9, y), fill=(150, 160, 178), width=4)
    ink = (28, 34, 84)
    text(6.0, 3.0, "CAM 03", 1.2, ink)
    text(6.0, 4.55, "14 NOV 98  02:47", 0.8, ink)
    text(6.0, 5.8, "DO NOT WATCH", 0.85, (150, 26, 26))
    text(6.0, 7.1, "Property of Alder St. Security", 0.42, (70, 66, 58))
    text(6.0, 7.8, last_line, 0.55, (70, 66, 58))
    size = (round(18.8 * density), round(12.8 * density))
    return image.resize(size, Image.LANCZOS)


def leaf(density):
    """A palm frond, 20 x 60 cm with its tip at the top, at `density` pixels per
    cm; see-through round its leaflets (a cut-out: alpha is 0 or 255). Drawn
    large and scaled down, so every density shows the same leaf."""
    big, wide, high = 40, 20, 60
    rng = random.Random(11)
    green = (44, 84, 38)
    image = Image.new("RGB", (wide * big, high * big), green)  # green under the holes too: they aren't seen at its edge
    mask = Image.new("L", image.size, 0)
    draw, cut = ImageDraw.Draw(image), ImageDraw.Draw(mask)
    cm = lambda points: [(x * big, y * big) for x, y in points]

    def both(points, tone):
        draw.polygon(cm(points), fill=tone)
        cut.polygon(cm(points), fill=255)

    middle = wide / 2
    for i in range(15):
        along = i / 14  # 0 at the tip
        root = 5.5 + along * 41
        reach = 9.4 * math.sin(math.pi * (0.16 + 0.74 * along)) ** 0.7
        for side in (-1, 1):
            tone = shade(green, rng.uniform(0.75, 1.3))
            length, rise = reach * rng.uniform(0.88, 1.0), rng.uniform(3.6, 4.8)
            tip = (middle + side * length, root - rise)
            bow = (middle + side * length * 0.5, root - rise * 0.75)
            under = (middle + side * length * 0.55, root - rise * 0.2 + 0.9)
            both([(middle, root - 0.3), bow, tip, under, (middle, root + 1.0)], tone)
            draw.line(cm([(middle, root + 0.3), tip]), fill=shade(tone, 0.7), width=big // 5)
    both([(middle - 0.35, 5), (middle, 0.3), (middle + 0.35, 5)], shade(green, 1.2))
    both([(middle - 0.35, 4), (middle + 0.35, 4), (middle + 0.6, high), (middle - 0.6, high)], shade(green, 0.65))
    size = (round(wide * density), round(high * density))
    image, mask = image.resize(size, Image.LANCZOS), mask.resize(size, Image.LANCZOS)
    image.putalpha(mask.point(lambda a: 255 if a > 127 else 0))
    return image


TEXTURES = {
    "floor_wood": lambda: planks((122, 84, 52), 8),
    "wood_dark": lambda: planks((86, 56, 36), 4),
    "tile_kitchen": lambda: tiles((176, 172, 156), 4, (92, 88, 80)),
    "tile_wall": lambda: tiles((196, 200, 192), 8, (120, 122, 116)),
    "wallpaper_green": lambda: wallpaper((140, 146, 118), (96, 108, 84)),
    "wallpaper_red": lambda: wallpaper((146, 108, 100), (106, 66, 66)),
    "concrete": lambda: surface((118, 116, 112), [(500, 8), (80, 5), (12, 5), (3, 6)]),
    "plaster": lambda: surface((186, 180, 166), [(500, 5), (30, 4), (6, 5)]),
    "carpet": lambda: surface((78, 66, 88), [(400, 5), (30, 5), (5, 9), (2, 12)]),
    "fabric_sofa": lambda: fabric((104, 74, 62), False),
    "fabric_bed": lambda: fabric((122, 128, 150), True),
    "metal": lambda: metal((150, 152, 154)),
}


def scaled(master, density):
    size = density * 100
    image = master if size == N else master.resize((size, size), Image.LANCZOS)
    return image.quantize(256)


if __name__ == "__main__":
    for name, make in TEXTURES.items():
        scaled(make(), WORLD).save(asset(f"{name}.png"))
    vhs_tape(HERO).quantize(256).save(asset("vhs_tape.png"))
    leaf(WORLD).save(asset("leaf.png"))
