"""Hintergrundbilder der Oberflaeche (Z81), gerechnet statt fotografiert:
gestaffelte Schalen und Federn mit Lichtkante und weichem Schatten.

    python hintergruende_bauen.py <Ordner> [Bogen.png] [--punkte 1280x720]

Schreibt je Motiv <name>_hell.jpg und <name>_dunkel.jpg (640 x 360 oder so
gross wie das Display: 1280x720 Waveshare, 800x480 Guition). Das
Geraet rastert beim Laden auf RGB565, deshalb hier volle 8 Bit.
"""
import io
import os
import sys

import numpy as np
from PIL import Image
from packen import packen

W, H = 640, 360
# Bildpunkte; die Formen stehen in 640er Breite, die Hoehe folgt dem Format
PX, PY = 640, 360


def f3(h):
    return np.array([(h >> 16) & 255, (h >> 8) & 255, h & 255], np.float32) / 255


def ellipse(xx, yy, cx, cy, a, b, rot):
    """Abstand zum Rand einer gedrehten Ellipse und Richtung nach aussen."""
    c, s = np.cos(np.radians(rot)), np.sin(np.radians(rot))
    dx, dy = xx - cx, yy - cy
    u, v = (dx * c + dy * s) / a, (-dx * s + dy * c) / b
    k = np.sqrt(u * u + v * v) + 1e-6
    gu, gv = u / a / k, v / b / k
    g = np.sqrt(gu * gu + gv * gv) + 1e-9
    return (k - 1) / g, (gu * c - gv * s) / g, (gu * s + gv * c) / g


def malen(p, S=3):
    """S x S Stuetzstellen je Bildpunkt, in Streifen (Speicher)"""
    return np.concatenate([streifen(p, S, y, min(y + 60, PY)) for y in range(0, PY, 60)], 0)


def streifen(p, S, von, bis):
    yy, xx = np.mgrid[von * S:bis * S, 0:PX * S].astype(np.float32)
    k = W / PX / S
    xx, yy = (xx + .5) * k, (yy + .5) * k
    if p.get("spiegeln"):
        xx = W - xx
    t = np.clip(xx / W * .55 + yy / (PY * W / PX) * .45, 0, 1)[..., None]
    img = f3(p["grund"][0]) * (1 - t) + f3(p["grund"][1]) * t
    w = np.exp(-((xx + 20) ** 2 + (yy + 40) ** 2) / (2 * 190 ** 2))[..., None] * p["warm"][1]
    img = img * (1 - w) + f3(p["warm"][0]) * w
    lx, ly = (.62 if p.get("spiegeln") else -.62), -.78
    sc = f3(p["schatten"])
    for g, farben, sch, sr, weich, a0 in p["lagen"]:
        d, nx, ny = ellipse(xx, yy, *g)
        if p.get("spiegeln"):
            nx = -nx
        ds, _, _ = ellipse(xx, yy, g[0] + 10, g[1] + 8, *g[2:])
        sh = sch * np.exp(-np.maximum(ds, 0) / sr) + .12 * np.exp(-np.maximum(d, 0) / 6)
        img = img * (1 - np.clip(sh, 0, 1)[..., None] * (1 - sc))
        t = np.maximum(-d, 0)
        k = (1 - np.exp(-t / 110))[..., None]
        col = f3(farben[0]) * (1 - k) + f3(farben[1]) * k
        fac = np.clip(nx * lx + ny * ly, 0, 1)
        col = col + (1 - col) * np.clip(np.exp(-t / 20) * (.06 + .40 * fac) * p["licht"], 0, 1)[..., None]
        e = np.exp(-(t / (1 + weich)) ** 2) * (.18 + .72 * fac) * p["licht"]
        col = col + (1 - col) * np.clip(e, 0, 1)[..., None]
        a = np.clip(.5 - d / (2 * weich), 0, 1)
        a = (a * a * (3 - 2 * a) * a0)[..., None]
        img = img * (1 - a) + col * a
    return np.clip(img, 0, 1).reshape(bis - von, S, PX, S, 3).mean((1, 3))


RUND = [(760, 120, 640, 520, -18), (900, 60, 640, 470, -22), (930, 130, 560, 430, -28), (960, 210, 500, 420, -35), (985, 215, 490, 410, -38), (1010, 290, 450, 380, -45), (1080, 330, 400, 350, -52)]
# flachere Wellen, von unten gestaffelt
WELLE = [(420, 560, 900, 420, -10), (560, 600, 820, 400, -16), (300, 640, 760, 390, 8), (640, 650, 700, 380, -20), (700, 660, 660, 372, -24), (240, 700, 640, 350, 12), (760, 740, 600, 360, -28)]
# weiter Bogen quer ueber das Bild
BOGEN = [(200, 460, 620, 420, 24), (120, 480, 600, 380, 26), (60, 470, 560, 350, 30), (20, 500, 520, 340, 34), (10, 505, 505, 325, 34), (-40, 520, 460, 300, 38), (-90, 540, 420, 270, 42)]
SR = (60, 50, 44, 34, 36, 36, 40)
KANTE = (5, 2.5, 1, .6, .6, .6, .6)
DECK = (.92, .95, .97, 1, 1, 1, 1)


def motiv(formen, grund, warm, schatten, licht, farben, staerke, **k):
    st = (.15, .18, .24, .28, .36, .42, .42) if staerke == 1 else (.38, .42, .46, .50, .55, .60, .60)
    return dict(grund=grund, warm=warm, schatten=schatten, licht=licht, lagen=list(zip(formen, farben, st, SR, KANTE, DECK)), **k)


def mische(a, b, t):
    v = f3(a) * (1 - t) + f3(b) * t
    return int(round(v[0] * 255)) << 16 | int(round(v[1] * 255)) << 8 | int(round(v[2] * 255))


def verlauf(stufen, n):
    """n Farben gleichmaessig ueber die Stufen"""
    aus = []
    for i in range(n):
        x = i / (n - 1) * (len(stufen) - 1)
        k = min(int(x), len(stufen) - 2)
        aus.append(mische(stufen[k], stufen[k + 1], x - k))
    return aus


def federn(px, py, winkel, laenge, breite, n):
    """n Federn eines Fluegels, gefaechert um den Punkt (px, py)"""
    aus = []
    for i in range(n):
        t = i / (n - 1)
        w, a, b = (p[0] + (p[1] - p[0]) * t for p in (winkel, laenge, breite))
        aus.append((px + np.cos(np.radians(w)) * a * .92, py + np.sin(np.radians(w)) * a * .92, a, b, w))
    return aus


def fluegel(grund, warm, schatten, licht, schwung, deck, staerke):
    """Gefaecherter Fluegel: grosse Schwungfedern, davor kurze Deckfedern"""
    gross = federn(790, 455, (180, 262), (372, 330), (60, 50), 10)
    kurz = federn(800, 465, (190, 250), (205, 176), (45, 40), 6)
    lagen = [(g, f, staerke[0], 26, .8, 1) for g, f in zip(gross, zip(verlauf(schwung[0], 10), verlauf(schwung[1], 10)))]
    lagen += [(g, f, staerke[1], 20, .7, 1) for g, f in zip(kurz, zip(verlauf(deck[0], 6), verlauf(deck[1], 6)))]
    return dict(grund=grund, warm=warm, schatten=schatten, licht=licht, lagen=lagen)


MOTIVE = {
    "federn": (
        fluegel((0xF6FBFA, 0xD3EDEA), (0xFFF4E6, .90), 0x2A7C8C, 1.0,
                ([0xC9F1EA, 0x7ADCD0, 0x35B9BD, 0x2388CF, 0x2F5BC0], [0x9FE2D8, 0x45C0B4, 0x1698A2, 0x1660AE, 0x1E3A90]),
                ([0xFFD08A, 0xF58A5A, 0xE0457A], [0xF2A14E, 0xDB5A3C, 0xA8215E]), (.24, .40)),
        fluegel((0x0E1A1E, 0x081012), (0x1E2C2C, .50), 0x000304, .42,
                ([0x173A40, 0x1C5E62, 0x17707C, 0x1C4F8C, 0x24387E], [0x102A30, 0x123F46, 0x0E4A56, 0x10305E, 0x141F50]),
                ([0xB07A42, 0xA8523A, 0x8E2E54], [0x7E5230, 0x74332A, 0x561A38]), (.55, .62))),
    "schalen": (
        motiv(RUND, (0xE9F2FB, 0xB4CFEF), (0xFFE9D8, .80), 0x2A50A6, 1.0,
              [(0xD6E7F9, 0xA9CBF0), (0xB6D3F6, 0x7CAEE9), (0x94BFF2, 0x548FDD), (0xFFD5BB, 0xEE9F80), (0x679DE8, 0x2A5DBC), (0x3B72CF, 0x143178), (0x2C5DB8, 0x0E2560)], 1),
        motiv(RUND, (0x111B2E, 0x0A1120), (0x2A2A3C, .55), 0x01030A, .36,
              [(0x1A2844, 0x142039), (0x21365D, 0x182B4E), (0x2B4A80, 0x1C366A), (0xBE7862, 0x8A4C40), (0x3059A4, 0x1A3875), (0x23458A, 0x0E204E), (0x1D3B7A, 0x0A183E)], 2)),
    "duenen": (
        motiv(WELLE, (0xF7F3EE, 0xF3D9C4), (0xFFFFFF, .70), 0x8A4A30, 1.0,
              [(0xFBE7D6, 0xF6CDB0), (0xF9D3B4, 0xF0AE88), (0xF6BC98, 0xE48F6C), (0xF3E9E0, 0xD9C3B4), (0xE99A78, 0xC9654C), (0xC96A54, 0x8E3E3A), (0xA04A48, 0x5E2834)], 1),
        motiv(WELLE, (0x1E1820, 0x140F18), (0x3A2A34, .50), 0x050205, .34,
              [(0x33242C, 0x281C24), (0x472E34, 0x36222A), (0x5F3A3C, 0x482A30), (0x8E7468, 0x5C4844), (0x8A4C42, 0x5E3030), (0x662F34, 0x3E1C26), (0x4C222C, 0x28121C)], 2)),
    "wald": (
        motiv(BOGEN, (0xF1F6F1, 0xCFE3D8), (0xFFF6DC, .75), 0x1E5A48, 1.0,
              [(0xDDEEE2, 0xB6D9C6), (0xBFE0CE, 0x8AC2A8), (0x98CDB4, 0x5AA386), (0xF2E3B0, 0xD9BC6A), (0x5FAE92, 0x2C7A62), (0x2F806A, 0x12483C), (0x226553, 0x0B332B)], 1),
        motiv(BOGEN, (0x101C1A, 0x0A1312), (0x24302A, .55), 0x010504, .34,
              [(0x182B28, 0x12211F), (0x1E3A35, 0x162D29), (0x27504A, 0x1A3A36), (0x9A8850, 0x6A5A34), (0x2C6456, 0x1A4038), (0x1F4C42, 0x0E2822), (0x193F37, 0x0A1E1A)], 2)),
    "graphit": (
        motiv(RUND, (0xF3F4F6, 0xD5D9DF), (0xFFFFFF, .80), 0x2A3240, 1.0,
              [(0xE6E9ED, 0xCBD0D8), (0xD2D7DE, 0xAFB6C0), (0xB9C0CA, 0x8D96A3), (0xF4F5F7, 0xD4D9E0), (0x8E97A5, 0x5C6675), (0x5F6979, 0x2E3645), (0x4A5464, 0x202736)], 1, spiegeln=True),
        motiv(RUND, (0x16181D, 0x0D0F13), (0x2A2D34, .55), 0x020203, .34,
              [(0x22252C, 0x1B1E24), (0x2D3139, 0x23272E), (0x3A404A, 0x2C313A), (0x7E8794, 0x565E6A), (0x414956, 0x2B313C), (0x303642, 0x191D25), (0x282D38, 0x13161D)], 2, spiegeln=True)),
}

if __name__ == "__main__":
    if "--punkte" in sys.argv:
        i = sys.argv.index("--punkte")
        PX, PY = map(int, sys.argv[i + 1].split("x"))
        del sys.argv[i:i + 2]
    os.makedirs(sys.argv[1], exist_ok=True)
    bogen, summe = [], 0
    for name, paar in MOTIVE.items():
        reihe = []
        for art, p in zip(("hell", "dunkel"), paar):
            b = Image.fromarray(np.round(malen(p) * 255).astype(np.uint8))
            jpeg = io.BytesIO()
            b.save(jpeg, "JPEG", quality=76, subsampling=2, optimize=True, progressive=False)
            z = packen(jpeg.getvalue())
            open(os.path.join(sys.argv[1], f"{name}_{art}.z"), "wb").write(z)
            summe += len(z)
            print(name, art, len(z))
            reihe.append(np.asarray(Image.open(jpeg)))
        bogen.append(np.concatenate(reihe, 1))
    print("zusammen", summe)
    if len(sys.argv) > 2:
        im = Image.fromarray(np.concatenate(bogen, 0))
        im.resize((im.width // 2, im.height // 2), Image.LANCZOS).save(sys.argv[2])
