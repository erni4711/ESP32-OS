#!/usr/bin/env python3
"""Packt die Bild- und Schriftdaten der Firmware ohne Verlust so klein wie möglich.

Aufruf im Ordner esp32:  python werkzeuge/daten_packen.py [Datei ...]
Ohne Dateien: alle daten/**/*.z und daten/*.png der Crates.

Die Erzeuger der Daten packen mit zlib; 7-Zip sucht länger und findet
kürzere Fassungen desselben Deflate-Stroms, LZMA packt Grosses noch kleiner.
Nach dem Neuerzeugen von Daten also einmal aufrufen. Geschrieben wird nur, was
kleiner ist und Byte für Byte dasselbe ergibt.

  .z    vier Byte Länge (little endian), dann Deflate ohne Kopf; mit dem
        obersten Bit der Länge ein Byte (pb * 5 + lp) * 9 + lc, dann LZMA
        (kern/src/dicht.rs; `NUR_DEFLATE` liest kern/src/packen.rs)
  .png  Bildpunkte bleiben, je Zeile der Filter, der am kleinsten packt
"""
import glob
import lzma
import os
import struct
import subprocess
import sys
import tempfile
import zipfile
import zlib

SIEBENZIP = os.environ.get("SIEBENZIP", "C:/Program Files/7-Zip/7z.exe" if os.name == "nt" else "7z")


def deflate(roh: bytes, ordner: str) -> bytes:
    """Kleinster Deflate-Strom für `roh`."""
    ein, aus = os.path.join(ordner, "roh.bin"), os.path.join(ordner, "aus.zip")
    with open(ein, "wb") as f:
        f.write(roh)
    kandidaten = []
    for wort in ("258", "128", "64"):
        if os.path.exists(aus):
            os.remove(aus)
        subprocess.run([SIEBENZIP, "a", "-tzip", "-mm=Deflate", "-mx=9", "-mfb=" + wort, "-mpass=15", aus, ein], stdout=subprocess.DEVNULL, check=True)
        with zipfile.ZipFile(aus) as z:
            i = z.infolist()[0]
        if i.compress_type != zipfile.ZIP_DEFLATED:
            continue
        with open(aus, "rb") as f:
            f.seek(i.header_offset + 26)
            name, extra = struct.unpack("<HH", f.read(4))
            f.seek(name + extra, os.SEEK_CUR)
            d = f.read(i.compress_size)
        assert zlib.decompress(d, -15) == roh
        kandidaten.append(d)
    return min(kandidaten, key=len) if kandidaten else zlib.compress(roh, 9)[2:-4]


NUR_DEFLATE = ("shkvorka.z",)
LZMA = 1 << 31


def filter_lzma(lc: int, lp: int, pb: int, wort: int) -> list:
    return [{"id": lzma.FILTER_LZMA1, "dict_size": 1 << 20, "lc": lc, "lp": lp, "pb": pb, "mode": lzma.MODE_NORMAL, "nice_len": wort, "mf": lzma.MF_BT4, "depth": 1000}]


def mit_lzma(roh: bytes) -> bytes:
    """Kleinster LZMA-Strom für `roh`, davor das Byte mit lc, lp und pb."""
    bester = b""
    for lc in range(5):
        for lp in range(5 - lc):
            for pb in range(3):
                for wort in (32, 64, 273):
                    d = lzma.compress(roh, lzma.FORMAT_RAW, filters=filter_lzma(lc, lp, pb, wort))
                    if not bester or len(d) + 1 < len(bester):
                        assert lzma.decompress(d, lzma.FORMAT_RAW, filters=filter_lzma(lc, lp, pb, wort)) == roh
                        bester = bytes([(pb * 5 + lp) * 9 + lc]) + d
    return bester


def auspacken(d: bytes) -> bytes:
    n = struct.unpack("<I", d[:4])[0]
    if n & LZMA:
        roh = lzma.decompress(d[5:], lzma.FORMAT_RAW, filters=filter_lzma(d[4] % 9, d[4] // 9 % 5, d[4] // 45, 64))
    else:
        roh = zlib.decompress(d[4:], -15)
    assert len(roh) == n & ~LZMA
    return roh


def voraussage(f: int, links: int, oben: int, schraeg: int) -> int:
    if f == 0:
        return 0
    if f == 1:
        return links
    if f == 2:
        return oben
    if f == 3:
        return (links + oben) // 2
    p = links + oben - schraeg
    a, b, c = abs(p - links), abs(p - oben), abs(p - schraeg)
    return links if a <= b and a <= c else oben if b <= c else schraeg


def ungefiltert(roh: bytes, hoehe: int, zeile: int, bpp: int) -> list:
    davor, zeilen = bytes(zeile), []
    for y in range(hoehe):
        f = roh[y * (zeile + 1)]
        z = bytearray(roh[y * (zeile + 1) + 1 : (y + 1) * (zeile + 1)])
        for i in range(zeile):
            links, schraeg = (z[i - bpp], davor[i - bpp]) if i >= bpp else (0, 0)
            z[i] = (z[i] + voraussage(f, links, davor[i], schraeg)) & 255
        davor = bytes(z)
        zeilen.append(davor)
    return zeilen


def gefiltert(f: int, z: bytes, davor: bytes, bpp: int) -> bytes:
    aus = bytearray([f])
    for i, w in enumerate(z):
        links, schraeg = (z[i - bpp], davor[i - bpp]) if i >= bpp else (0, 0)
        aus.append((w - voraussage(f, links, davor[i], schraeg)) & 255)
    return bytes(aus)


def png(alt: bytes, ordner: str) -> bytes:
    teile, i = [], 8
    while i < len(alt):
        n = struct.unpack(">I", alt[i : i + 4])[0]
        teile.append((alt[i + 4 : i + 8], alt[i + 8 : i + 8 + n]))
        i += 12 + n
    breite, hoehe, tiefe, art, _, _, verschraenkt = struct.unpack(">IIBBBBB", teile[0][1])
    if tiefe != 8 or verschraenkt:
        return alt
    bpp = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}[art]
    roh = zlib.decompress(b"".join(d for t, d in teile if t == b"IDAT"))
    zeilen = ungefiltert(roh, hoehe, breite * bpp, bpp)
    davor = [bytes(breite * bpp)] + zeilen[:-1]
    je = [[gefiltert(f, z, o, bpp) for f in range(5)] for z, o in zip(zeilen, davor)]
    fassungen = [roh] + [b"".join(z[f] for z in je) for f in range(5)]
    fassungen.append(b"".join(min(z, key=lambda r: sum(min(q, 256 - q) for q in r[1:])) for z in je))
    gepackt, roh = min(((deflate(r, ordner), r) for r in fassungen), key=lambda p: len(p[0]))

    def teil(t: bytes, d: bytes) -> bytes:
        return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d))

    strom = b"\x78\xda" + gepackt + struct.pack(">I", zlib.adler32(roh))
    neu = alt[:8] + teil(*teile[0]) + b"".join(teil(t, d) for t, d in teile if t in (b"PLTE", b"tRNS")) + teil(b"IDAT", strom) + teil(b"IEND", b"")
    assert ungefiltert(zlib.decompress(strom), hoehe, breite * bpp, bpp) == zeilen
    return neu


def main() -> None:
    dateien = sys.argv[1:] or sorted(glob.glob("*/daten/**/*.z", recursive=True) + glob.glob("*/daten/*.png"))
    vorher = nachher = 0
    with tempfile.TemporaryDirectory() as ordner:
        for name in dateien:
            with open(name, "rb") as f:
                alt = f.read()
            if name.endswith(".png"):
                neu = png(alt, ordner)
            else:
                roh = auspacken(alt)
                neu = struct.pack("<I", len(roh)) + deflate(roh, ordner)
                if os.path.basename(name) not in NUR_DEFLATE:
                    neu = min(neu, struct.pack("<I", len(roh) | LZMA) + mit_lzma(roh), key=len)
            vorher += len(alt)
            nachher += min(len(alt), len(neu))
            if len(neu) < len(alt):
                with open(name, "wb") as f:
                    f.write(neu)
                print(f"{name}: {len(alt)} -> {len(neu)}")
    print(f"zusammen {vorher} -> {nachher} Byte ({vorher - nachher} weniger)")


if __name__ == "__main__":
    main()
