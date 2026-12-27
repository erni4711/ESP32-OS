"""Geglaettete Systemschriften (Z81) aus Inter und JetBrains Mono bauen.

    python -I schrift_bauen.py <Ordner mit den TTF> <Ziel.bin>

Inter: Copyright 2016 The Inter Project Authors, JetBrains Mono: Copyright
2020 The JetBrains Mono Project Authors, beide SIL Open Font License 1.1
(kern/daten/schrift/LICENSE.txt). Aus der variablen Inter 4.001 die Schnitte
Light 300, Regular 400, SemiBold 600 mit optischer Groesse 14 (Inter) und 32
(InterDisplay) festgelegt (fontTools instancer).

Aufbau der Datei (alles little-endian):
  "GLAT", u16 Schriften, u16 0
  je Schrift 16 Byte: u8 Kennung, u8 Zeilenhoehe, u8 Grundlinie, u8 0,
                      u16 Zeichen, u16 0, u32 Tabelle, u32 0
  Tabelle je Zeichen 12 Byte: u16 Codepunkt, u8 Vorschub, i8 dx, i8 dy,
                      u8 Breite, u8 Hoehe, u8 0, u32 Daten
  Daten: 4 Bit Deckung je Bildpunkt, zeilenweise, je Zeile auf Byte gerundet
"""
import io
import struct
import sys

from fontTools.ttLib import TTFont
from PIL import Image, ImageDraw, ImageFont

LATEIN = list(range(0x20, 0x7F)) + list(range(0xA0, 0x180))
WEST = list(range(0x20, 0x7F)) + list(range(0xA0, 0x100)) + [0x152, 0x153, 0x160, 0x161, 0x178, 0x17D, 0x17E]
MEHR = [0x192, 0x2C6, 0x2DA, 0x2DC, 0x2013, 0x2014, 0x2018, 0x2019, 0x201A, 0x201C, 0x201D, 0x201E, 0x2020, 0x2021, 0x2022, 0x2026, 0x2030, 0x2039, 0x203A, 0x20AC, 0x2116, 0x2122, 0x2190, 0x2191, 0x2192, 0x2193, 0x2212, 0x221A, 0x221E, 0x2248, 0x2260, 0x2264, 0x2265]
GRIECHISCH_KYRILLISCH = list(range(0x386, 0x3CF)) + list(range(0x400, 0x460))
ZIFFERN = [ord(c) for c in " 0123456789:.,-+%°/−"]
SPERRE = [ord(c) for c in "0123456789:-"]
KLEIN = list(range(0x20, 0x7F)) + [0xA0, 0xB0, 0xB1, 0xB7, 0xD7, 0xF7] + [ord(c) for c in "ÄÖÜäöüßéèàâêîôûçÉ–…"]

# Kennung, Datei, Groesse (px), Zeichen, feste Zelle (b, h) oder None
SCHRIFTEN = [
    # JetBrains Mono im Raster der alten Systemschrift: 8x16, 16x32 (groesser
    # zeichnet der Kern die Pixelschrift)
    (1, "JetBrainsMono-Regular", 40 / 3, LATEIN + MEHR + GRIECHISCH_KYRILLISCH, (8, 16)),
    (2, "JetBrainsMono-Regular", 80 / 3, WEST + MEHR, (16, 32)),
    # Inter, proportional
    (10, "Inter-Regular", 13, LATEIN + MEHR, None),
    (11, "Inter-SemiBold", 13, LATEIN + MEHR, None),
    (12, "Inter-Regular", 15, LATEIN + MEHR, None),
    (13, "Inter-SemiBold", 15, LATEIN + MEHR, None),
    (14, "Inter-SemiBold", 17, LATEIN + MEHR, None),
    (15, "InterDisplay-SemiBold", 24, WEST + MEHR, None),
    (16, "InterDisplay-Regular", 34, KLEIN, None),
    (17, "InterDisplay-Light", 56, ZIFFERN, None),
    (18, "InterDisplay-Light", 88, ZIFFERN, None),
    # Sperrbildschirm: Ziffern aus Glas
    (19, "InterDisplay-SemiBold", 132, SPERRE, None),
    # Kachel „Uhr“ auf dem Desktop
    (20, "InterDisplay-Light", 46, ZIFFERN, None),
    # Webseiten im Browser (dazu 10 bis 15)
    (21, "Inter-Regular", 18, LATEIN + MEHR, None),
    (22, "InterDisplay-Regular", 24, WEST + MEHR, None),
    (23, "InterDisplay-SemiBold", 34, WEST + MEHR, None),
]


def bindestrich(pfad):
    """Die Schnitte tragen Ziffern gleicher Breite (`tnum`), und damit kam auch
    der Bindestrich so breit wie eine Ziffer: "SD - Karte". Im Text gehoert der
    gewoehnliche hin."""
    t = TTFont(pfad)
    if "hyphen.tf" not in t.getGlyphOrder():
        return io.BytesIO(open(pfad, "rb").read())
    for tafel in t["cmap"].tables:
        if tafel.cmap.get(0x2D) == "hyphen.tf":
            tafel.cmap[0x2D] = "hyphen"
    b = io.BytesIO()
    t.save(b)
    b.seek(0)
    return b


def bauen(ordner):
    tabellen, daten = [], bytearray()
    for kennung, name, groesse, zeichen, zelle in SCHRIFTEN:
        f = ImageFont.truetype(bindestrich(f"{ordner}/{name}.ttf"), groesse, layout_engine=ImageFont.Layout.BASIC)
        auf, ab = f.getmetrics()
        if zelle:
            hoehe = zelle[1]
            # so tief, dass oben die Umlautpunkte und unten die Unterlaengen
            # in die Zelle passen
            grund = round(hoehe * 13 / 16)
        else:
            hoehe, grund = auf + ab, auf
        fehlt = f.getmask("\uffff").getbbox(), bytes(f.getmask("\uffff"))
        t = []
        # reine Ziffernschriften: alle Ziffern gleich breit (die Uhr springt
        # sonst bei jedem Wechsel)
        tab = max(round(f.getlength(z)) for z in "0123456789") if zeichen in (ZIFFERN, SPERRE) else None
        for c in sorted(set(zeichen)):
            ch = chr(c)
            m = f.getmask(ch, "L")
            if c not in (0x20, 0xA0) and (m.getbbox(), bytes(m)) == fehlt:
                continue  # nicht in der Schrift: alte Systemschrift
            vor = zelle[0] if zelle else round(f.getlength(ch))
            mitte = 0
            if tab and ch.isdigit():
                mitte, vor = (tab - vor) // 2, tab
            b = 4 * groesse + 16
            bild = Image.new("L", (int(b), int(b)), 0)
            ox, oy = int(groesse), int(groesse * 2)
            ImageDraw.Draw(bild).text((ox, oy), ch, fill=255, font=f, anchor="ls")
            box = bild.getbbox()
            if box is None:
                t.append((c, vor, 0, 0, 0, 0, 0))
                continue
            dx, dy = box[0] - ox + mitte, box[1] - oy + grund
            if zelle:
                # mittig in der Zelle, falls das Zeichen nicht 0,6 em breit ist
                dx += round((zelle[0] - f.getlength(ch)) / 2) if abs(f.getlength(ch) - zelle[0]) > 0.6 else 0
            g = bild.crop(box)
            if zelle:
                # ueber die Zelle hinaus abschneiden (Akzente hoher Zeichen)
                x0, y0 = max(0, -dx), max(0, -dy)
                x1, y1 = min(g.width, zelle[0] - dx), min(g.height, zelle[1] - dy)
                g = g.crop((x0, y0, x1, y1))
                dx, dy = dx + x0, dy + y0
            t.append((c, vor, dx, dy, g.width, g.height, len(daten)))
            px = g.load()
            for y in range(g.height):
                for x in range(0, g.width, 2):
                    a = (px[x, y] + 8) // 17
                    e = (px[x + 1, y] + 8) // 17 if x + 1 < g.width else 0
                    daten.append(a | e << 4)
        tabellen.append((kennung, hoehe, grund, t))
    kopf = 8 + 16 * len(tabellen)
    ab = kopf + sum(12 * len(t[3]) for t in tabellen)
    aus = bytearray(b"GLAT" + struct.pack("<HH", len(tabellen), 0))
    o = kopf
    for kennung, hoehe, grund, t in tabellen:
        aus += struct.pack("<BBBBHHII", kennung, hoehe, grund, 0, len(t), 0, o, 0)
        o += 12 * len(t)
    for kennung, hoehe, grund, t in tabellen:
        for c, vor, dx, dy, b, h, d in t:
            aus += struct.pack("<HBbbBBBI", c, vor, dx, dy, b, h, 0, ab + d)
        print(f"Schrift {kennung}: {len(t)} Zeichen, Zeile {hoehe}, Grundlinie {grund}")
    return bytes(aus + daten)


if __name__ == "__main__":
    d = bauen(sys.argv[1])
    open(sys.argv[2], "wb").write(d)
    print(len(d), "Byte")
