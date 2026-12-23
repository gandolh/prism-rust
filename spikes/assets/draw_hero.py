"""Draws hero.jpg, the picture at the top of both sketches: a dusk sky over layered hills.

Our own art, made from nothing but numbers. Run it from this folder with `python3 -I draw_hero.py`.
It needs Pillow.
"""

import math
import random
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw, ImageFilter

WIDTH, HEIGHT = 1920, 1080
SKY = [(0.0, (24, 30, 58)), (0.45, (92, 66, 110)), (0.75, (226, 132, 98)), (1.0, (250, 196, 128))]
HILLS = [
    # Height of the ridge, its roughness, its colour from far to near.
    (0.56, 60, (134, 92, 118)),
    (0.64, 80, (98, 70, 104)),
    (0.72, 95, (64, 54, 86)),
    (0.81, 110, (38, 40, 64)),
    (0.90, 90, (18, 24, 40)),
]


def sky():
    column = Image.new("RGB", (1, HEIGHT))
    for y in range(HEIGHT):
        at = y / (HEIGHT * 0.7)
        color = SKY[-1][1]
        for (start, low), (end, high) in zip(SKY, SKY[1:]):
            if at <= end:
                part = (at - start) / (end - start)
                color = tuple(round(a + (b - a) * part) for a, b in zip(low, high))
                break
        column.putpixel((0, y), color)
    return column.resize((WIDTH, HEIGHT))


def ridge(rng, height, roughness):
    waves = [(rng.uniform(0.5, 1.5) * 2**i, rng.uniform(0, math.tau), 0.55**i) for i in range(7)]
    points = []
    for x in range(0, WIDTH + 4, 4):
        offset = sum(math.sin(x / WIDTH * math.tau * f + phase) * size for f, phase, size in waves)
        points.append((x, height * HEIGHT + offset * roughness))
    return points


def main():
    rng = random.Random(8)
    picture = sky()

    glow = Image.new("RGB", (WIDTH, HEIGHT))
    ImageDraw.Draw(glow).ellipse((1240, 420, 1520, 700), fill=(255, 214, 160))
    picture = ImageChops.screen(picture, glow.filter(ImageFilter.GaussianBlur(70)))
    ImageDraw.Draw(picture).ellipse((1330, 510, 1430, 610), fill=(255, 236, 200))

    draw = ImageDraw.Draw(picture)
    for _ in range(260):
        x, y = rng.randrange(WIDTH), rng.randrange(int(HEIGHT * 0.38))
        draw.point((x, y), fill=(230, 230, 250))
    for height, roughness, color in HILLS:
        points = ridge(rng, height, roughness)
        draw.polygon([*points, (WIDTH, HEIGHT), (0, HEIGHT)], fill=color)

    # Grain keeps the sky from showing bands and brings the file to about 300 KB.
    grain = Image.frombytes("L", (WIDTH, HEIGHT), rng.randbytes(WIDTH * HEIGHT))
    grain = grain.filter(ImageFilter.GaussianBlur(0.8)).convert("RGB")
    picture = Image.blend(picture, ImageChops.overlay(picture, grain), 0.22)
    picture.save(Path(__file__).with_name("hero.jpg"), quality=88, optimize=True)


main()
