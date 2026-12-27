"""Formen der Glas-Symbole (Z81) aus den Material Icons bauen.

    python -I glassymbole_bauen.py <MaterialIcons-Regular.otf> <Ziel.z> [Bogen.png] [--mass 5|8]

Material Icons: Copyright 2019 Google LLC, Apache License 2.0. Schriftdatei
wie in Flutter (Zeichen mit Namen, Schnitt „rounded“).

Jede Form wird auf gleiche optische Groesse gebracht und an den Bildpunkten
ausgerichtet (Kanten bleiben scharf). Aufbau der Datei wie die der Schriften
(schrift_bauen.py): Kennung = Groesse in Punkten, Codepunkt = Stelle in
daten/icons32.png, 4 Bit Deckung je Punkt; davor 4 Byte Laenge, dann DEFLATE.
"""
import struct
import sys
import zlib

import numpy as np
from fontTools.ttLib import TTFont
from PIL import Image, ImageDraw, ImageFont

GROESSEN = (16, 24, 27, 33)
UEBER = 12
# Massstab in Vierteln: 4 = ein Punkt, 5 = Guition, 8 = Waveshare
MASS = 4

FORMEN = {
    0: "folder", 1: "terminal", 2: "web_asset", 4: "calculate", 5: "settings", 6: "tune", 7: "desktop_windows",
    9: "edit_note", 12: "restart_alt", 13: "workspaces", 14: "flag", 25: "grid_on", 32: "gesture", 33: "hub",
    35: "sports_esports", 38: "power_settings_new", 43: "local_fire_department", 50: "shopping_bag", 51: "wifi",
    52: "calendar_month", 53: "extension", 54: "mouse", 56: "bolt", 57: "monitor_heart", 58: "verified_user",
    59: "brush", 65: "music_note", 68: "style", 69: "vpn_key", 70: "image", 71: "cell_tower", 73: "picture_as_pdf",
    76: "bedtime", 82: "castle", 88: "newspaper", 98: "icecream", 104: "code", 107: "wifi_find", 108: "settings_remote",
    113: "info", 116: "filter_none", 118: "keyboard", 119: "watch_later", 121: "straighten", 125: "public",
    128: "wb_cloudy", 130: "view_in_ar", 131: "search", 132: "lock", 133: "radio",
}


def formen(datei):
    namen = {n: c for c, n in TTFont(datei).getBestCmap().items()}
    schrift = ImageFont.truetype(datei, 512)
    for stelle, name in sorted(FORMEN.items()):
        c = next(namen[name + s] for s in ("_rounded", "_baseline") if name + s in namen)
        bild = Image.new("L", (1024, 1024), 0)
        ImageDraw.Draw(bild).text((256, 256), chr(c), fill=255, font=schrift)
        yield stelle, name, bild.crop(bild.getbbox())


def zeichnen(form, g):
    """(x, y, Deckung 0-15) in einem Feld g x g"""
    # gleiche Flaeche statt gleicher Hoehe: schmale und breite Formen wirken
    # gleich gross; hoechstens so gross wie das Feld
    k = min(g / max(form.size), 0.92 * g / (form.width * form.height) ** 0.5)
    b, h = max(1, round(form.width * k)), max(1, round(form.height * k))
    m = np.asarray(form.resize((b * UEBER, h * UEBER), Image.LANCZOS), np.float32) / 255
    m = m.reshape(h, UEBER, b, UEBER).mean((1, 3))
    return (g - b) // 2, (g - h) // 2, np.clip(np.rint(m * 15), 0, 15).astype(np.uint8)


def bauen(datei):
    tabellen, daten = {g: [] for g in GROESSEN}, bytearray()
    for stelle, _, form in formen(datei):
        for g in GROESSEN:
            x, y, m = zeichnen(form, (g * MASS + 2) // 4)
            tabellen[g].append((stelle, g, x, y, m.shape[1], m.shape[0], len(daten)))
            for zeile in m:
                for i in range(0, len(zeile), 2):
                    daten.append(int(zeile[i]) | (int(zeile[i + 1]) << 4 if i + 1 < len(zeile) else 0))
    kopf = 8 + 16 * len(tabellen)
    ab = kopf + sum(12 * len(t) for t in tabellen.values())
    aus, o = bytearray(b"GLAT" + struct.pack("<HH", len(tabellen), 0)), kopf
    for g, t in tabellen.items():
        aus += struct.pack("<BBBBHHII", g, g, g, 0, len(t), 0, o, 0)
        o += 12 * len(t)
    for t in tabellen.values():
        for c, vor, dx, dy, b, h, d in t:
            aus += struct.pack("<HBbbBBBI", c, vor, dx, dy, b, h, 0, ab + d)
    return bytes(aus + daten)


if __name__ == "__main__":
    if "--mass" in sys.argv:
        i = sys.argv.index("--mass")
        MASS = int(sys.argv[i + 1])
        del sys.argv[i:i + 2]
    d = bauen(sys.argv[1])
    c = zlib.compressobj(9, zlib.DEFLATED, -15, 9)
    z = c.compress(d) + c.flush()
    open(sys.argv[2], "wb").write(len(d).to_bytes(4, "little") + z)
    print(len(FORMEN), "Formen,", len(d), "Byte, gepackt", len(z) + 4)
    if len(sys.argv) > 3:
        spalten = 10
        liste = list(formen(sys.argv[1]))
        bogen = np.full((-(-len(liste) // spalten) * 44, spalten * 90), 235, np.uint8)
        for i, (_, _, form) in enumerate(liste):
            x0, y0 = i % spalten * 90 + 4, i // spalten * 44 + 5
            for g, dx in ((33, 0), (24, 37), (16, 65)):
                x, y, m = zeichnen(form, g)
                ziel = bogen[y0 + y:y0 + y + m.shape[0], x0 + dx + x:x0 + dx + x + m.shape[1]]
                ziel[:] = ziel - ziel / 15 * m * 0.9
        im = Image.fromarray(bogen)
        im.resize((im.width * 2, im.height * 2), Image.NEAREST).save(sys.argv[3])
