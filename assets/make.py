"""Draws the logo and writes every file in this folder. Needs only Python: python assets/make.py"""
import struct, zlib
from pathlib import Path

BLUE, ORANGE = ("#7093FF", "#3056D3"), ("#FFAA4D", "#F07F10")  # top, bottom
GREY = ("#A3AAB6", "#7F8794"), ("#8E96A3", "#6C7481")
STAND, STAND_OFF, WHITE, RED = ("#7C879B",) * 2, ("#8A919D",) * 2, ("#FFFFFF",) * 2, ("#F0443E", "#D3211C")

# Each size is drawn on its own pixel grid, nothing is scaled down. [x, y, width, height] of the left half, which is mirrored to the right;
# radius of its outer and inner corners; head; shoulders and their radius; neck; foot and its radius; warning dot [x, y, size].
# Without a head there is no room for people.
GRID = {
    16: ([0, 1, 7, 10], 2, 1, None, None, 0, [7, 11, 2, 2], [4, 13, 8, 2], 1, [8, 8, 8]),
    20: ([0, 1, 9, 13], 3, 1, [3, 3, 3, 3], [2, 7, 5, 5], 2, [8, 14, 4, 2], [5, 16, 10, 2], 1, [10, 10, 10]),
    24: ([0, 2, 11, 15], 3, 1, [3, 4, 5, 5], [2, 10, 7, 5], 3, [10, 17, 4, 2], [6, 19, 12, 2], 1, [12, 12, 12]),
    32: ([1, 3, 14, 20], 4, 1.5, [5, 7, 6, 6], [3, 14, 10, 7], 5, [14, 23, 4, 3], [9, 26, 14, 3], 1.5, [17, 17, 15]),
    40: ([1, 4, 18, 25], 5, 2, [7, 9, 6, 6], [4, 17, 12, 9], 6, [18, 29, 4, 4], [11, 33, 18, 3], 1.5, [21, 21, 19]),
    48: ([1, 5, 22, 30], 6, 2, [8, 11, 8, 8], [5, 21, 14, 11], 7, [21, 35, 6, 4], [13, 39, 22, 4], 2, [26, 26, 22]),
    64: ([2, 6, 28, 40], 8, 3, [10, 14, 12, 12], [7, 28, 18, 14], 9, [28, 46, 8, 6], [18, 52, 28, 5], 2.5, [34, 34, 30]),
}

def shapes(px, look="on"):
    """(rect, radii tl tr br bl, colours; None = cut a hole) in drawing order."""
    base = px if px in GRID else 64
    half, ro, ri, head, body, rb, neck, foot, rf, dot = GRID[base]
    flip = lambda r: [base - r[0] - r[2], *r[1:]]
    left, right = GREY if look == "off" else (BLUE, ORANGE)
    stand = STAND_OFF if look == "off" else STAND
    out = [(half, (ro, ri, ri, ro), left), (flip(half), (ri, ro, ro, ri), right), (neck, (0,) * 4, stand), (foot, (rf,) * 4, stand)]
    if head:
        for f in (list, flip):
            out += [(f(head), (head[2] / 2 if head[2] > 3 else 1,) * 4, WHITE), (f(body), (rb, rb, 1, 1), WHITE)]
    if look == "problem":
        x, y, d = dot
        gap = 1 if base < 32 else 2
        out += [([x - gap, y - gap, d + 2 * gap, d + 2 * gap], (d / 2 + gap,) * 4, None), ([x, y, d, d], (d / 2,) * 4, RED)]
        w = max(2, round(d / 7)) + (d + max(2, round(d / 7))) % 2  # same parity as the dot, so it sits on whole pixels
        a, b, c = round(d * .2), round(d * .38), round(d * .7)
        out += [([x + (d - w) / 2, y + a, w, b], (w / 4,) * 4, WHITE), ([x + (d - w) / 2, y + c, w, w if d > 12 else 1], (w / 4,) * 4, WHITE)]
    k = px / base
    return [([v * k for v in r], [v * k for v in c], f) for r, c, f in out]

def rgb(c): return [int(c[i:i + 2], 16) for i in (1, 3, 5)]
def cover(r, radii, x, y):
    """How much of the pixel around (x, y) the rounded rectangle covers: from the distance to its nearest edge."""
    l, t = x - r[0], y - r[1]
    rr, b = r[2] - l, r[3] - t
    inside = min(l, t, rr, b)
    for dx, dy, q in zip((l, rr, rr, l), (t, t, b, b), radii):
        if dx < q and dy < q: inside = min(inside, q - ((q - dx) ** 2 + (q - dy) ** 2) ** .5)
    return min(1, max(0, inside + .5))

def draw(px, look="on"):
    """Rows of (r, g, b, a)."""
    img = [[(0, 0, 0, 0)] * px for _ in range(px)]
    for r, radii, fill in shapes(px, look):
        for y in range(max(0, int(r[1]) - 1), min(px, int(r[1] + r[3]) + 2)):
            t = min(1, max(0, (y + .5 - r[1]) / r[3]))
            col = fill and [a + (b - a) * t for a, b in zip(rgb(fill[0]), rgb(fill[1]))]
            for x in range(max(0, int(r[0]) - 1), min(px, int(r[0] + r[2]) + 2)):
                c = cover(r, radii, x + .5, y + .5)
                if c == 0: continue
                *old, a = img[y][x]
                if not fill: img[y][x] = (*old, a * (1 - c)); continue
                n = c + a * (1 - c)
                img[y][x] = (*((s * c + o * a * (1 - c)) / n for s, o in zip(col, old)), n)
    return [[(round(r), round(g), round(b), round(a * 255)) if a > 0 else (0, 0, 0, 0) for r, g, b, a in row] for row in img]

def png(img):
    chunk = lambda k, d: struct.pack(">I", len(d)) + k + d + struct.pack(">I", zlib.crc32(k + d))
    raw = b"".join(b"\0" + bytes(v for p in row for v in p) for row in img)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", len(img[0]), len(img), 8, 6, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")
def dib(img):
    n = len(img)
    # Besides alpha, the old 1-bit mask (1 = transparent), rows padded to 32 bits, both bottom up.
    mask = b"".join(int("".join("01"[p[3] == 0] for p in row).ljust((n + 31) // 32 * 32, "0"), 2).to_bytes((n + 31) // 32 * 4, "big") for row in reversed(img))
    return struct.pack("<IiiHHIIiiII", 40, n, n * 2, 1, 32, 0, 0, 0, 0, 0, 0) + bytes(v for row in reversed(img) for r, g, b, a in row for v in (b, g, r, a)) + mask
def ico(sizes, look="on"):
    data = [png(draw(s, look)) if s == 256 else dib(draw(s, look)) for s in sizes]
    head, at = struct.pack("<HHH", 0, 1, len(sizes)), 6 + 16 * len(sizes)
    for s, d in zip(sizes, data):
        head += struct.pack("<BBBBHHII", s % 256, s % 256, 0, 0, 1, 32, len(d), at)
        at += len(d)
    return head + b"".join(data)

def svg():
    n = lambda v: f"{v:g}"
    out, defs = [], {}
    for (x, y, w, h), (a, b, c, d), fill in shapes(64):
        key = "g" + fill[0][1:]
        if fill[0] != fill[1]: defs[key] = f'<linearGradient id="{key}" x2="0" y2="1"><stop stop-color="{fill[0]}"/><stop offset="1" stop-color="{fill[1]}"/></linearGradient>'
        paint = f"url(#{key})" if key in defs else fill[0]
        arc = lambda r, dx, dy: f"a{n(r)} {n(r)} 0 0 1 {n(dx)} {n(dy)}" if r else ""
        out.append(f'<path fill="{paint}" d="M{n(x + a)} {n(y)}H{n(x + w - b)}{arc(b, b, b)}V{n(y + h - c)}{arc(c, -c, c)}H{n(x + d)}{arc(d, -d, -d)}V{n(y + a)}{arc(a, a, -a)}Z"/>')
    return '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">\n<title>multiseatcom</title>\n<defs>' + "".join(defs.values()) + "</defs>\n" + "\n".join(out) + "\n</svg>\n"

if __name__ == "__main__":
    here = Path(__file__).parent
    small = [16, 20, 24, 32, 40, 48]
    (here / "logo.svg").write_text(svg(), encoding="utf-8", newline="\n")
    (here / "logo.png").write_bytes(png(draw(512)))
    (here / "multiseat-com.ico").write_bytes(ico(small + [64, 128, 256]))
    # "on" is the same drawing as in multiseat-com.ico, which is what the exe carries for it.
    for look in ("on", "off", "problem"): (here / f"tray-{look}.ico").write_bytes(ico(small, look))
