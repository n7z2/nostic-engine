"""Draws the Apartment's icon: a flat's door left ajar at night, warm light through
the gap and the peephole, drawn as 32 by 32 pixels and made 256 by 256 with each
pixel a sharp block (the largest Windows shows). Made for this project (rule 7: no
one else's work in it).

    python3 test_level/tools/make_icon.py      (needs Pillow)

Project Settings > Description > Icon chooses it (`project.ron`'s
`description: (icon: "icon.png")`).
"""
from PIL import Image

from assets import asset

SIZE = 32
SCALE = 8

NIGHT = (18, 20, 28, 255)
WALL = (46, 44, 52, 255)
FRAME = (92, 74, 58, 255)
FRAME_DARK = (60, 48, 40, 255)
DOOR = (112, 46, 38, 255)
DOOR_DARK = (78, 32, 28, 255)
PLATE = (186, 160, 96, 255)
LIGHT = (255, 196, 92, 255)
GLOW = (170, 118, 54, 255)
CLEAR = (0, 0, 0, 0)


def draw():
    picture = Image.new("RGBA", (SIZE, SIZE), CLEAR)
    put = picture.putpixel

    def box(x0, y0, x1, y1, colour):
        for y in range(y0, y1 + 1):
            for x in range(x0, x1 + 1):
                put((x, y), colour)

    # A rounded square of night, the hall's wall on it.
    box(1, 0, 30, 31, NIGHT)
    box(0, 1, 31, 30, NIGHT)
    box(3, 2, 28, 29, WALL)
    # The frame, then the door, ajar: a lit gap down its right edge.
    box(8, 3, 23, 29, FRAME)
    box(9, 4, 22, 29, FRAME_DARK)
    box(10, 5, 19, 29, DOOR)
    box(10, 5, 10, 29, DOOR_DARK)
    for y in range(7, 28, 7):
        box(12, y, 17, y, DOOR_DARK)
    box(20, 5, 21, 29, LIGHT)
    box(22, 5, 22, 29, GLOW)
    # Its light on the floor, the number plate, the peephole and the handle.
    box(18, 30, 26, 30, GLOW)
    box(13, 9, 16, 10, PLATE)
    put((15, 13), LIGHT)
    put((14, 13), GLOW)
    box(18, 17, 18, 18, PLATE)
    return picture.resize((SIZE * SCALE, SIZE * SCALE), Image.NEAREST)


if __name__ == "__main__":
    out = asset("icon.png")
    draw().save(out)
    print(out)
