"""Builds the test apartment's furniture and exports each piece as .glb.
Also an example of exporting props from Blender for the engine.

    blender --background --python test_level/tools/make_furniture.py
    blender --background --python test_level/tools/make_furniture.py -- --only sofa

`--only` exports just the pieces named (commas between), leaving the others'
files as they are. Origins are on the floor, in the middle of the piece, which
faces -Y in Blender (+Z in the engine).
"""
import math
import pathlib
import sys

import bmesh
import bpy
import numpy as np

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from assets import asset  # noqa: E402

ARGS = sys.argv[sys.argv.index("--") + 1 :] if "--" in sys.argv else []
# `--only sofa,bed`: just those pieces.
ONLY = ARGS[ARGS.index("--only") + 1].split(",") if "--only" in ARGS else None
# make_texture_test.py passes a folder with other textures, to export there.
TEST = next((a for i, a in enumerate(ARGS) if not a.startswith("--") and (i == 0 or ARGS[i - 1] != "--only")), None)


def file(name):
    return str(pathlib.Path(TEST) / name if TEST else asset(name))


# Light is worked out per vertex, so no edge should be much longer than this.
MAX_EDGE = 0.2

bpy.ops.wm.read_factory_settings(use_empty=True)


def material(name, texture=None, colour=None, glow=None, maps=None, cut_out=False, rough=None):
    """`maps`: normal (or None), roughness and metallic images, seen only when
    lit per pixel. Without, `rough` or Blender's own roughness (0.5) and no
    metal. `cut_out`: holes where the texture's alpha is below one half (Alpha
    Clip), as its shadow has when lit per pixel."""
    if name in bpy.data.materials:
        return bpy.data.materials[name]
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    nodes, links = mat.node_tree.nodes, mat.node_tree.links
    shader = nodes["Principled BSDF"]

    def plug(img, into):
        node = nodes.new("ShaderNodeTexImage")
        node.image = img
        links.new(node.outputs["Color"], into)
        return node

    if texture:
        picture = plug(bpy.data.images.load(file(f"{texture}.png"), check_existing=True), shader.inputs["Base Color"])
        if cut_out:
            # The exporter writes a Round node before Alpha as Alpha Clip (glTF MASK).
            clip = nodes.new("ShaderNodeMath")
            clip.operation = "ROUND"
            links.new(picture.outputs["Alpha"], clip.inputs[0])
            links.new(clip.outputs["Value"], shader.inputs["Alpha"])
    if rough is not None:
        shader.inputs["Roughness"].default_value = rough
    if colour:
        shader.inputs["Base Color"].default_value = (*colour, 1)
    if glow:
        shader.inputs["Emission Color"].default_value = (*glow, 1)
        shader.inputs["Emission Strength"].default_value = 1
    if maps:
        normal, roughness, metallic = maps
        if normal:
            normal_map = nodes.new("ShaderNodeNormalMap")
            plug(normal, normal_map.inputs["Color"]).interpolation = "Closest"
            links.new(normal_map.outputs["Normal"], shader.inputs["Normal"])
        plug(roughness, shader.inputs["Roughness"]).interpolation = "Closest"
        plug(metallic, shader.inputs["Metallic"]).interpolation = "Closest"
    return mat


def data_image(name, values):
    """A Non-Color image (normal, roughness or metal map) from `values`, rows x
    columns x 3, rows from the bottom; kept in the .blend and the .glb only."""
    rows, columns = values.shape[:2]
    img = bpy.data.images.new(name, columns, rows, alpha=False)
    img.colorspace_settings.name = "Non-Color"
    pixels = np.ones((rows, columns, 4), dtype=np.float32)
    pixels[..., :3] = np.clip(values, 0.0, 1.0)
    img.pixels.foreach_set(pixels.ravel())
    img.pack()
    return img


def grey(values):
    return np.dstack([values] * 3)


def cloth_maps(texture, bumps, rough, rougher):
    """Normal and roughness maps for cloth, made from its colour texture as an
    artist would from a photo: darker threads lie deeper and are rougher. Half
    the texture's size (a map texel over 2 x 2 colour texels), to keep the
    file small. Not metal."""
    img = bpy.data.images.load(file(f"{texture}.png"), check_existing=True)
    columns, rows = img.size
    colour = np.array(img.pixels[:], dtype=np.float32).reshape(rows, columns, 4)[..., :3]
    light = colour @ np.array([0.2126, 0.7152, 0.0722], dtype=np.float32)
    light = light[: rows // 2 * 2, : columns // 2 * 2].reshape(rows // 2, 2, columns // 2, 2).mean(axis=(1, 3))
    height = (light - light.mean()) / max(float(light.std()), 1e-6)
    # Slopes across the texture's edges too: it repeats.
    du = (np.roll(height, -1, axis=1) - np.roll(height, 1, axis=1)) / 2
    dv = (np.roll(height, -1, axis=0) - np.roll(height, 1, axis=0)) / 2
    # Tangent space, OpenGL / glTF's way: green is up.
    n = np.dstack((-du * bumps, -dv * bumps, np.ones_like(height)))
    n /= np.linalg.norm(n, axis=2, keepdims=True)
    dark = 1.0 - (light - light.min()) / max(float(np.ptp(light)), 1e-6)
    return (
        data_image(f"{texture}_normal", n * 0.5 + 0.5),
        data_image(f"{texture}_roughness", grey(rough + (rougher - rough) * dark)),
        data_image(f"{texture}_metallic", grey(np.zeros_like(height))),
    )


def brushed_metal_maps(name, size=16):
    """Brushed metal: streaks a little rougher than others; all metal."""
    streaks = np.random.default_rng(5).random((size, 1)) * np.ones((1, size))
    return (
        None,
        data_image(f"{name}_roughness", grey(0.22 + 0.2 * streaks)),
        data_image(f"{name}_metallic", grey(np.ones((size, size)))),
    )


def finish(obj, mat, bevel):
    """Bevel, cut long edges, and map textures at 1 m per repeat."""
    mesh = obj.data
    bm = bmesh.new()
    bm.from_mesh(mesh)
    if bevel:
        bmesh.ops.bevel(bm, geom=bm.edges[:], offset=bevel, segments=2, profile=0.5, affect="EDGES")
    for _ in range(5):
        long = [e for e in bm.edges if e.calc_length() > MAX_EDGE]
        if not long:
            break
        bmesh.ops.subdivide_edges(bm, edges=long, cuts=1, use_grid_fill=True)
    uv = bm.loops.layers.uv.new("UVMap")
    for face in bm.faces:
        face.smooth = bevel > 0
        n = face.normal
        axis = max(range(3), key=lambda i: abs(n[i]))
        for loop in face.loops:
            x, y, z = loop.vert.co
            loop[uv].uv = [(y, z), (x, z), (x, y)][axis]
    bmesh.ops.triangulate(bm, faces=bm.faces)
    bm.to_mesh(mesh)
    bm.free()
    mesh.materials.append(mat)


def box(size, at, mat, bevel=0.0):
    """`at` is the middle of the bottom."""
    bpy.ops.mesh.primitive_cube_add(size=1)
    obj = bpy.context.object
    for v in obj.data.vertices:
        v.co = [v.co[i] * size[i] + at[i] + (size[2] / 2 if i == 2 else 0) for i in range(3)]
    finish(obj, mat, bevel)


def cylinder(radius, height, at, mat, top=None, sides=10):
    bpy.ops.mesh.primitive_cone_add(
        vertices=sides, radius1=radius, radius2=radius if top is None else top, depth=height
    )
    obj = bpy.context.object
    for v in obj.data.vertices:
        v.co = [v.co[i] + at[i] + (height / 2 if i == 2 else 0) for i in range(3)]
    finish(obj, mat, 0.0)


# Marks the boxes `collision_box` makes, kept apart from what's drawn.
COLLISION = "collision"


def collision_box(size, at):
    """A box the piece is solid as instead of its own triangles, never drawn: named
    `UCX_<piece>_01`, `_02`... as it's exported, Unreal's names for collision made in
    Blender (`UBX_` would do for a box too). Each must be convex; they may overlap.
    `at` is the middle of the bottom."""
    bpy.ops.mesh.primitive_cube_add(size=1)
    obj = bpy.context.object
    for v in obj.data.vertices:
        v.co = [v.co[i] * size[i] + at[i] + (size[2] / 2 if i == 2 else 0) for i in range(3)]
    obj[COLLISION] = True


def export(name, build):
    bpy.ops.object.select_all(action="SELECT")
    bpy.ops.object.delete()
    build()
    # What's drawn is joined into one object; collision boxes stay objects of their own.
    parts = [o for o in bpy.context.scene.objects if o.get(COLLISION)]
    drawn = [o for o in bpy.context.scene.objects if not o.get(COLLISION)]
    bpy.ops.object.select_all(action="DESELECT")
    for o in drawn:
        o.select_set(True)
    bpy.context.view_layer.objects.active = drawn[0]
    bpy.ops.object.join()
    obj = bpy.context.object
    obj.name = obj.data.name = name
    for i, part in enumerate(parts, 1):
        part.name = part.data.name = f"UCX_{name}_{i:02}"
    bpy.ops.object.select_all(action="SELECT")
    bpy.ops.export_scene.gltf(
        filepath=file(f"{name}.gltf" if TEST else f"{name}.glb"),
        # Separate for the test: its large textures are shared between models.
        export_format="GLTF_SEPARATE" if TEST else "GLB",
        export_keep_originals=bool(TEST),
        use_selection=True,
        export_yup=True,
        export_apply=True,
    )


wood = material("Wood", "wood_dark")
floor_wood = material("Light wood", "floor_wood")
# Its normal, roughness and metal maps show only when lit per pixel.
sofa_cloth = material("Sofa cloth", "fabric_sofa", maps=cloth_maps("fabric_sofa", 0.6, 0.85, 1.0))
sofa_feet = material("Sofa feet", colour=(0.62, 0.62, 0.64), maps=brushed_metal_maps("sofa_feet"))
bed_cloth = material("Bed cloth", "fabric_bed")
plaster = material("Plaster", "plaster")
metal = material("Metal", "metal")
concrete = material("Counter top", "concrete")
black = material("Black plastic", colour=(0.02, 0.02, 0.025))
leaves = material("Leaves", "leaf", cut_out=True, rough=0.9)
leaves.use_backface_culling = True
shade = material("Lamp shade", glow=(1.0, 0.72, 0.4))
screen = material("Screen", glow=(0.16, 0.3, 0.5))


def sofa():
    box((2.1, 0.85, 0.24), (0, 0, 0.08), sofa_cloth, 0.03)
    for x in (-0.46, 0.46):
        box((0.9, 0.7, 0.17), (x, -0.06, 0.31), sofa_cloth, 0.05)
        box((0.9, 0.2, 0.46), (x, 0.27, 0.42), sofa_cloth, 0.07)
    for x in (-1.0, 1.0):
        box((0.2, 0.9, 0.58), (x, 0, 0.06), sofa_cloth, 0.05)
        for y in (-0.36, 0.36):
            box((0.06, 0.06, 0.06), (x, y, 0), sofa_feet, 0.005)
    # Solid as four boxes, not its bevelled triangles: the seat, the back and the arms,
    # down to the floor, so nothing catches between the cushions or under it.
    collision_box((1.8, 0.85, 0.48), (0, 0, 0))
    collision_box((1.8, 0.255, 0.88), (0, 0.2975, 0))
    for x in (-1.0, 1.0):
        collision_box((0.2, 0.9, 0.64), (x, 0, 0))


def coffee_table():
    box((1.1, 0.6, 0.05), (0, 0, 0.38), wood, 0.01)
    box((1.0, 0.5, 0.03), (0, 0, 0.14), wood)
    for x in (-0.49, 0.49):
        for y in (-0.24, 0.24):
            box((0.06, 0.06, 0.38), (x, y, 0), wood)


def tv_stand():
    box((1.5, 0.45, 0.45), (0, 0, 0.03), wood, 0.01)
    for x in (-0.37, 0.37):
        box((0.68, 0.02, 0.34), (x, -0.23, 0.08), floor_wood)
    box((0.85, 0.5, 0.64), (0, 0.02, 0.48), black, 0.03)
    box((0.68, 0.02, 0.5), (0, -0.24, 0.56), screen)


def counter():
    box((2.4, 0.6, 0.84), (0, 0, 0.04), plaster)
    box((2.46, 0.66, 0.05), (0, 0, 0.88), concrete, 0.01)
    for i in range(4):
        box((0.56, 0.02, 0.74), (-0.9 + i * 0.6, -0.305, 0.1), wood, 0.005)
        box((0.14, 0.03, 0.02), (-0.9 + i * 0.6, -0.325, 0.76), metal)
    box((0.6, 0.4, 0.02), (0.5, 0, 0.93), metal, 0.005)
    cylinder(0.02, 0.28, (0.5, 0.22, 0.93), metal, sides=6)
    box((0.03, 0.2, 0.03), (0.5, 0.13, 1.2), metal)


def cabinets():
    box((2.4, 0.35, 0.65), (0, 0, 0), plaster)
    for i in range(4):
        box((0.56, 0.02, 0.6), (-0.9 + i * 0.6, -0.185, 0.025), wood, 0.005)


def fridge():
    box((0.7, 0.68, 1.75), (0, 0, 0.04), metal, 0.03)
    box((0.68, 0.03, 0.02), (0, -0.335, 1.22), black)
    for z in (0.8, 1.3):
        box((0.03, 0.05, 0.35), (-0.28, -0.36, z), black)


def stove():
    box((0.6, 0.62, 0.9), (0, 0, 0), metal, 0.01)
    box((0.48, 0.02, 0.4), (0, -0.31, 0.22), black)
    for x in (-0.15, 0.15):
        for y in (-0.14, 0.14):
            cylinder(0.09, 0.015, (x, y, 0.9), black)


def bed():
    box((1.5, 2.05, 0.28), (0, 0, 0.06), wood, 0.01)
    box((1.6, 0.08, 1.0), (0, 1.04, 0), wood, 0.01)
    box((1.42, 1.95, 0.2), (0, 0, 0.32), plaster, 0.05)
    box((1.5, 1.35, 0.09), (0, -0.33, 0.47), bed_cloth, 0.04)
    for x in (-0.36, 0.36):
        box((0.6, 0.38, 0.14), (x, 0.7, 0.5), plaster, 0.06)


def wardrobe():
    box((1.3, 0.58, 2.05), (0, 0, 0), wood)
    for x in (-0.32, 0.32):
        box((0.6, 0.02, 1.9), (x, -0.3, 0.08), floor_wood, 0.005)
        box((0.02, 0.03, 0.2), (x * 0.16, -0.32, 0.95), metal)


def nightstand():
    box((0.45, 0.4, 0.5), (0, 0, 0), wood, 0.01)
    box((0.38, 0.02, 0.18), (0, -0.205, 0.28), floor_wood)
    cylinder(0.07, 0.03, (0, 0, 0.5), metal)
    cylinder(0.015, 0.2, (0, 0, 0.53), metal, sides=6)
    cylinder(0.14, 0.18, (0, 0, 0.7), shade, top=0.09)


def stool():
    cylinder(0.18, 0.05, (0, 0, 0.6), wood)
    for i in range(4):
        a = math.pi / 4 + i * math.pi / 2
        box((0.04, 0.04, 0.6), (0.12 * math.cos(a), 0.12 * math.sin(a), 0), metal)


def frond(around, lean, mat, size=(0.22, 0.66), rings=6):
    """A palm leaf on a strip of cut-out squares, growing out of the pot and
    bending over outwards, its sides a little higher than its middle. Made
    twice, facing up and down: the engine doesn't draw the back of a face."""
    out = (math.cos(around), math.sin(around))
    along, up = 0.03, 0.26
    vertices, faces, places = [], [], []
    for ring in range(rings + 1):
        t = ring / rings
        for side in (-1, 0, 1):
            across = side * size[0] / 2
            vertices.append((out[0] * along - out[1] * across, out[1] * along + out[0] * across, up + abs(side) * 0.03 * t))
            places.append((0.5 + side / 2, t))
        bend = lean + (1.6 - lean) * t * t  # from straight up, in radians
        along += math.sin(bend) * size[1] / rings
        up += math.cos(bend) * size[1] / rings
    for ring in range(rings):
        for left in (0, 1):
            a = ring * 3 + left
            faces += [(a, a + 1, a + 4), (a, a + 4, a + 3)]
    under = len(vertices)
    faces += [tuple(under + i for i in reversed(face)) for face in faces]
    vertices, places = vertices * 2, places * 2
    mesh = bpy.data.meshes.new("Frond")
    mesh.from_pydata(vertices, [], faces)
    uv = mesh.uv_layers.new(name="UVMap").data
    for face in mesh.polygons:
        face.use_smooth = True
        for i in face.loop_indices:
            uv[i].uv = places[mesh.loops[i].vertex_index]
    mesh.materials.append(mat)
    obj = bpy.data.objects.new("Frond", mesh)
    bpy.context.collection.objects.link(obj)
    bpy.context.view_layer.objects.active = obj


def plant():
    """A potted palm: its leaves are cut-outs, and so are their shadows."""
    cylinder(0.13, 0.28, (0, 0, 0), concrete, top=0.18)
    for i in range(10):
        frond(i * 2.4, 0.06 + 0.11 * (i % 4), leaves)


def tube(a, b, mat, radius=0.014):
    """A straight neon tube between two (x, z) points on the wall."""
    length = math.dist(a, b)
    bpy.ops.mesh.primitive_cylinder_add(vertices=6, radius=radius, depth=length)
    obj = bpy.context.object
    angle = math.atan2(b[0] - a[0], b[1] - a[1])
    for v in obj.data.vertices:
        x, y, z = v.co
        v.co = (
            x * math.cos(angle) + z * math.sin(angle) + (a[0] + b[0]) / 2,
            y - 0.05,
            z * math.cos(angle) - x * math.sin(angle) + (a[1] + b[1]) / 2,
        )
    finish(obj, mat, 0.0)


def neon_vhs():
    """A neon sign: emission in Blender glows in the engine."""
    pink = material("Neon pink", glow=(1.0, 0.12, 0.42))
    cyan = material("Neon cyan", glow=(0.1, 0.85, 1.0))
    box((1.5, 0.03, 0.75), (0, -0.015, -0.375), black)
    letters = [
        [(-0.6, 0.24), (-0.42, -0.16), (-0.24, 0.24)],
        [(-0.14, 0.24), (-0.14, -0.16)],
        [(-0.14, 0.04), (0.14, 0.04)],
        [(0.14, 0.24), (0.14, -0.16)],
        [(0.6, 0.24), (0.27, 0.24), (0.27, 0.04), (0.6, 0.04), (0.6, -0.16), (0.27, -0.16)],
    ]
    for line in letters:
        for a, b in zip(line, line[1:]):
            tube(a, b, pink)
    tube((-0.62, -0.27), (0.62, -0.27), cyan)


def vhs_tape():
    """A cassette. Front and sides have their own place in the texture, see
    `vhs_tape` in make_texture_test.py."""
    size = (0.188, 0.025, 0.103)
    bpy.ops.mesh.primitive_cube_add(size=1)
    obj = bpy.context.object
    mesh = obj.data
    for v in mesh.vertices:
        v.co = (v.co[0] * size[0], v.co[1] * size[1], (v.co[2] + 0.5) * size[2])
    uv = mesh.uv_layers.active.data
    for face in mesh.polygons:
        for i in face.loop_indices:
            x, y, z = mesh.vertices[mesh.loops[i].vertex_index].co
            if face.normal[1] < -0.5:
                uv[i].uv = (x / size[0] + 0.5, (0.025 + z) / 0.128)
            else:
                uv[i].uv = (x / size[0] + 0.5, 0.2 * (0.1 + 0.8 * (y / size[1] + 0.5)))
    mesh.materials.append(material("Tape", "vhs_tape"))


for piece in (sofa, coffee_table, tv_stand, counter, cabinets, fridge, stove, bed, wardrobe, nightstand, stool, plant, neon_vhs, vhs_tape):
    if ONLY is None or piece.__name__ in ONLY:
        export(piece.__name__, piece)
