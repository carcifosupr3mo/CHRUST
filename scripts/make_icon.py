"""Rigenera chrust_icon.png e chrust.ico da assets/chrust_icon_source.jpg.

Sfondo bianco -> trasparente. I pixel quasi bianchi/neutri OLTRE il raggio della
gola tra i denti (r > r_gola) diventano trasparenti con transizione di 2 px
(a 256 px) attorno a r_gola; tutto il resto (denti colorati, anello e spirali
bianche interne, r <= r_gola) resta opaco.
Uso: python -I scripts/make_icon.py
"""
import math
from PIL import Image, ImageFilter

SRC = "assets/chrust_icon_source.jpg"
OUT_PNG = "crates/app/assets/chrust_icon.png"
OUT_ICO = "crates/app/assets/chrust.ico"

src = Image.open(SRC).convert("RGB")
N = src.size[0]
px = src.load()


def smooth(x):
    x = max(0.0, min(1.0, x))
    return x * x * (3 - 2 * x)


# "whiteness": 1 = bianco/neutro chiaro, 0 = colorato
def whiteness(p):
    r, g, b = p
    mn, mx = min(p), max(p)
    lum = smooth((mn - 205) / 40.0)  # alta luminosita'
    sat = 1.0 - smooth((mx - mn - 18) / 30.0)  # bassa saturazione
    return lum * sat


# bounding box dei pixel colorati -> centro
xs0 = ys0 = N
xs1 = ys1 = 0
for y in range(0, N, 2):
    for x in range(0, N, 2):
        if whiteness(px[x, y]) < 0.3:
            xs0, xs1 = min(xs0, x), max(xs1, x)
            ys0, ys1 = min(ys0, y), max(ys1, y)
cx, cy = (xs0 + xs1) / 2.0, (ys0 + ys1) / 2.0

# r_gola = minimo (sugli angoli) del raggio massimo dei pixel colorati
samples = 720
r_gola = 1e9
for i in range(samples):
    a = 2 * math.pi * i / samples
    last = 0
    for r in range(0, N // 2):
        x = int(cx + r * math.cos(a))
        y = int(cy + r * math.sin(a))
        if 0 <= x < N and 0 <= y < N and whiteness(px[x, y]) < 0.3:
            last = r
    r_gola = min(r_gola, last)
print("centro", cx, cy, "r_gola", r_gola, "(su", N, "px)")

# transizione di 2 px a 256 px => 2*N/256 px sul sorgente, centrata su r_gola
half = (2.0 * N / 256.0) / 2.0
# leggero margine: la gola vera e' il bordo del corpo colorato
r_c = r_gola + 1.0

W = [[0.0] * N for _ in range(N)]
alpha = Image.new("L", (N, N))
apx = alpha.load()
for y in range(N):
    for x in range(N):
        w = whiteness(px[x, y])
        rad = math.hypot(x + 0.5 - cx, y + 0.5 - cy)
        outside = smooth((rad - (r_c - half)) / (2 * half))  # 0 dentro, 1 fuori
        a = 1.0 - w * outside
        apx[x, y] = int(round(255 * a))
        W[y][x] = w

# colore: dove l'alpha e' < 1 sostituisci con il colore dei vicini colorati (no aloni bianchi)
col = Image.new("RGB", (N, N))
cpx = col.load()
wt = Image.new("L", (N, N))
wpx = wt.load()
for y in range(N):
    for x in range(N):
        c = px[x, y]
        k = 1.0 - W[y][x]
        k = 1.0 if k > 0.9 else 0.0
        wpx[x, y] = int(255 * k)
        cpx[x, y] = (int(c[0] * k), int(c[1] * k), int(c[2] * k))
rad_blur = 3 * N / 256.0
bc = col.filter(ImageFilter.GaussianBlur(rad_blur))
bw = wt.filter(ImageFilter.GaussianBlur(rad_blur))
bcp, bwp = bc.load(), bw.load()
out = Image.new("RGBA", (N, N))
opx = out.load()
for y in range(N):
    for x in range(N):
        a = apx[x, y]
        c = px[x, y]
        if a < 250:
            k = bwp[x, y] / 255.0
            if k > 0.02:
                c = tuple(min(255, int(bcp[x, y][i] / k)) for i in range(3))
        opx[x, y] = (c[0], c[1], c[2], a)

# ritaglio al bounding box con piccolo margine, quadrato
alpha_bbox = out.getchannel("A").point(lambda v: 255 if v > 8 else 0).getbbox()
x0, y0, x1, y1 = alpha_bbox
side = max(x1 - x0, y1 - y0)
side = int(side * 1.06)
mx, my = (x0 + x1) / 2, (y0 + y1) / 2
box = (int(mx - side / 2), int(my - side / 2), int(mx + side / 2), int(my + side / 2))
canvas = Image.new("RGBA", (side, side), (0, 0, 0, 0))
canvas.paste(out, (-box[0], -box[1]))
big = canvas.resize((1024, 1024), Image.LANCZOS)

png = big.resize((256, 256), Image.LANCZOS)
png.save(OUT_PNG)
png.save(OUT_ICO, sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)], append_images=[])
print("ok")
