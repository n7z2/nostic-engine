"""Builds the Apartment's Stalker: a thin, long-armed figure with a skeleton and
three clips, Idle, Walk and Run, exported as `assets/Characters/stalker.glb`.
Also an example of exporting an animated character from Blender for the engine.

    blender --background --python test_level/tools/make_stalker.py

Made with Blender 5.3. 1 unit is 1 metre; its origin is between its feet; it faces
+Y in Blender, which is -Z in the engine, the way characters walk. Each clip goes
round once, its last frame the same as its first, at 30 frames a second, and walks
in place (the engine moves the character): Walk is one stride of each foot at about
1.4 m/s, Run at about 3.5 m/s, as its Animation States (`Stalker.states.ron`) blend
them by speed. Every part is a few sides round, lit per vertex, no edge much longer
than 0.2 m; each is moved by one bone, and its first ring half by the bone before,
so the joints bend instead of opening.
"""
import math
import pathlib
import sys

import bmesh
import bpy
from mathutils import Quaternion, Vector

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from assets import asset  # noqa: E402

RATE = 30
MAX_EDGE = 0.2

bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene
scene.render.fps = RATE


def material(name, colour, glow=None):
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    # Its insides are never seen: one-sided (glTF's doubleSided off).
    mat.use_backface_culling = True
    shader = mat.node_tree.nodes["Principled BSDF"]
    shader.inputs["Base Color"].default_value = (*colour, 1)
    shader.inputs["Roughness"].default_value = 0.8
    if glow:
        shader.inputs["Emission Color"].default_value = (*glow, 1)
        shader.inputs["Emission Strength"].default_value = 1
    return mat


SKIN = material("Stalker skin", (0.50, 0.49, 0.45))
CLOTH = material("Stalker cloth", (0.09, 0.085, 0.08))
EYES = material("Stalker eyes", (0.9, 0.85, 0.7), glow=(0.9, 0.85, 0.7))
MATERIALS = [SKIN, CLOTH, EYES]

# --- The skeleton ------------------------------------------------------------
# Name: (head, tail, parent). Left is +X.
BONES = {
    "Hips": ((0, 0, 0.98), (0, 0, 1.12), None),
    "Spine": ((0, 0, 1.12), (0, 0, 1.46), "Hips"),
    "Neck": ((0, 0.01, 1.46), (0, 0.03, 1.60), "Spine"),
    "Head": ((0, 0.03, 1.60), (0, 0.03, 1.88), "Neck"),
}
for side, x in (("L", 1), ("R", -1)):
    BONES |= {
        f"UpperArm.{side}": ((0.20 * x, 0, 1.44), (0.22 * x, 0, 1.13), "Spine"),
        f"LowerArm.{side}": ((0.22 * x, 0, 1.13), (0.23 * x, 0.01, 0.82), f"UpperArm.{side}"),
        f"Hand.{side}": ((0.23 * x, 0.01, 0.82), (0.235 * x, 0.02, 0.62), f"LowerArm.{side}"),
        f"UpperLeg.{side}": ((0.10 * x, 0, 0.98), (0.10 * x, 0, 0.52), "Hips"),
        f"LowerLeg.{side}": ((0.10 * x, 0, 0.52), (0.10 * x, 0, 0.08), f"UpperLeg.{side}"),
        f"Foot.{side}": ((0.10 * x, 0, 0.08), (0.10 * x, 0.17, 0.02), f"LowerLeg.{side}"),
    }

armature_data = bpy.data.armatures.new("Stalker Skeleton")
armature = bpy.data.objects.new("Stalker Skeleton", armature_data)
scene.collection.objects.link(armature)
bpy.context.view_layer.objects.active = armature
bpy.ops.object.mode_set(mode="EDIT")
for name, (head, tail, parent) in BONES.items():
    bone = armature_data.edit_bones.new(name)
    bone.head, bone.tail = head, tail
    if parent:
        bone.parent = armature_data.edit_bones[parent]
        bone.use_connect = False
bpy.ops.object.mode_set(mode="OBJECT")

# --- The body ----------------------------------------------------------------
bm = bmesh.new()
groups = []  # each vertex's [(bone, weight)], in the order they're made
uv_layer = bm.loops.layers.uv.new("UVMap")


def add_face(verts, mat):
    face = bm.faces.new(verts)
    face.material_index = MATERIALS.index(mat)
    face.smooth = True
    return face


def tube(a, b, radius_a, radius_b, bone, mat, parent=None, sides=6, flat=1.0, caps=True):
    """Rings from `a` to `b`, no further apart than MAX_EDGE, `flat` times as deep
    (front to back) as wide; moved by `bone`, the first ring half by `parent`."""
    a, b = Vector(a), Vector(b)
    along = b - a
    rings = max(1, math.ceil(along.length / MAX_EDGE))
    axis = along.normalized()
    side = Vector((1, 0, 0)) if abs(axis.x) < 0.9 else Vector((0, 1, 0))
    u = (side - axis * side.dot(axis)).normalized()
    v = axis.cross(u)
    made = []
    for r in range(rings + 1):
        t = r / rings
        middle = a + along * t
        radius = radius_a + (radius_b - radius_a) * t
        ring = []
        for s in range(sides):
            angle = 2 * math.pi * (s + 0.5) / sides
            offset = u * math.cos(angle) * radius + v * math.sin(angle) * radius * flat
            ring.append(bm.verts.new(middle + offset))
            groups.append([(bone, 0.5), (parent, 0.5)] if parent and r == 0 else [(bone, 1.0)])
        made.append(ring)
    for r in range(rings):
        for s in range(sides):
            n = (s + 1) % sides
            add_face([made[r][s], made[r][n], made[r + 1][n], made[r + 1][s]], mat)
    if caps:
        add_face(list(reversed(made[0])), mat)
        add_face(made[-1], mat)


def ball(middle, radii, bone, mat, segments=8, rings=6):
    """An egg round `middle`, moved by `bone`."""
    mx, my, mz = middle
    top = bm.verts.new((mx, my, mz + radii[2]))
    groups.append([(bone, 1.0)])
    bands = []
    for r in range(1, rings):
        polar = math.pi * r / rings
        band = []
        for s in range(segments):
            angle = 2 * math.pi * s / segments
            at = (
                mx + radii[0] * math.sin(polar) * math.cos(angle),
                my + radii[1] * math.sin(polar) * math.sin(angle),
                mz + radii[2] * math.cos(polar),
            )
            band.append(bm.verts.new(at))
            groups.append([(bone, 1.0)])
        bands.append(band)
    bottom = bm.verts.new((mx, my, mz - radii[2]))
    groups.append([(bone, 1.0)])
    for s in range(segments):
        n = (s + 1) % segments
        add_face([top, bands[0][s], bands[0][n]], mat)
        for r in range(len(bands) - 1):
            add_face([bands[r][s], bands[r + 1][s], bands[r + 1][n], bands[r][n]], mat)
        add_face([bottom, bands[-1][n], bands[-1][s]], mat)


def box(low, high, bone, mat):
    """A box from corner `low` to `high`, moved by `bone`."""
    (x0, y0, z0), (x1, y1, z1) = low, high
    corners = [bm.verts.new(c) for c in [
        (x0, y0, z0), (x1, y0, z0), (x1, y1, z0), (x0, y1, z0),
        (x0, y0, z1), (x1, y0, z1), (x1, y1, z1), (x0, y1, z1),
    ]]
    groups.extend([[(bone, 1.0)]] * 8)
    for face in [(0, 3, 2, 1), (4, 5, 6, 7), (0, 1, 5, 4), (1, 2, 6, 5), (2, 3, 7, 6), (3, 0, 4, 7)]:
        add_face([corners[i] for i in face], mat)


# The trunk: wider at the chest, flat front to back; its cloth below the waist.
tube((0, 0, 0.90), (0, 0, 1.12), 0.15, 0.14, "Hips", CLOTH, sides=8, flat=0.62)
tube((0, 0, 1.12), (0, 0.01, 1.50), 0.14, 0.18, "Spine", SKIN, parent="Hips", sides=8, flat=0.55)
tube((0, 0.01, 1.46), (0, 0.03, 1.64), 0.045, 0.04, "Neck", SKIN, parent="Spine")
# A long head hung forward, with two small pale eyes.
ball((0, 0.04, 1.74), (0.095, 0.11, 0.14), "Head", SKIN)
for x in (0.035, -0.035):
    box((x - 0.014, 0.135, 1.755), (x + 0.014, 0.15, 1.77), "Head", EYES)
for side, x in (("L", 1), ("R", -1)):
    shoulder, elbow, wrist = (Vector(BONES[f"{b}.{side}"][0]) for b in ("UpperArm", "LowerArm", "Hand"))
    tip = Vector(BONES[f"Hand.{side}"][1])
    tube(shoulder, elbow, 0.05, 0.04, f"UpperArm.{side}", SKIN, parent="Spine")
    tube(elbow, wrist, 0.04, 0.03, f"LowerArm.{side}", SKIN, parent=f"UpperArm.{side}")
    tube(wrist, tip, 0.032, 0.014, f"Hand.{side}", SKIN, parent=f"LowerArm.{side}", sides=5, flat=0.5)
    hip, knee, ankle = (Vector(BONES[f"{b}.{side}"][0]) for b in ("UpperLeg", "LowerLeg", "Foot"))
    tube(hip + Vector((0, 0, 0.02)), knee, 0.075, 0.05, f"UpperLeg.{side}", CLOTH, parent="Hips")
    tube(knee, ankle, 0.05, 0.035, f"LowerLeg.{side}", CLOTH, parent=f"UpperLeg.{side}")
    box((0.10 * x - 0.04, -0.05, 0.0), (0.10 * x + 0.04, 0.19, 0.08), f"Foot.{side}", SKIN)

# Textures aren't used, but a map keeps the exporter's output the same as others'.
bm.verts.index_update()
for face in bm.faces:
    for loop in face.loops:
        loop[uv_layer].uv = (loop.vert.co.x + 0.5, loop.vert.co.z / 2)
bmesh.ops.triangulate(bm, faces=bm.faces)
mesh = bpy.data.meshes.new("Stalker")
bm.to_mesh(mesh)
bm.free()
for mat in MATERIALS:
    mesh.materials.append(mat)
body = bpy.data.objects.new("Stalker", mesh)
scene.collection.objects.link(body)
for name in BONES:
    body.vertex_groups.new(name=name)
for index, weights in enumerate(groups):
    for bone, weight in weights:
        body.vertex_groups[bone].add([index], weight, "ADD")
body.parent = armature
body.modifiers.new("Skeleton", "ARMATURE").object = armature

# --- The clips -----------------------------------------------------------------
LEG_UPPER = (Vector(BONES["UpperLeg.L"][0]) - Vector(BONES["UpperLeg.L"][1])).length
LEG_LOWER = (Vector(BONES["LowerLeg.L"][0]) - Vector(BONES["LowerLeg.L"][1])).length
ANKLE = BONES["Foot.L"][0][2]


def leg_length(thigh, knee):
    """How far down the ankle is from the hip, with the thigh `thigh` degrees
    forward of straight down and the knee bent `knee` (below 0 is back)."""
    t, k = math.radians(thigh), math.radians(knee)
    return LEG_UPPER * math.cos(t) + LEG_LOWER * math.cos(t + k)


def turn(about, degrees):
    return Quaternion(Vector(about), math.radians(degrees))


X, Y, Z = (1, 0, 0), (0, 1, 0), (0, 0, 1)


def pose(frame, turns, hips_up=0.0):
    """Keys each bone at `frame`: `turns` gives each its turns about Blender's own
    axes (X: forward for what hangs down, back for what stands up; Y: to the side;
    Z: round), done as the bone's rest is; the hips raised `hips_up`."""
    for name in BONES:
        bone = armature.pose.bones[name]
        rest = armature_data.bones[name].matrix_local.to_quaternion()
        world = Quaternion()
        for about, degrees in turns.get(name, []):
            world = turn(about, degrees) @ world
        bone.rotation_quaternion = rest.inverted() @ world @ rest
        bone.keyframe_insert("rotation_quaternion", frame=frame, group=name)
    hips = armature.pose.bones["Hips"]
    rest = armature_data.bones["Hips"].matrix_local.to_quaternion()
    hips.location = rest.inverted() @ Vector((0, 0, hips_up))
    hips.keyframe_insert("location", frame=frame, group="Hips")


def legs(turns, phase, thigh, knee, foot):
    """Both legs, the right half a cycle after the left; `thigh`, `knee` and `foot`
    give each one's angles at its phase (0 to 1, its heel down at 0). Gives how far
    the hips must come down for the lower foot to stand on the floor."""
    reach = 0.0
    for side, offset in (("L", 0.0), ("R", 0.5)):
        p = (phase + offset) % 1.0
        t, k = thigh(p), knee(p)
        turns[f"UpperLeg.{side}"] = [(X, t)]
        turns[f"LowerLeg.{side}"] = [(X, k)]
        # The foot's own turn on top of the leg's, so it's `foot` from flat.
        turns[f"Foot.{side}"] = [(X, foot(p) - t - k)]
        reach = max(reach, leg_length(t, k))
    return reach - leg_length(0, 0)


def clip(name, frames, at):
    """An action of `frames` frames, `at(phase)` giving the turns and the hips'
    height at each, round once (its last frame its first again)."""
    action = bpy.data.actions.new(name)
    action.use_fake_user = True
    armature.animation_data_create()
    armature.animation_data.action = action
    for frame in range(frames + 1):
        turns, up = at((frame % frames) / frames)
        pose(frame, turns, up)
    armature.animation_data.action = None
    track = armature.animation_data.nla_tracks.new()
    track.name = name
    track.strips.new(name, 0, action)


def wave(p, shift=0.0):
    return math.cos(2 * math.pi * (p + shift))


def idle(p):
    """Two seconds: stooped, breathing, its head tilted and slowly rolling."""
    turns = {
        "Spine": [(X, -14 + 2 * math.sin(2 * math.pi * p))],
        "Neck": [(X, -8)],
        "Head": [(Y, 16 + 6 * math.sin(2 * math.pi * p)), (Z, 8 * math.sin(2 * math.pi * p + 1))],
        "UpperArm.L": [(X, 4 + 3 * math.sin(2 * math.pi * p)), (Y, -5)],
        "UpperArm.R": [(X, 4 + 3 * math.sin(2 * math.pi * p + 1.5)), (Y, 5)],
        "LowerArm.L": [(X, 8)],
        "LowerArm.R": [(X, 10)],
    }
    down = legs(turns, 0.0, lambda p: 6, lambda p: -12, lambda p: 0)
    return turns, down + 0.008 * math.sin(4 * math.pi * p)


def walk(p):
    """1.1 seconds, a stride of each foot: about 1.4 m/s."""
    turns = {
        "Hips": [(Z, 5 * wave(p))],
        "Spine": [(X, -10), (Z, -7 * wave(p))],
        "Neck": [(X, -6)],
        "Head": [(Y, 14 + 3 * wave(p, 0.25))],
        "UpperArm.L": [(X, -18 * wave(p)), (Y, -6)],
        "UpperArm.R": [(X, 18 * wave(p)), (Y, 6)],
        "LowerArm.L": [(X, 16 + 6 * wave(p, 0.1))],
        "LowerArm.R": [(X, 16 - 6 * wave(p, 0.1))],
    }
    down = legs(
        turns,
        p,
        thigh=lambda p: 24 * wave(p),
        knee=lambda p: -(5 + 10 * max(0, math.sin(2 * math.pi * p)) + 45 * max(0, -math.sin(2 * math.pi * p))),
        foot=lambda p: 12 * wave(p) - 10 * max(0, -math.sin(2 * math.pi * p)),
    )
    return turns, down


def run(p):
    """0.7 seconds, a stride of each foot: about 3.5 m/s; leaning in, off the ground
    between steps."""
    turns = {
        "Hips": [(Z, 8 * wave(p))],
        "Spine": [(X, -24), (Z, -10 * wave(p))],
        "Neck": [(X, 8)],
        "Head": [(Y, 9)],
        "UpperArm.L": [(X, -42 * wave(p)), (Y, -8)],
        "UpperArm.R": [(X, 42 * wave(p)), (Y, 8)],
        "LowerArm.L": [(X, 70)],
        "LowerArm.R": [(X, 70)],
    }
    down = legs(
        turns,
        p,
        thigh=lambda p: 10 + 38 * wave(p),
        knee=lambda p: -(18 + 20 * max(0, math.sin(2 * math.pi * p)) + 80 * max(0, -math.sin(2 * math.pi * p))),
        foot=lambda p: 14 * wave(p) - 20 * max(0, -math.sin(2 * math.pi * p)),
    )
    flight = 0.05 * max(0.0, math.sin(4 * math.pi * p))
    return turns, down + flight


for bone in armature.pose.bones:
    bone.rotation_mode = "QUATERNION"
clip("Idle", 2 * RATE, idle)
clip("Walk", 33, walk)
clip("Run", 21, run)
scene.frame_start, scene.frame_end = 0, 2 * RATE

# --- Export ----------------------------------------------------------------------
bpy.ops.object.select_all(action="DESELECT")
armature.select_set(True)
body.select_set(True)
bpy.context.view_layer.objects.active = armature
bpy.ops.export_scene.gltf(
    filepath=str(asset("Characters") / "stalker.glb"),
    export_format="GLB",
    use_selection=True,
    export_yup=True,
    export_apply=True,
    export_animations=True,
    export_animation_mode="ACTIONS",
    export_force_sampling=True,
    export_skins=True,
    export_morph=False,
)
