"""Umrisse der Systemschriften fuer das Rastern am Geraet (H4).

    python -I umrisse_bauen.py <Ordner mit den TTF> <Ziel.z>

Dieselben Schriften, Zeichen und Zeilenmasse wie `schrift_bauen.py` (Inter,
JetBrains Mono, SIL OFL 1.1, siehe kern/daten/schrift/LICENSE.txt), aber als
Kurven statt als Bildpunkte: `kern/src/umriss.rs` rechnet daraus jedes
Zeichen in der Groesse, die das Display braucht.

Aufbau (little-endian), davor u32 Laenge, das Ganze deflate-gepackt:
  "UMRI", u8 Schnitte, u8 Stile, u16 0
  je Stil 12 Byte: u8 Kennung, u8 Schnitt, u8 Zeilenhoehe, u8 Grundlinie,
      u8 Hoehe der Ziffer 0, u8 Zelle (Breite; 0 = proportional),
      u16 Groesse in 1/64 Punkt, u16 Vorschub aller Ziffern in 1/64 (0 = eigener), u16 0
  je Schnitt 12 Byte: u16 Zeichen, u16 Einheiten je Geviert, u32 Tabelle, u32 Daten
  Tabelle je Zeichen 8 Byte: u16 Codepunkt, u16 Vorschub (Einheiten), u32 Stelle ab Daten
  Daten je Zeichen: u8 Zuege; je Zug u8 Punkte, dann je Punkt dx, dy (ab dem
      vorigen; je 7 Bit und Folgebit, Zickzack; dx zusaetzlich mit Bit 0 = auf der Kurve)
"""
import struct
import sys
import zlib

from fontTools.pens.basePen import BasePen
from fontTools.ttLib import TTFont
from PIL import ImageFont

from schrift_bauen import SCHRIFTEN, SPERRE, ZIFFERN, bindestrich


# Rahmen und Bloecke der Textfenster (cp866), nur mit fester Breite
RAHMEN = set(range(0x2500, 0x25A1)) | {0x25CF, 0x25CB, 0x2219, 0x2713, 0x2717}


def zahl(v: int) -> bytes:
    aus = bytearray()
    while v > 127:
        aus.append(v & 127 | 128)
        v >>= 7
    aus.append(v)
    return bytes(aus)


def zickzack(v: int) -> int:
    return v << 1 if v >= 0 else (-v << 1) - 1


class Zuege(BasePen):
    """Sammelt quadratische Zuege als Punkte (x, y, auf der Kurve)."""

    def __init__(self, satz):
        super().__init__(satz)
        self.z = []

    def _moveTo(self, p):
        self.z.append([(p, True)])

    def _lineTo(self, p):
        self.z[-1].append((p, True))

    def _qCurveToOne(self, a, p):
        self.z[-1] += [(a, False), (p, True)]

    def _curveToOne(self, a, b, c):
        raise SystemExit("kubische Kurve in einer TrueType-Schrift")

    def _closePath(self):
        z = self.z[-1]
        if len(z) > 1 and z[0] == z[-1]:
            z.pop()


def bauen(ordner: str) -> bytes:
    schnitte, stile, zeichen = [], [], {}
    for kennung, name, groesse, satz, zelle in SCHRIFTEN:
        if name not in schnitte:
            schnitte.append(name)
            zeichen[name] = set()
        zeichen[name] |= set(satz)
        if zelle:
            zeichen[name] |= RAHMEN
        f = ImageFont.truetype(bindestrich(f"{ordner}/{name}.ttf"), groesse, layout_engine=ImageFont.Layout.BASIC)
        auf, ab = f.getmetrics()
        hoehe, grund = (zelle[1], round(zelle[1] * 13 / 16)) if zelle else (auf + ab, auf)
        box = f.getmask("0", "L").getbbox()
        tab = max(f.getlength(z) for z in "0123456789") if satz in (ZIFFERN, SPERRE) else 0
        stile.append(struct.pack("<BBBBBBHHH", kennung, schnitte.index(name), hoehe, grund, box[3] - box[1], zelle[0] if zelle else 0, round(groesse * 64), round(tab * 64), 0))
    koepfe, tabellen, daten = [], b"", bytearray()
    anfang = 8 + 12 * len(stile) + 12 * len(schnitte)
    for name in schnitte:
        t = TTFont(bindestrich(f"{ordner}/{name}.ttf"))
        satz, cmap, breiten = t.getGlyphSet(), t.getBestCmap(), t["hmtx"]
        tabelle, n = b"", 0
        for c in sorted(zeichen[name]):
            g = cmap.get(c)
            if g is None:
                continue
            stift = Zuege(satz)
            satz[g].draw(stift)
            tabelle += struct.pack("<HHI", c, breiten[g][0], len(daten))
            n += 1
            zuege = [z for z in stift.z if len(z) > 2]
            daten.append(len(zuege))
            x0 = y0 = 0
            for z in zuege:
                # Mittelpunkte zwischen zwei Kurvenpunkten ergeben sich von
                # selbst: weglassen
                kurz = []
                for i, ((x, y), an) in enumerate(z):
                    (ax, ay), a = z[i - 1]
                    (bx, by), b = z[(i + 1) % len(z)]
                    if an and not a and not b and abs(ax + bx - 2 * x) <= 1 and abs(ay + by - 2 * y) <= 1:
                        continue
                    kurz.append((round(x), round(y), an))
                if len(kurz) > 255:
                    raise SystemExit(f"{name} U+{c:04X}: {len(kurz)} Punkte")
                daten.append(len(kurz))
                for x, y, an in kurz:
                    daten += zahl(zickzack(x - x0) << 1 | an) + zahl(zickzack(y - y0))
                    x0, y0 = x, y
        koepfe.append((n, t["head"].unitsPerEm, anfang + len(tabellen)))
        tabellen += tabelle
        print(f"{name}: {n} Zeichen, Daten bis {len(daten)}")
    d0 = anfang + len(tabellen)
    aus = b"UMRI" + bytes([len(schnitte), len(stile), 0, 0]) + b"".join(stile)
    aus += b"".join(struct.pack("<HHII", n, em, o, d0) for n, em, o in koepfe)
    return aus + tabellen + bytes(daten)


if __name__ == "__main__":
    d = bauen(sys.argv[1])
    z = zlib.compressobj(9, zlib.DEFLATED, -15)
    p = struct.pack("<I", len(d)) + z.compress(d) + z.flush()
    open(sys.argv[2], "wb").write(p)
    print(f"{len(d)} Byte, gepackt {len(p)}")
