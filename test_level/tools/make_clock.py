"""The clock on the living room's wall: its model, with a pendulum that swings, and its sounds.

Writes `assets/Meshes/Living Room/Living Room Props/wall_clock.glb` and
`assets/Sounds/Clock/tick.wav` and `tock.wav` (everything is made here, no Blender
needed; Pillow draws the face). As a model from Blender would be: 1 unit is 1 metre, its
front faces +Z (-Y in Blender), its back is at 0, its clip "Swing" has a key for each of
its frames, 30 a second. The moments it's heard at are events in its import settings
(`wall_clock.glb.import.ron`), not made here.
"""
import io
import json
import math
import random
import struct
import wave

from PIL import Image, ImageDraw

from assets import ASSETS
from make_key import Mesh

MODEL = ASSETS / "Meshes/Living Room/Living Room Props/wall_clock.glb"
SOUNDS = ASSETS / "Sounds/Clock"
SIZE = 128
FACE = (0, 0, 72, 72)
WOOD = (76, 2, 126, 70)
BRASS = (4, 78, 60, 124)
DARK = (68, 78, 124, 124)

RATE = 30  # frames a second
SWING = 2 * RATE  # there and back: two seconds
PIVOT = (0.0, 0.14, 0.045)  # what the pendulum hangs from
WIDEST = math.radians(9)


def texture():
    rng = random.Random(11)
    image = Image.new("RGB", (SIZE, SIZE), (24, 15, 10))
    px = image.load()
    for y in range(SIZE):
        for x in range(SIZE):
            if x >= 72 and y < 72:
                base, grain = (78, 46, 27), 0.16 * math.sin(x * 1.7 + 1.3 * math.sin(y * 0.09))
            elif x < 64:
                base, grain = (158, 122, 58), 0.10 if (x + y) % 13 < 2 else 0.0
            else:
                base, grain = (30, 19, 13), 0.0
            light = 1.0 + grain + (rng.random() - 0.5) * 0.14
            px[x, y] = tuple(max(0, min(255, int(c * light))) for c in base)
    draw = ImageDraw.Draw(image)
    draw.rectangle((0, 0, 72, 72), fill=(60, 35, 21))
    draw.ellipse((2, 2, 70, 70), fill=(150, 116, 56))
    draw.ellipse((6, 6, 66, 66), fill=(205, 194, 164))
    at = lambda hour, far: (36 + far * math.sin(math.tau * hour / 12), 36 - far * math.cos(math.tau * hour / 12))
    for hour in range(12):
        draw.line((at(hour, 27), at(hour, 22 if hour % 3 == 0 else 24)), fill=(38, 28, 22), width=2)
    # Ten past three.
    draw.line(((36, 36), at(3 + 1 / 6, 14)), fill=(22, 16, 14), width=3)
    draw.line(((36, 36), at(2, 21)), fill=(22, 16, 14), width=2)
    draw.ellipse((33, 33, 39, 39), fill=(120, 90, 40))
    return image


def case():
    """The case: open below the face, where the pendulum is seen."""
    mesh = Mesh()
    box = lambda x0, y0, x1, y1, z0, z1, area, front=None: mesh.prism([(x0, y0), (x1, y0), (x1, y1), (x0, y1)], z0, z1, area, front)
    box(-0.11, -0.24, 0.11, 0.24, 0.0, 0.012, DARK)  # its back
    for side in (-1, 1):
        x = sorted((side * 0.11, side * 0.092))
        box(x[0], -0.24, x[1], 0.24, 0.012, 0.085, WOOD)
    box(-0.125, -0.262, 0.125, -0.24, 0.0, 0.095, WOOD)
    box(-0.125, 0.24, 0.125, 0.262, 0.0, 0.095, WOOD)
    box(-0.07, 0.262, 0.07, 0.285, 0.0, 0.08, WOOD)
    box(-0.092, 0.056, 0.092, 0.24, 0.055, 0.082, WOOD, FACE)
    return mesh


def pendulum():
    mesh = Mesh()
    mesh.prism([(-0.003, -0.27), (0.003, -0.27), (0.003, 0.0), (-0.003, 0.0)], -0.0015, 0.0015, BRASS)
    disc = [(0.034 * math.cos(math.tau * i / 12), -0.285 + 0.034 * math.sin(math.tau * i / 12)) for i in range(12)]
    for i in range(0, 12, 2):  # a fan of four-cornered pieces, from its middle
        a, b, c = disc[i], disc[i + 1], disc[(i + 2) % 12]
        mesh.prism([(0.0, -0.285), a, b, c], -0.005, 0.005, BRASS)
    return mesh


def write():
    picture = io.BytesIO()
    texture().save(picture, "PNG", optimize=True)
    views, accessors, data = [], [], bytearray()

    def add(values, kind, letter, width, ends=False):
        data.extend(b"\0" * (-len(data) % 4))
        rows = [v if isinstance(v, tuple) else (v,) for v in values]
        raw = b"".join(struct.pack(f"<{width}{letter}", *row) for row in rows)
        views.append({"buffer": 0, "byteOffset": len(data), "byteLength": len(raw)})
        data.extend(raw)
        of = {1: "SCALAR", 2: "VEC2", 3: "VEC3", 4: "VEC4"}[width]
        accessor = {"bufferView": len(views) - 1, "componentType": kind, "count": len(rows), "type": of}
        if ends:
            accessor["min"], accessor["max"] = ([f(row[i] for row in rows) for i in range(width)] for f in (min, max))
        accessors.append(accessor)
        return len(accessors) - 1

    meshes = []
    for name, mesh in (("Case", case()), ("Pendulum", pendulum())):
        attributes = {"POSITION": add(mesh.places, 5126, "f", 3, True), "NORMAL": add(mesh.normals, 5126, "f", 3), "TEXCOORD_0": add(mesh.uvs, 5126, "f", 2)}
        meshes.append({"name": name, "primitives": [{"attributes": attributes, "indices": add(mesh.indices, 5123, "H", 1), "material": 0}]})
    # It starts at its furthest to the right, and is there again at the end.
    turns = [WIDEST * math.cos(math.tau * frame / SWING) for frame in range(SWING + 1)]
    times = add([frame / RATE for frame in range(SWING + 1)], 5126, "f", 1, True)
    keys = add([(0.0, 0.0, math.sin(turn / 2), math.cos(turn / 2)) for turn in turns], 5126, "f", 4)
    data.extend(b"\0" * (-len(data) % 4))
    views.append({"buffer": 0, "byteOffset": len(data), "byteLength": len(picture.getvalue())})
    data.extend(picture.getvalue())
    data.extend(b"\0" * (-len(data) % 4))
    gltf = {
        "asset": {"version": "2.0", "generator": "make_clock.py"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"name": "wall_clock", "mesh": 0, "children": [1]}, {"name": "Pendulum", "mesh": 1, "translation": PIVOT}],
        "meshes": meshes,
        "animations": [{"name": "Swing", "samplers": [{"input": times, "output": keys}], "channels": [{"sampler": 0, "target": {"node": 1, "path": "rotation"}}]}],
        "materials": [{"name": "Clock", "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}, "metallicFactor": 0.0, "roughnessFactor": 0.8}}],
        "textures": [{"source": 0, "sampler": 0}],
        "samplers": [{"magFilter": 9728, "minFilter": 9984}],
        "images": [{"name": "wall_clock", "mimeType": "image/png", "bufferView": len(views) - 1}],
        "accessors": accessors,
        "bufferViews": views,
        "buffers": [{"byteLength": len(data)}],
    }
    text = json.dumps(gltf, separators=(",", ":")).encode()
    text += b" " * (-len(text) % 4)
    whole = 12 + 8 + len(text) + 8 + len(data)
    MODEL.write_bytes(
        struct.pack("<4sII", b"glTF", 2, whole)
        + struct.pack("<I4s", len(text), b"JSON") + text
        + struct.pack("<I4s", len(data), b"BIN\0") + bytes(data)
    )
    print(f"{MODEL}: {sum(a['count'] for a in accessors if a['componentType'] == 5123) // 3} triangles, {whole} bytes")


def sound(name, pitch, seed):
    """A small wooden knock with a little metal in it: a few tones that die away, after a
    click of noise."""
    rate, rng = 22050, random.Random(seed)
    samples, low = [], 0.0
    for i in range(int(rate * 0.16)):
        t = i / rate
        tones = sum(strong * math.sin(math.tau * pitch * times * t) * math.exp(-t * dies) for times, strong, dies in ((1.0, 0.8, 70.0), (2.31, 0.45, 110.0), (5.2, 0.22, 160.0)))
        low += 0.45 * ((rng.random() * 2 - 1) - low)
        samples.append(tones + 1.1 * low * math.exp(-t * 420.0))
    loudest = max(abs(s) for s in samples)
    fade = lambda i: min(1.0, i / 12, (len(samples) - i) / 200)
    SOUNDS.mkdir(parents=True, exist_ok=True)
    with wave.open(str(SOUNDS / name), "wb") as file:
        file.setnchannels(1)
        file.setsampwidth(2)
        file.setframerate(rate)
        file.writeframes(b"".join(struct.pack("<h", int(s / loudest * 0.5 * fade(i) * 32767)) for i, s in enumerate(samples)))
    print(SOUNDS / name)


if __name__ == "__main__":
    write()
    sound("tick.wav", 930.0, 3)
    sound("tock.wav", 760.0, 4)
