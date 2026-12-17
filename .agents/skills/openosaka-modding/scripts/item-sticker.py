#!/usr/bin/env python3
"""Makes the menu sticker of an item from a picture of it: a die-cut look with a white edge, an ink rim and a soft shadow.

    python3 item-sticker.py ART.png ui/sticker_<item name>.png [--side 128]

ART.png is the item alone on a transparent background (a render or a drawing, any size). The script fits it to the
sticker box (no side beyond 106 units, an area of at most 94 by 94), adds the white die-cut edge, the ink rim and the
soft shadow, and writes a square PNG with alpha. Needs Pillow (`pip install pillow`).

The numbers are in units: the art lives in a 120 unit box and the finished sticker is 153 units wide.
"""

import argparse

from PIL import Image, ImageChops, ImageFilter

BOX = 120.0  # the art's box, in units
SIZE = 153.0  # the finished sticker, in units: the box and room for the edge, the rim and the shadow
FIT_MAX = 106.0  # longest side of the fitted art
FIT_AREA = 94.0 * 94.0  # the area an item is fitted to, so a slim item and a wide one weigh the same
EDGE_SIGMA = 4.57  # blur of the white edge (8 units wide)
RIM_SIGMA = 6.0  # blur of the ink rim (2.5 units beyond the edge)
SLOPE, INTERCEPT = 70.0, -2.3  # the alpha ramp that turns a blur into a hard outline: min(1, max(0, 70 a - 2.3))
INK = (0x21, 0x1C, 0x1A)
PAPER = (0xFF, 0xFD, 0xF7)
SHADOW = (3.0, 4.0, 0.2)  # offset x, offset y and opacity of the soft shadow
SUPERSAMPLE = 4  # pixels per unit while drawing; the result is scaled down to the asked size


def positive(text: str) -> int:
    value = int(text)
    if value < 1:
        raise argparse.ArgumentTypeError("must be at least 1")
    return value


def outline(alpha: Image.Image, sigma: float) -> Image.Image:
    """The alpha grown by blurring it and thresholding it, as an SVG `feGaussianBlur` followed by an `feComponentTransfer` does."""
    blurred = alpha.filter(ImageFilter.GaussianBlur(sigma * SUPERSAMPLE))
    return blurred.point(lambda a: int(max(0.0, min(1.0, SLOPE * (a / 255.0) + INTERCEPT)) * 255.0 + 0.5))


def sticker(art: Image.Image, side: int) -> Image.Image:
    art = art.convert("RGBA")
    if art.getchannel("A").getextrema()[0] == 255:
        raise SystemExit("the picture has no transparent pixel: give the item alone on a transparent background")
    box = art.getbbox()
    if box is None:
        raise SystemExit("the picture is empty: nothing has alpha")
    art = art.crop(box)
    # Fit: no side beyond FIT_MAX, and the area at most FIT_AREA.
    width, height = art.size
    scale = min(FIT_MAX / max(width, height), (FIT_AREA / (width * height)) ** 0.5)
    k = SUPERSAMPLE
    fitted = art.resize((max(1, round(width * scale * k)), max(1, round(height * scale * k))), Image.LANCZOS)
    canvas = round(SIZE * k)
    layer = Image.new("RGBA", (canvas, canvas), (0, 0, 0, 0))
    layer.alpha_composite(fitted, ((canvas - fitted.width) // 2, (canvas - fitted.height) // 2))
    alpha = layer.getchannel("A")

    rim = outline(alpha, RIM_SIGMA)
    edge = outline(alpha, EDGE_SIGMA)
    cut = Image.new("RGBA", layer.size, INK + (0,))
    cut.putalpha(rim)
    paper = Image.new("RGBA", layer.size, PAPER + (0,))
    paper.putalpha(edge)
    cut.alpha_composite(paper)
    cut.alpha_composite(layer)

    dx, dy, opacity = SHADOW
    shadow_alpha = ImageChops.offset(cut.getchannel("A"), round(dx * k), round(dy * k)).point(lambda a: int(a * opacity))
    out = Image.new("RGBA", layer.size, INK + (0,))
    out.putalpha(shadow_alpha)
    out.alpha_composite(cut)
    return out.resize((side, side), Image.LANCZOS)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("art", help="the item on a transparent background")
    parser.add_argument("out", help="where to write the sticker, as ui/sticker_<item name>.png")
    parser.add_argument("--side", type=positive, default=128, help="pixels per side of the sticker (default 128)")
    args = parser.parse_args()
    sticker(Image.open(args.art), args.side).save(args.out)


if __name__ == "__main__":
    main()
