#!/usr/bin/env python3
"""Render the boot splash: TEXT in FONT, light on black, as the kernel's 224-colour boot logo (PPM).

Usage: make-logo.py FONT.ttf TEXT OUT.ppm [--preview OUT.png]

The kernel draws this image (once, centred: fbcon=logo-count:1 fbcon=logo-pos:center) as soon as the
screen comes up, and it stays until Sant OS clears the screen.
"""
import sys
from PIL import Image, ImageDraw, ImageFont

a = sys.argv[1:]
prev = None
if "--preview" in a:
    i = a.index("--preview"); prev = a[i + 1]; del a[i:i + 2]
FONT, TEXT, OUT = a

W, H = 480, 160                  # fits the 640x480 screen with room around it
img = Image.new("L", (W, H), 0)
d = ImageDraw.Draw(img)
size = 96                          # largest size that leaves a margin on both sides
while True:
    font = ImageFont.truetype(FONT, size)
    x0, y0, x1, y1 = d.textbbox((0, 0), TEXT, font=font)
    if x1 - x0 <= W - 48 or size <= 12: break
    size -= 2
d.text(((W - (x1 - x0)) / 2 - x0, (H - (y1 - y0)) / 2 - y0), TEXT, fill=235, font=font)
# The kernel logo allows at most 224 colours; 16 grey levels keep the edges smooth.
img = img.point(lambda v: (v * 15 // 255) * 17)

with open(OUT, "w") as f:
    f.write(f"P3\n{W} {H}\n255\n")
    px = img.load()
    for y in range(H):
        f.write(" ".join(f"{px[x, y]} {px[x, y]} {px[x, y]}" for x in range(W)) + "\n")
if prev:
    img.save(prev)
print(f"{OUT}: {W}x{H}, {len(set(img.tobytes()))} colours")
