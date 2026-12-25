"""Test-MP3 mit Titel, Interpret, Album und grossem Cover (Z137).

Ton aus `test_mp3.py`, das Cover ist selbst gezeichnet (Berge im Abendlicht,
1000 × 1000 JPEG). Für den Board-Nachweis (`presse_lauf.ps1 -Szenen cover`);
die Datei bleibt lokal.

Aufruf: python test_cover.py <ziel.mp3>
"""

import io
import math
import sys
import tempfile
from pathlib import Path

from PIL import Image, ImageDraw

sys.path.insert(0, str(Path(__file__).parent))
import test_mp3  # noqa: E402


def cover(n=1000):
    b = Image.new("RGB", (n, n))
    z = ImageDraw.Draw(b)
    oben, unten = (38, 28, 92), (255, 150, 96)
    for y in range(n):
        t = min(1.0, y / (0.7 * n))
        z.line([(0, y), (n, y)], fill=tuple(round(a + (e - a) * t) for a, e in zip(oben, unten)))
    z.ellipse([n * 0.56, n * 0.30, n * 0.80, n * 0.54], fill=(255, 226, 160))
    for tiefe, farbe, hoehe in ((0.62, (150, 74, 118), 0.10), (0.74, (92, 46, 104), 0.08), (0.87, (44, 26, 72), 0.05)):
        kante = [(x, n * (tiefe - hoehe * (math.sin(x / n * 7 + tiefe * 20) + 0.4 * math.sin(x / n * 19 + tiefe * 7)))) for x in range(0, n + 1, 4)]
        z.polygon([*kante, (n, n), (0, n)], fill=farbe)
    aus = io.BytesIO()
    b.save(aus, "JPEG", quality=85)
    return aus.getvalue()


def rahmen(name, inhalt):
    return name.encode() + len(inhalt).to_bytes(4, "big") + b"\0\0" + inhalt


def main():
    ziel = Path(sys.argv[1])
    with tempfile.TemporaryDirectory() as t:
        ton = Path(t) / "ton.mp3"
        test_mp3.datei(ton, 44_100, 32, 16.0, [0, 1, 2, 1], gain=196)
        daten = ton.read_bytes()
    bild = cover()
    kopf = b"".join((
        rahmen("TIT2", b"\1" + "Evening Light".encode("utf-16")),
        rahmen("TPE1", b"\0The Test Orchestra"),
        rahmen("TALB", b"\0First Tones"),
        rahmen("APIC", b"\0image/jpeg\0\x03\0" + bild),
    ))
    laenge = bytes(len(kopf) >> s & 0x7F for s in (21, 14, 7, 0))
    ziel.write_bytes(b"ID3\x03\0\0" + laenge + kopf + daten)
    print(f"{ziel}: Cover {len(bild)} Byte, zusammen {ziel.stat().st_size} Byte")


if __name__ == "__main__":
    main()
