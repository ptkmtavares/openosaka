"""Builds the mannequin on the skeleton of your imported game.

Run: python3 fit.py CONTENT/base/models/OSAKA.glb
Writes mod/models/OSAKA.meshes.glb and mod/textures. Needs Python 3.11 and nothing else.

Every part is placed by the joints it belongs to, so the doll fits whatever the skeleton measures. The script reads joints
from the game's model and copies nothing else.
"""

import json
import math
import struct
import sys
import tomllib
import zlib
from pathlib import Path

MOD = Path(__file__).parent / "mod"
SIDES = 10  # around a part
RINGS = 6  # along a part

# --- The skeleton -----------------------------------------------------------------------------------------------------


def multiply(a, b):
    return [[sum(a[i][k] * b[k][j] for k in range(4)) for j in range(4)] for i in range(4)]


def local(translation, rotation=(0, 0, 0, 1), scale=(1, 1, 1)):
    x, y, z, w = rotation
    turn = [
        [1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
        [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
        [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)],
    ]
    return [[turn[i][j] * scale[j] for j in range(3)] + [translation[i]] for i in range(3)] + [[0, 0, 0, 1]]


def read_skeleton(model, rig):
    """Where every joint rests in the model's space, with the positions and the new joints of the rig patch. A `rotation` or
    a `scale` in the patch is not followed: the doll uses none."""
    data = Path(model).read_bytes()
    size = struct.unpack("<I", data[12:16])[0]
    nodes = json.loads(data[20 : 20 + size])["nodes"]
    parent = {child: at for at, node in enumerate(nodes) for child in node.get("children", [])}
    moved = {node["name"]: node["position"] for node in rig.get("node", []) if "position" in node}
    world = {}

    def place(at):
        node = nodes[at]
        translation = moved.get(node.get("name"), node.get("translation", (0, 0, 0)))
        own = local(translation, node.get("rotation", (0, 0, 0, 1)), node.get("scale", (1, 1, 1)))
        return multiply(place(parent[at]), own) if at in parent else own

    for at, node in enumerate(nodes):
        world.setdefault(node.get("name"), place(at))
    for joint in rig.get("joint", []):
        world[joint["name"]] = multiply(world[joint["parent"]], local(joint["position"]))
    return {name: [matrix[i][3] for i in range(3)] for name, matrix in world.items()}


# --- Shapes -----------------------------------------------------------------------------------------------------------


def add(a, b, share=1.0):
    return [x + y * share for x, y in zip(a, b)]


def between(a, b, share):
    return [x + (y - x) * share for x, y in zip(a, b)]


def unit(v):
    size = math.sqrt(sum(x * x for x in v))
    return [x / size for x in v]


def cross(a, b):
    return [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]


class Mesh:
    """The triangles of one material. Each part is carried by one joint: a doll has no skin to stretch."""

    def __init__(self):
        self.points, self.normals, self.uvs, self.joints, self.indices = [], [], [], [], []

    def turned(self, joint, start, end, radius):
        """A part turned on a lathe from `start` to `end`: `radius(t)` is its half width and depth at the share `t`."""
        axis = unit(add(end, start, -1))
        side = unit(cross([0, 0, 1] if abs(axis[2]) < 0.9 else [0, 1, 0], axis))
        front = cross(axis, side)
        first = len(self.points)
        rows, closed = [], []
        for ring in range(RINGS + 1):
            along = 0.5 - 0.5 * math.cos(math.pi * ring / RINGS)
            wide, deep = radius(along)
            closed.append(max(wide, deep) < 1e-6)
            middle = between(start, end, along)
            for step in range(SIDES + 1):
                turn = 2 * math.pi * step / SIDES
                rows.append(add(add(middle, side, wide * math.cos(turn)), front, deep * math.sin(turn)))
        normals = [[0.0, 0.0, 0.0] for _ in rows]
        width = SIDES + 1
        for ring in range(RINGS):
            for step in range(SIDES):
                a = ring * width + step
                for corners in ((a, a + 1, a + width + 1), (a, a + width + 1, a + width)):
                    p, q, r = (rows[c] for c in corners)
                    normal = cross(add(q, p, -1), add(r, p, -1))
                    if any(abs(x) > 1e-9 for x in normal):
                        self.indices += [first + c for c in corners]
                        for c in corners:
                            normals[c] = add(normals[c], normal)
        for ring in range(RINGS + 1):
            # The first and the last point of a ring are one place; so are all the points of a closed end.
            row = [ring * width + step for step in range(width)]
            shared = [row] if closed[ring] else [[row[0], row[-1]]]
            for same in shared:
                total = [sum(normals[at][axis] for at in same) for axis in range(3)]
                for at in same:
                    normals[at] = total
        for ring in range(RINGS + 1):
            along = 0.5 - 0.5 * math.cos(math.pi * ring / RINGS)
            for step in range(width):
                at = ring * width + step
                self.points.append(rows[at])
                self.normals.append(unit(normals[at]))
                self.uvs.append((0.5, along))
                self.joints.append(joint)

    def ball(self, joint, centre, radius):
        def width(along):
            across = radius * math.sqrt(max(0.0, 1 - (2 * along - 1) ** 2))
            return across, across

        self.turned(joint, add(centre, [0, -radius, 0]), add(centre, [0, radius, 0]), width)

    def project(self, centre, size):
        """Lays an image flat on the front. A triangle takes it whole or reads the corner of the image: one with vertices in
        both would sweep over the eyes and the mouth between them."""
        seen, source, uvs, indices = {}, [], [], []
        for start in range(0, len(self.indices), 3):
            corners = self.indices[start : start + 3]
            front = all(self.points[at][2] > centre[2] for at in corners)
            for at in corners:
                if (at, front) not in seen:
                    seen[at, front] = len(source)
                    source.append(at)
                    x, y = (self.points[at][i] - centre[i] for i in range(2))
                    uvs.append((0.5 + x / size, 0.5 - y / size) if front else (0.02, 0.98))
                indices.append(seen[at, front])
        self.points, self.normals, self.joints = ([of[at] for at in source] for of in (self.points, self.normals, self.joints))
        self.uvs, self.indices = uvs, indices


def bulge(low, high, depth=1.0):
    """The radius of a limb: `low` at its start, `high` at its end, rounded off at both."""

    def radius(along):
        edge = math.sqrt(max(0.0, 1 - (2 * along - 1) ** 6))
        wide = (low + (high - low) * along) * edge
        return wide, wide * depth

    return radius


# --- The doll ---------------------------------------------------------------------------------------------------------


def build(at):
    """The meshes of the doll by material: wood, the balls of its joints, its head, and the yarn of its ponytail."""
    wood, balls, face, yarn = Mesh(), Mesh(), Mesh(), Mesh()

    # The trunk: hips, waist and chest, wide and not deep.
    hips, waist, chest, neck, head = (at[name] for name in ("koshi", "spine1", "spine2", "neck", "head"))
    wood.turned("koshi", add(hips, [0, -0.62, 0]), add(waist, [0, -0.12, 0]), bulge(0.72, 0.62, 0.72))
    balls.ball("spine1", add(waist, [0, 0.05, 0]), 0.5)
    top = [0, neck[1] - 0.12, (chest[2] + neck[2]) / 2]
    wood.turned("spine2", add(chest, [0, -0.32, 0]), top, bulge(0.56, 0.72, 0.68))
    balls.turned("neck", add(neck, [0, -0.25, 0]), add(head, [0, 0.12, 0]), lambda along: (0.22, 0.22))

    # The head stands on its joint, a little in front of it. Its front carries the face image.
    chin, crown = add(head, [0, -0.1, 0.30]), add(head, [0, 2.22, 0.16])

    def egg(along):
        across = math.sqrt(max(0.0, 1 - (2 * along - 1) ** 2))
        return (0.92 + 0.26 * along) * across, (0.92 + 0.20 * along) * across

    face.turned("head", chin, crown, egg)
    face.project(between(chin, crown, 0.5), 2.5)

    for side in "LR":
        shoulder, elbow, wrist = at[f"ude{side}1"], at[f"ude{side}2"], at[f"te{side}"]
        balls.turned(f"sholder{side}1", at[f"sholder{side}1"], shoulder, bulge(0.24, 0.24))
        balls.ball(f"ude{side}1", shoulder, 0.27)
        wood.turned(f"ude{side}1", between(shoulder, elbow, 0.14), between(shoulder, elbow, 0.92), bulge(0.24, 0.19))
        balls.ball(f"ude{side}2", elbow, 0.19)
        wood.turned(f"ude{side}2", between(elbow, wrist, 0.10), between(elbow, wrist, 0.93), bulge(0.21, 0.15))
        balls.ball(f"te{side}", wrist, 0.14)
        # A mitten: the palm, the fingers in one piece and the thumb.
        knuckles, bend, tip = at[f"yubi{side}1"], at[f"yubi{side}2"], at[f"te{side}_e"]
        wood.turned(f"te{side}", wrist, add(knuckles, add(knuckles, wrist, -1), 0.1), bulge(0.17, 0.24, 0.6))
        wood.turned(f"yubi{side}1", between(knuckles, bend, -0.2), between(knuckles, bend, 1.15), bulge(0.22, 0.20, 0.55))
        wood.turned(f"yubi{side}2", between(bend, tip, -0.2), between(bend, tip, 1.2), bulge(0.19, 0.13, 0.6))
        thumb, thumb_tip = at[f"oya{side}"], at[f"oya{side}_e"]
        wood.turned(f"oya{side}", between(thumb, thumb_tip, -0.8), between(thumb, thumb_tip, 1.2), bulge(0.12, 0.10))

        hip, knee, ankle = at[f"leg{side}1"], at[f"Leg{side}2"], at[f"ashi{side}1"]
        balls.ball(f"leg{side}1", hip, 0.38)
        wood.turned(f"leg{side}1", between(hip, knee, 0.08), between(hip, knee, 0.92), bulge(0.40, 0.29))
        balls.ball(f"Leg{side}2", knee, 0.27)
        wood.turned(f"Leg{side}2", between(knee, ankle, 0.08), between(knee, ankle, 0.93), bulge(0.31, 0.20))
        balls.ball(f"ashi{side}1", ankle, 0.19)
        # The toe joint rests on the floor, so the foot is a sole that ends in it, never below y = 0.
        toe, toe_tip = at[f"ashi{side}2"], at[f"ashi{side}_e"]
        half = 0.17
        heel = [ankle[0] - (toe[0] - ankle[0]) * 0.45, half, ankle[2] - (toe[2] - ankle[2]) * 0.45]
        ball_of_foot = [toe[0], half, toe[2]]
        flat = lambda along: (bulge(0.24, 0.30)(along)[0], min(half, bulge(0.24, 0.30)(along)[1]))
        wood.turned(f"ashi{side}1", heel, ball_of_foot, flat)
        front = [toe_tip[0], half, toe_tip[2]]
        wood.turned(f"ashi{side}2", between(ball_of_foot, front, -0.3), front, flat)

    # The ponytail: a ball of yarn on each joint of the strand but the last, which only marks the tip.
    tail = [at[f"ponytail{joint}"] for joint in range(1, 5)]
    for joint, (upper, lower) in enumerate(zip(tail, tail[1:]), 1):
        size = 0.42 - 0.05 * joint
        yarn.turned(f"ponytail{joint}", between(upper, lower, -0.12), between(upper, lower, 1.05), bulge(size, size - 0.05))
    return {"mannequin_wood": wood, "mannequin_joint": balls, "mannequin_face": face, "mannequin_yarn": yarn}


# --- The model file ---------------------------------------------------------------------------------------------------


def write_model(path, meshes):
    """One mesh, named like the body it replaces, with one primitive per material."""
    names = sorted({joint for mesh in meshes.values() for joint in mesh.joints})
    blob, views, accessors, primitives, materials = bytearray(), [], [], [], []

    def append(rows, code, component, shape, **bounds):
        blob.extend(b"\0" * (-len(blob) % 4))
        raw = b"".join(struct.pack(f"<{len(row)}{code}", *row) for row in rows)
        views.append({"buffer": 0, "byteOffset": len(blob), "byteLength": len(raw)})
        blob.extend(raw)
        accessors.append(
            {"bufferView": len(views) - 1, "componentType": component, "count": len(rows), "type": shape, **bounds}
        )
        return len(accessors) - 1

    for name, mesh in meshes.items():
        low = [struct.unpack("<f", struct.pack("<f", min(p[i] for p in mesh.points)))[0] for i in range(3)]
        high = [struct.unpack("<f", struct.pack("<f", max(p[i] for p in mesh.points)))[0] for i in range(3)]
        primitives.append(
            {
                "attributes": {
                    "POSITION": append(mesh.points, "f", 5126, "VEC3", min=low, max=high),
                    "NORMAL": append(mesh.normals, "f", 5126, "VEC3"),
                    "TEXCOORD_0": append(mesh.uvs, "f", 5126, "VEC2"),
                    "JOINTS_0": append([(names.index(joint), 0, 0, 0) for joint in mesh.joints], "B", 5121, "VEC4"),
                    "WEIGHTS_0": append([(255, 0, 0, 0)] * len(mesh.points), "B", 5121, "VEC4"),
                },
                "indices": append([(index,) for index in mesh.indices], "H", 5123, "SCALAR"),
                "material": len(materials),
                "extras": {"openosaka": {"influences": 4}},
            }
        )
        accessors[primitives[-1]["attributes"]["WEIGHTS_0"]]["normalized"] = True
        materials.append({"name": name})
    blob.extend(b"\0" * (-len(blob) % 4))
    document = {
        "asset": {"version": "2.0", "generator": "mannequin/fit.py"},
        "scene": 0,
        "scenes": [{"nodes": list(range(len(names) + 1))}],
        "nodes": [{"name": "mannequin", "mesh": 0, "skin": 0}] + [{"name": name} for name in names],
        "skins": [{"joints": list(range(1, len(names) + 1))}],
        "meshes": [{"name": "osaka2003EShape", "primitives": primitives}],
        "materials": materials,
        "accessors": accessors,
        "bufferViews": views,
        "buffers": [{"byteLength": len(blob)}],
    }
    text = json.dumps(document, separators=(",", ":")).encode()
    text += b" " * (-len(text) % 4)
    path.parent.mkdir(exist_ok=True)
    path.write_bytes(
        struct.pack("<4sII", b"glTF", 2, 28 + len(text) + len(blob))
        + struct.pack("<I4s", len(text), b"JSON")
        + text
        + struct.pack("<I4s", len(blob), b"BIN\0")
        + bytes(blob)
    )
    print(f"{path.name}: {sum(len(mesh.points) for mesh in meshes.values())} vertices, {len(names)} joints")


# --- The images -------------------------------------------------------------------------------------------------------

WOOD, INK, BLUSH, MOUTH, SHADE = (222, 184, 135), (62, 39, 28), (226, 132, 110), (150, 52, 46), (168, 132, 98)


def write_png(path, size, pixel):
    rows = b"".join(b"\0" + bytes(c for x in range(size) for c in pixel(x + 0.5, y + 0.5)) for y in range(size))

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    header = struct.pack(">IIBBBBB", size, size, 8, 2, 0, 0, 0)
    path.parent.mkdir(exist_ok=True)
    path.write_bytes(
        b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(rows, 9)) + chunk(b"IEND", b"")
    )


def oval(x, y, wide, high):
    """The signed distance to an ellipse, near enough for a soft edge."""
    return lambda px, py: (math.hypot((px - x) / wide, (py - y) / high) - 1) * min(wide, high)


def line(*points, thick=2.6):
    def distance(px, py):
        best = 1e9
        for (ax, ay), (bx, by) in zip(points, points[1:]):
            along = ((px - ax) * (bx - ax) + (py - ay) * (by - ay)) / ((bx - ax) ** 2 + (by - ay) ** 2)
            along = min(1.0, max(0.0, along))
            best = min(best, math.hypot(px - ax - (bx - ax) * along, py - ay - (by - ay) * along))
        return best - thick

    return distance


def arc(x, y, wide, high, thick=2.6):
    """A curve from side to side that sinks by `high` in the middle, or rises when it is negative."""
    steps = [i / 6 - 1 for i in range(13)]
    return line(*((x + wide * s, y + high * (1 - s * s)) for s in steps), thick=thick)


def eyes(shape):
    return [shape(38), shape(90)]


# Where the eyes and the mouth of the images stand.
EYE, LIP = 62, 96
OPEN = [(INK, d) for d in eyes(lambda x: oval(x, EYE, 7, 11))] + [
    ((255, 250, 240), d) for d in eyes(lambda x: oval(x + 2, EYE - 5, 2.4, 3))
]
CLOSED = [(INK, d) for d in eyes(lambda x: arc(x, EYE, 11, 5))]
SQUEEZED = [(INK, line((28, EYE - 8), (46, EYE), (28, EYE + 8))), (INK, line((100, EYE - 8), (82, EYE), (100, EYE + 8)))]
SMILE = [(MOUTH, oval(64, LIP, 11, 8)), (WOOD, oval(64, LIP - 9, 16, 9)), (INK, arc(64, LIP - 1, 13, 1, 1.6))]

# One list of shapes per face of the game, painted in order.
FACES = {
    1: OPEN + SMILE,
    2: CLOSED + [(INK, arc(64, LIP, 5, 2, 1.8))],
    3: SQUEEZED + [(MOUTH, oval(64, LIP, 9, 7))],
    4: [(INK, d) for d in eyes(lambda x: oval(x, EYE, 5, 5))] + [(MOUTH, oval(64, LIP, 5, 5))],
    5: OPEN + [(INK, line((54, LIP), (74, LIP), thick=1.8))],
    6: CLOSED + SMILE,
    7: OPEN
    + [(WOOD, d) for d in eyes(lambda x: oval(x, EYE - 9, 13, 10))]
    + [(INK, d) for d in eyes(lambda x: line((x - 11, EYE), (x + 11, EYE)))]
    + [(INK, oval(64, LIP, 15, 7)), ((250, 244, 230), oval(64, LIP, 12.5, 4.5))]
    + [(INK, line((64, LIP - 4), (64, LIP + 4), thick=0.8))],
    8: CLOSED + [(MOUTH, oval(64, LIP + 1, 13, 14))],
    9: OPEN + [(BLUSH, d) for d in eyes(lambda x: oval(x, EYE + 20, 11, 6))] + [(INK, arc(64, LIP, 6, 2, 1.8))],
    10: OPEN + [(INK, arc(57, LIP - 2, 7, 5, 1.8)), (INK, arc(71, LIP - 2, 7, 5, 1.8))],
    11: [(INK, d) for d in eyes(lambda x: line((x - 11, 58), (x + 9, 54), (x - 9, 64), (x + 11, 62), (x - 8, 71), thick=1.6))]
    + [(MOUTH, oval(64, LIP, 8, 6))],
    12: [(SHADE, oval(64, 28, 40, 14))] + SQUEEZED + [(INK, arc(64, LIP + 3, 8, -4, 1.8))],
}


def paint(shapes, ground=WOOD):
    def pixel(x, y):
        colour = ground
        for tint, distance in shapes:
            share = min(1.0, max(0.0, 0.5 - distance(x, y)))
            colour = tuple(round(a + (b - a) * share) for a, b in zip(colour, tint))
        return colour

    return pixel


def grain(dark, light):
    """Growth rings along a part."""
    return lambda x, y: tuple(
        round(a + (b - a) * (0.5 + 0.5 * math.sin(y * 0.8 + 1.5 * math.sin(y * 0.23)))) for a, b in zip(dark, light)
    )


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    rig = tomllib.loads((MOD / "models/OSAKA.rig.toml").read_text())
    write_model(MOD / "models/OSAKA.meshes.glb", build(read_skeleton(sys.argv[1], rig)))
    for number, shapes in FACES.items():
        write_png(MOD / f"textures/OSAKA_FACE_{number}.png", 128, paint(shapes))
    write_png(MOD / "textures/MANNEQUIN_WOOD.png", 64, grain((211, 171, 121), WOOD))
    write_png(MOD / "textures/MANNEQUIN_BLUE.png", 64, grain((78, 118, 168), (92, 136, 188)))
