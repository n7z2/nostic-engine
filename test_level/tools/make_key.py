"""Draws the Apartment's bedroom key with its name tag and writes it as a .glb.

    python test_level/tools/make_key.py

Writes `assets/Items/bedroom_key.glb` (everything is made here, no Blender needed;
Pillow draws the writing). As a model from Blender would be: 1 unit is 1 metre, its
front faces +Z (-Y in Blender), so a widget shows its label to the player; in the level
it's turned to lie on its back. Its texture is one 128 x 128 picture inside the file:
the tag's label above brass and plastic.
"""
import io
import json
import math
import pathlib
import random
import struct

from PIL import Image, ImageDraw, ImageFont

OUT = pathlib.Path(__file__).resolve().parents[1] / "assets/Items/bedroom_key.glb"
SIZE = 128
LABEL = (0, 0, 128, 70)  # the tag's front
BRASS = (4, 78, 60, 124)
PLASTIC = (68, 78, 124, 124)


def texture():
    rng = random.Random(7)
    image = Image.new("RGB", (SIZE, SIZE), (0, 0, 0))
    px = image.load()
    for y in range(SIZE):
        for x in range(SIZE):
            base = (164, 126, 58) if x < 64 else (112, 26, 24)
            light = 1.0 + (rng.random() - 0.5) * 0.18 + (0.12 if x < 64 and (x + y) % 11 < 2 else 0.0)
            px[x, y] = tuple(min(255, int(c * light)) for c in base)
    draw = ImageDraw.Draw(image)
    draw.rectangle((0, 0, 127, 70), fill=(118, 28, 26))
    draw.rectangle((5, 5, 106, 65), fill=(214, 205, 180), outline=(66, 18, 18), width=2)
    draw.ellipse((111, 28, 123, 40), fill=(40, 12, 12))  # where the ring goes through
    ink = (28, 34, 84)
    for text, y, size in (("BEDROOM", 14, 18), ("Alder St. 12 B", 40, 13)):
        font = ImageFont.load_default(size)
        left, _, right, _ = draw.textbbox((0, 0), text, font)
        draw.text((56 - (right - left) / 2 - left, y), text, ink, font)
    return image


class Mesh:
    def __init__(self):
        self.places, self.normals, self.uvs, self.indices = [], [], [], []

    def quad(self, corners, area):
        """Four corners, anticlockwise from outside; `area` of the texture on it, its
        top left at the fourth corner."""
        a, b, c = corners[0], corners[1], corners[2]
        u, v = [b[i] - a[i] for i in range(3)], [c[i] - a[i] for i in range(3)]
        n = (u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0])
        length = math.sqrt(sum(x * x for x in n))
        first = len(self.places)
        x0, y0, x1, y1 = (x / SIZE for x in area)
        self.places += corners
        self.normals += [tuple(x / length for x in n)] * 4
        self.uvs += [(x0, y1), (x1, y1), (x1, y0), (x0, y0)]
        self.indices += [first + i for i in (0, 1, 2, 0, 2, 3)]

    def prism(self, outline, z0, z1, area, front=None):
        """A convex or box `outline` (x, y), anticlockwise seen from +Z, from z0 to z1."""
        n = len(outline)
        for i in range(n):
            (xa, ya), (xb, yb) = outline[i], outline[(i + 1) % n]
            self.quad([(xa, ya, z0), (xb, yb, z0), (xb, yb, z1), (xa, ya, z1)], area)
        a, b, c, d = outline
        self.quad([(*a, z1), (*b, z1), (*c, z1), (*d, z1)], front or area)
        self.quad([(*b, z0), (*a, z0), (*d, z0), (*c, z0)], area)

    def box(self, x0, y0, x1, y1, deep, area, front=None):
        self.prism([(x0, y0), (x1, y0), (x1, y1), (x0, y1)], -deep / 2, deep / 2, area, front)

    def ring(self, x, y, inner, outer, deep, area, sides=10, squash=1.0):
        at = lambda r, i: (x + r * math.cos(math.tau * i / sides), y + r * squash * math.sin(math.tau * i / sides))
        for i in range(sides):
            a, b, c, d = at(inner, i), at(outer, i), at(outer, i + 1), at(inner, i + 1)
            self.prism([a, b, c, d], -deep / 2, deep / 2, area)


def key():
    mesh = Mesh()
    mesh.box(-0.078, -0.018, -0.012, 0.018, 0.004, PLASTIC, LABEL)
    mesh.ring(0.0, 0.0, 0.0125, 0.015, 0.0065, BRASS, 8)  # through the tag's hole and the key's
    mesh.ring(0.026, 0.0, 0.0075, 0.0155, 0.0035, BRASS, 10)
    mesh.box(0.040, -0.003, 0.084, 0.003, 0.0045, BRASS)
    mesh.box(0.066, -0.013, 0.071, -0.003, 0.003, BRASS)
    mesh.box(0.076, -0.0155, 0.082, -0.003, 0.003, BRASS)
    return mesh


def write(mesh):
    picture = io.BytesIO()
    texture().save(picture, "PNG", optimize=True)
    parts = [
        b"".join(struct.pack("<3f", *p) for p in mesh.places),
        b"".join(struct.pack("<3f", *n) for n in mesh.normals),
        b"".join(struct.pack("<2f", *t) for t in mesh.uvs),
        b"".join(struct.pack("<H", i) for i in mesh.indices),
        picture.getvalue(),
    ]
    views, data = [], b""
    for part in parts:
        views.append({"buffer": 0, "byteOffset": len(data), "byteLength": len(part)})
        data += part + b"\0" * (-len(part) % 4)
    count = len(mesh.places)
    low, high = ([f(p[i] for p in mesh.places) for i in range(3)] for f in (min, max))
    gltf = {
        "asset": {"version": "2.0", "generator": "make_key.py"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"name": "bedroom_key", "mesh": 0}],
        "meshes": [{"name": "bedroom_key", "primitives": [{"attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2}, "indices": 3, "material": 0}]}],
        "materials": [{"name": "Key", "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}, "metallicFactor": 0.0, "roughnessFactor": 0.8}}],
        "textures": [{"source": 0, "sampler": 0}],
        "samplers": [{"magFilter": 9728, "minFilter": 9984}],
        "images": [{"name": "bedroom_key", "mimeType": "image/png", "bufferView": 4}],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": count, "type": "VEC3", "min": low, "max": high},
            {"bufferView": 1, "componentType": 5126, "count": count, "type": "VEC3"},
            {"bufferView": 2, "componentType": 5126, "count": count, "type": "VEC2"},
            {"bufferView": 3, "componentType": 5123, "count": len(mesh.indices), "type": "SCALAR"},
        ],
        "bufferViews": views,
        "buffers": [{"byteLength": len(data)}],
    }
    text = json.dumps(gltf, separators=(",", ":")).encode()
    text += b" " * (-len(text) % 4)
    whole = 12 + 8 + len(text) + 8 + len(data)
    OUT.write_bytes(
        struct.pack("<4sII", b"glTF", 2, whole)
        + struct.pack("<I4s", len(text), b"JSON") + text
        + struct.pack("<I4s", len(data), b"BIN\0") + data
    )
    print(f"{OUT}: {len(mesh.indices) // 3} triangles, {whole} bytes")


if __name__ == "__main__":
    write(key())
