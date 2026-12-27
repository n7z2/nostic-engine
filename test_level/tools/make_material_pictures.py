"""Draws the pictures the Apartment's block materials read.

    python3 test_level/tools/make_material_pictures.py      (needs Pillow and numpy)

- tv_static.png: the living room TV's static, 8 frames of snow in 4 columns and 2 rows,
  read one after another by the TV Static material's Frames block.
- shine_room.png: an environment picture (a sphere map: a shiny ball in a dim room with
  a window), read where the kitchen sink and tap shine by Steel Shine's Reflection UV.
"""
import numpy as np
from PIL import Image

from assets import ASSETS

FRAME = (48, 36)  # one frame's width and height, in pixels
COLUMNS, ROWS = 4, 2


def static_frame(rng):
    w, h = FRAME
    snow = rng.normal(0.55, 0.22, (h, w))
    # Rows of the picture lighter or darker, as a badly tuned set's.
    snow += rng.normal(0.0, 0.06, (h, 1))
    # One rolling band, brighter.
    band = rng.integers(0, h)
    rows = np.arange(h)[:, None]
    snow += 0.18 * np.exp(-(((rows - band) % h) / 3.0) ** 2)
    # Every other line a little darker.
    snow[1::2] *= 0.85
    grey = np.clip(snow, 0, 1)
    tint = np.array([0.92, 0.97, 1.0])
    return (grey[..., None] * tint * 255).astype(np.uint8)


def tv_static():
    rng = np.random.default_rng(13)
    w, h = FRAME
    sheet = np.zeros((h * ROWS, w * COLUMNS, 3), np.uint8)
    for n in range(COLUMNS * ROWS):
        x, y = n % COLUMNS, n // COLUMNS
        sheet[y * h : (y + 1) * h, x * w : (x + 1) * w] = static_frame(rng)
    Image.fromarray(sheet).save(ASSETS / "Textures" / "Living Room" / "tv_static.png")


def shine_room(size=64):
    # Each pixel of the ball: the direction it reflects (view space, +z toward the camera).
    v, u = np.mgrid[0:size, 0:size]
    x = (u + 0.5) / size * 2 - 1
    y = 1 - (v + 0.5) / size * 2
    inside = x * x + y * y <= 1
    z = np.sqrt(np.clip(1 - x * x - y * y, 0, 1))
    # The ball's normal, and the camera's ray (0, 0, -1) off it.
    n = np.stack([x, y, z], -1)
    ray = np.array([0, 0, -1.0]) - 2 * (n @ np.array([0, 0, -1.0]))[..., None] * n
    up = ray[..., 1]
    # Dark floor, dim walls, a greyer ceiling.
    light = np.where(up > 0, 0.22 + 0.25 * up, 0.12 + 0.08 * up)[..., None] * np.array([0.85, 0.9, 1.0])
    # A cold window up on one side, and a warm lamp on the other.
    def spot(direction, colour, width):
        d = np.array(direction, float)
        d /= np.linalg.norm(d)
        near = np.clip(ray @ d, 0, 1)
        return (near ** width)[..., None] * np.array(colour)
    light += spot((-0.6, 0.5, 0.4), (0.55, 0.7, 0.95), 40)
    light += spot((0.7, 0.3, -0.5), (1.0, 0.75, 0.45), 60)
    light[~inside] = 0.1
    Image.fromarray((np.clip(light, 0, 1) * 255).astype(np.uint8)).save(ASSETS / "Textures" / "Shared" / "shine_room.png")


tv_static()
shine_room()
