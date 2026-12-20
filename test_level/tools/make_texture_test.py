"""Makes the level TextureTest: the apartment's living room and kitchen three
times, with textures of 5, 10 and 22 pixels per cm. Keys 1, 2 and 3 switch.

    python3 test_level/tools/make_texture_test.py path/to/blender

Needs Pillow and numpy. The result is about 40 MB and not kept in git. Every
texture is drawn once at 22 px per cm and scaled down, so all three rooms show
the same picture.
"""
import pathlib
import re
import subprocess
import sys

from make_textures import TEXTURES, leaf, scaled, vhs_tape

ROOT = pathlib.Path(__file__).resolve().parents[1]
OUT = ROOT / "assets/texture_test"
DENSITIES = (5, 10, 22)
SPACING = 30


def make_level():
    """Copies the objects left of the apartment's middle wall."""
    text = (ROOT / "assets/levels/Apartment.level.ron").read_text()
    head, rest = text.split("    objects: [\n")
    objects = re.findall(r"^        \(\n.*?^        \),\n", rest, re.S | re.M)
    position = re.compile(r"translation: \((\S+), (\S+), (\S+)\)")
    copies, player = [], None
    tape = objects[0]  # any object, as a template
    tape = re.sub(r"kind: .*?^            \),\n", 'kind: Model(\n                path: "models/vhs_tape.glb",\n            ),\n', tape, flags=re.S | re.M)
    tape = re.sub(r'name: ".*?"', 'name: "Tape"', tape)
    tape = position.sub("translation: (-2.5, 1.06, -1.42)", tape)
    tape = re.sub(r"rotation: .*", "rotation: (-0.34202014, 0.0, 0.0, 0.9396926),", tape)
    tape = tape.replace("static_geometry: true", "static_geometry: false")
    lamp = re.sub(r"kind: .*?^            \),\n", "kind: PointLight(\n                color: (1.0, 0.9, 0.75),\n                intensity: 2.2,\n                range: 2.6,\n                mode: Baked,\n            ),\n", tape, flags=re.S | re.M)
    lamp = position.sub("translation: (-2.5, 2.1, -0.7)", lamp).replace('"Tape"', '"Bar Light"')
    for i, density in enumerate(DENSITIES):
        for source in objects + [tape, lamp]:
            x, y, z = map(float, position.search(source).groups())
            # One player, and one Hands (the player's E), Inventory and Flashlight, each on its own object.
            once = 'kind: Player' in source or any(f'class: "{c}"' in source for c in ("Hands", "Inventory", "Flashlight"))
            # No time going by: its light and window have other names here.
            night = 'class: "NightPassing"' in source
            if x > 1.05 or "kind: Sound" in source or night or (i > 0 and once):
                continue
            copy = position.sub(f"translation: ({x + i * SPACING}, {y}, {z})", source)
            copy = re.sub(r'name: "(.*?)"', rf'name: "{density} px: \1"', copy, count=1)
            copy = re.sub(r'"[^"\n]*/(\w+)\.png"', rf'"texture_test/{density}/\1.png"', copy)
            copy = re.sub(r'"[^"\n]*/(\w+)\.glb"', rf'"texture_test/{density}/\1.gltf"', copy)
            if 'class: "Door"' in copy:
                copy = copy.replace("fields: {", 'fields: {\n                    "locked": true,')
            copies.append(copy)
    fields = f'class: "RoomSwitch",\n                fields: {{"spacing": {SPACING}.0}},\n            )),'
    switch = re.sub(r"kind: .*?^            \),\n", "kind: Empty,\n", tape, flags=re.S | re.M)
    switch = switch.replace('"Tape"', '"Keys 1 2 3"').replace("actor: None,", f"actor: Some((\n                {fields}")
    text = head.replace('"Apartment"', '"TextureTest"') + "    objects: [\n" + "".join(copies + [switch]) + "    ],\n)"
    (ROOT / "assets/levels/TextureTest.level.ron").write_text(text)


def main():
    for density in DENSITIES:
        (OUT / str(density)).mkdir(parents=True, exist_ok=True)
        vhs_tape(density, f"texture: {density} px per cm").save(OUT / str(density) / "vhs_tape.png")
        leaf(density).save(OUT / str(density) / "leaf.png")
    for name, draw in TEXTURES.items():
        master = draw()
        for density in DENSITIES:
            scaled(master, density).save(OUT / str(density) / f"{name}.png")
        print(name)
    blender = sys.argv[1]
    script = pathlib.Path(__file__).with_name("make_furniture.py")

    def native(path):  # Windows Blender started from WSL
        if blender.endswith(".exe") and sys.platform == "linux":
            return subprocess.check_output(["wslpath", "-w", path], text=True).strip()
        return str(path)

    for density in DENSITIES:
        subprocess.run(
            [blender, "--background", "--python", native(script), "--", native(OUT / str(density))],
            check=True,
            stdout=subprocess.DEVNULL,
        )
    make_level()


if __name__ == "__main__":
    main()
