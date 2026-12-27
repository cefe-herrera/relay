"""Draws the Relay app icon (the same shape as relay.svg) and writes
relay.png (256px) and relay.ico (16 to 256px). Needs Pillow."""
import math
import pathlib
from PIL import Image, ImageDraw

HERE = pathlib.Path(__file__).parent
BG, BORDER, INK = (0x15, 0x17, 0x1A, 255), (0x30, 0x34, 0x3A, 255), (0x55, 0xD6, 0xA0, 255)


def draw(size: int, scale: float = 13.0, stroke: float = 1.6) -> Image.Image:
    ss = 8  # supersampling
    n = size * ss
    unit = n / 256
    image = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    d = ImageDraw.Draw(image)
    d.rounded_rectangle([8 * unit, 8 * unit, 248 * unit, 248 * unit], radius=54 * unit, fill=BG,
                        outline=BORDER, width=max(1, round(4 * unit)))

    def at(x, y):
        return ((128 + (x - 7.75) * scale) * unit, (128 + (y - 8) * scale) * unit)

    width = stroke * scale * unit
    r = width / 2

    def dot(p):
        d.ellipse([p[0] - r, p[1] - r, p[0] + r, p[1] + r], fill=INK)

    def line(points):
        pts = [at(*p) for p in points]
        d.line(pts, fill=INK, width=round(width))
        for p in pts:
            dot(p)

    arc = [(10 + 3 * math.cos(math.radians(a)), 8 + 3 * math.sin(math.radians(a))) for a in range(-90, 91, 3)]
    line([(2.5, 5), (10, 5)] + arc + [(10, 11), (6, 11)])
    line([(5, 2.5), (2.5, 5), (5, 7.5)])
    line([(8, 8.5), (5.5, 11), (8, 13.5)])
    return image.resize((size, size), Image.LANCZOS)


# Small sizes get a bolder glyph so it stays legible in the taskbar.
def at_size(size):
    if size <= 24:
        return draw(size, scale=15.0, stroke=2.3)
    if size <= 48:
        return draw(size, scale=14.0, stroke=1.9)
    return draw(size)


sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]
images = [at_size(s) for s in sizes]
images[-1].save(HERE / "relay.png")
images[-1].save(HERE / "relay.ico", format="ICO", append_images=images[:-1], sizes=[(s, s) for s in sizes])
