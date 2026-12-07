#!/usr/bin/env python3
"""Turn a monospace TrueType/OpenType font into a Linux console font (PSF2, 512 glyphs).

Usage: make-psf.py FONT.ttf WIDTH HEIGHT OUT.psf [--preview OUT.png]

Letters, digits and punctuation come from the font. The characters Sant OS draws its frames
with (box drawing, heavy box drawing, block elements, triangles, ellipsis) are drawn here so
they meet exactly at the cell edges, which a proportional outline font cannot guarantee.
"""
import struct, sys
from PIL import Image, ImageDraw, ImageFont

def args():
    a = sys.argv[1:]
    prev = None
    if "--preview" in a:
        i = a.index("--preview"); prev = a[i + 1]; del a[i:i + 2]
    font, w, h, out = a
    return font, int(w), int(h), out, prev

FONT, W, H, OUT, PREVIEW = args()

# --- which characters go in the font -------------------------------------------------------
text_chars = [chr(c) for c in range(0x20, 0x7f)] + [chr(c) for c in range(0xa0, 0x100)]
text_chars += list("‘’“”–—•·°€…")
light = "─│┌┐└┘├┤┬┴┼"
heavy = "━┃┏┓┗┛┣┫┳┻╋"
blocks = "█▀▄▌▐░▒▓"
arrows = "▲▼►◄↑↓←→"
drawn = light + heavy + blocks + arrows + "…"

# --- render text glyphs from the font, scaled so the advance fills the cell width -----------
probe = ImageFont.truetype(FONT, 200)
adv = probe.getlength("M") / 200.0            # advance width per point
asc, desc = probe.getmetrics()
cap = probe.getbbox("H")                      # (x0, top, x1, baseline)
size = W / adv * 1.08
font = ImageFont.truetype(FONT, round(size * 4))   # render 4x, then downsample: smoother
S = 4
cap_h = (cap[3] - cap[1]) / 200.0 * size      # cap height in pixels at the final size
desc_px = desc / 200.0 * size
# Put the baseline so the descenders just fit at the bottom of the cell.
baseline = H - max(2, round(desc_px * 0.8)) - 1

def render_text(ch):
    big = Image.new("L", (W * S, H * S), 0)
    d = ImageDraw.Draw(big)
    # anchor "ls": left, baseline
    d.text((0, baseline * S), ch, fill=255, font=font, anchor="ls")
    small = big.resize((W, H), Image.LANCZOS)
    return [[1 if small.getpixel((x, y)) >= 85 else 0 for x in range(W)] for y in range(H)]

def blank():
    return [[0] * W for _ in range(H)]

def render_drawn(ch):
    g = blank()
    cx, cy = W // 2, H // 2
    t = 1 if ch in light else 2                # line thickness
    def hline(x0, x1):
        for y in range(cy - (t - 1) // 2 - (t > 1 and 0), cy - (t - 1) // 2 + t):
            for x in range(x0, x1): g[y][x] = 1
    def vline(y0, y1):
        for x in range(cx - (t - 1) // 2, cx - (t - 1) // 2 + t):
            for y in range(y0, y1): g[y][x] = 1
    L, R, U, D = (lambda: hline(0, cx + t)), (lambda: hline(cx, W)), (lambda: vline(0, cy + t)), (lambda: vline(cy, H))
    shapes = {
        "─": "LR", "│": "UD", "┌": "RD", "┐": "LD", "└": "RU", "┘": "LU",
        "├": "UDR", "┤": "UDL", "┬": "LRD", "┴": "LRU", "┼": "LRUD",
    }
    hv = dict(zip(heavy, light))
    base = hv.get(ch, ch)
    if base in shapes:
        for s in shapes[base]: {"L": L, "R": R, "U": U, "D": D}[s]()
        return g
    if ch == "█": return [[1] * W for _ in range(H)]
    if ch == "▀": return [[1] * W if y < H // 2 else [0] * W for y in range(H)]
    if ch == "▄": return [[1] * W if y >= H // 2 else [0] * W for y in range(H)]
    if ch == "▌": return [[1 if x < W // 2 else 0 for x in range(W)] for y in range(H)]
    if ch == "▐": return [[1 if x >= W // 2 else 0 for x in range(W)] for y in range(H)]
    if ch in "░▒▓":
        k = "░▒▓".index(ch)
        pat = [lambda x, y: (x % 4 == 0 and y % 2 == 0), lambda x, y: (x + y) % 2 == 0, lambda x, y: not (x % 4 == 2 and y % 2 == 1)][k]
        return [[1 if pat(x, y) else 0 for x in range(W)] for y in range(H)]
    if ch == "…":
        y = baseline - 1
        for x in (1, W // 2, W - 2):
            g[y][x] = 1
            if W >= 10: g[y][x - 1] = 1; g[y - 1][x] = 1; g[y - 1][x - 1] = 1
        return g
    # the four arrows (the font has none): a stem and a two-pixel-wide head, pixel by pixel
    if ch in "←→↑↓":
        g = [[0] * W for _ in range(H)]
        b, c = int(round(baseline)), int(round(cap_h))
        cy = b - c // 2; cx = W // 2 - (1 if W % 2 == 0 else 0)
        n = max(2, min(W, c) // 2 - 1)              # head length
        if ch in "←→":
            for x in range(1, W - 1): g[cy][x] = 1
            tip = 1 if ch == "←" else W - 2; step = 1 if ch == "←" else -1
            for k in range(n + 1):
                for yy in (cy - k, cy + k):
                    if 0 <= yy < H: g[yy][tip + step * k] = 1
        else:
            t0, t1 = b - c, b - 1
            for y in range(t0, t1 + 1): g[y][cx] = 1
            tip = t0 if ch == "↑" else t1; step = 1 if ch == "↑" else -1
            for k in range(n + 1):
                for xx in (cx - k, cx + k):
                    if 0 <= xx < W: g[tip + step * k][xx] = 1
        return g
    # triangles: draw with PIL polygons at 4x
    big = Image.new("L", (W * S, H * S), 0); d = ImageDraw.Draw(big)
    m = W * S * 0.12; top = (baseline - cap_h) * S; bot = baseline * S
    if ch == "▲": d.polygon([(m, bot), (W * S - m, bot), (W * S / 2, top)], fill=255)
    elif ch == "▼": d.polygon([(m, top), (W * S - m, top), (W * S / 2, bot)], fill=255)
    elif ch == "►": d.polygon([(m, top), (m, bot), (W * S - m, (top + bot) / 2)], fill=255)
    elif ch == "◄": d.polygon([(W * S - m, top), (W * S - m, bot), (m, (top + bot) / 2)], fill=255)
    else:
        try:
            return render_text(ch)
        except Exception:
            return blank()
    small = big.resize((W, H), Image.LANCZOS)
    return [[1 if small.getpixel((x, y)) >= 85 else 0 for x in range(W)] for y in range(H)]

glyphs, table = [], []
def add(ch, g):
    glyphs.append(g); table.append(ch)

# PSF fonts must put the replacement glyph somewhere; glyph 0 is shown for unknown characters.
add("�", render_drawn("▒"))
for ch in text_chars:
    if ch in drawn: continue
    add(ch, render_text(ch))
for ch in drawn:
    add(ch, render_drawn(ch))
assert len(glyphs) <= 512, len(glyphs)
while len(glyphs) < 512:
    glyphs.append(blank()); table.append(None)

# --- write PSF2 -----------------------------------------------------------------------------
row = (W + 7) // 8
def pack(g):
    out = bytearray()
    for y in range(H):
        for b in range(row):
            v = 0
            for i in range(8):
                x = b * 8 + i
                if x < W and g[y][x]: v |= 0x80 >> i
            out.append(v)
    return bytes(out)
hdr = struct.pack("<IIIIIIII", 0x864ab572, 0, 32, 0x01, len(glyphs), row * H, H, W)
with open(OUT, "wb") as f:
    f.write(hdr)
    for g in glyphs: f.write(pack(g))
    for ch in table:
        if ch is not None: f.write(ch.encode("utf-8"))
        if ch == " ": f.write(" ".encode("utf-8"))   # no-break space looks the same
        f.write(b"\xff")
print(f"{OUT}: {len(glyphs)} glyphs, {W}x{H}, {sum(t is not None for t in table)} mapped")

if PREVIEW:
    idx = {ch: i for i, ch in enumerate(table) if ch}
    lines = [
        "┌──────────────────────────────────────┐",
        "│ 2026.12.06  18:45                    │",
        "│ █▄ █ █▀█ █ █ █▀█ █▀                  │",
        "│ █ ▀█ █▄█ █▄█ █ █ ▄█                  │",
        "│   People    Places    Things         │",
        "│ ▲ 2  Ada Lovelace   ┏━━━┓ org  Byte  │",
        "│ ▼ 5  Grace Hopper   ┗━━━┛ tel  +1 55…│",
        "│ The quick brown fox jumps over 0Oo1lI│",
        "└──────────────────────────────────────┘",
    ]
    cols = max(len(l) for l in lines)
    img = Image.new("L", (cols * W, len(lines) * H), 0)
    for r, l in enumerate(lines):
        for c, ch in enumerate(l):
            g = glyphs[idx.get(ch, 0)]
            for y in range(H):
                for x in range(W):
                    if g[y][x]: img.putpixel((c * W + x, r * H + y), 230)
    img = img.resize((img.width * 3, img.height * 3), Image.NEAREST)
    img.save(PREVIEW)
