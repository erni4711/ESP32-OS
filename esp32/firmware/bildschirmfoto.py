"""Empfängt Bildschirmfotos vom Board (Firmware mit `KONSOLE_BILDER=…`
gebaut, siehe src/foto.rs) und speichert sie als PNG (quer, 1280×720).
Alle anderen Logzeilen werden ausgegeben.

    python esp32/firmware/bildschirmfoto.py SEKUNDEN ZIELORDNER [PORT] [--reset] [--name praefix]

Braucht pyserial und Pillow.
"""
import os
import sys
import time

import serial
from PIL import Image

sys.stdout.reconfigure(encoding="utf-8", errors="replace")

args = [a for a in sys.argv[1:] if not a.startswith("--")]
secs = float(args[0])
ziel = args[1]
port = args[2] if len(args) > 2 else "COM3"
name = "bild"
if "--name" in sys.argv:
    name = sys.argv[sys.argv.index("--name") + 1]
    if name in args:
        args.remove(name)
os.makedirs(ziel, exist_ok=True)


def empfangen(s, w, h, baud, gedreht, nr):
    s.baudrate = baud
    n = w * h * 2
    buf = b""
    ende = time.time() + 60
    # Kopf suchen.
    while b"BILDDATA" not in buf and time.time() < ende:
        buf += s.read(4096)
        buf = buf[-(64 + n):]
    if b"BILDDATA" not in buf:
        print(f"BILD {nr}: kein Kopf empfangen")
        s.baudrate = 115200
        return
    buf = buf[buf.index(b"BILDDATA") + 8:]
    while len(buf) < n + 4 and time.time() < ende:
        buf += s.read(65536)
    s.baudrate = 115200
    if len(buf) < n + 4:
        print(f"BILD {nr}: nur {len(buf)} von {n + 4} Bytes")
        return
    px, summe = buf[:n], int.from_bytes(buf[n:n + 4], "little")
    if sum(px) & 0xFFFFFFFF != summe:
        print(f"BILD {nr}: Prüfsumme falsch")
        return
    # RGB565 → RGB888, je Byte über Tafeln: Punkt für Punkt gerechnet dauerte
    # es Sekunden, und der Kopf des nächsten Fotos ging verloren.
    tief, hoch = px[0::2], px[1::2]
    r = hoch.translate(bytes((v & 0xF8) | v >> 5 for v in range(256)))
    b = tief.translate(bytes((v << 3 & 0xF8) | (v >> 2 & 7) for v in range(256)))
    g_hoch = hoch.translate(bytes((v & 7) << 5 | (v & 7) >> 1 for v in range(256)))
    g_tief = tief.translate(bytes((v >> 5) << 2 for v in range(256)))
    g = (int.from_bytes(g_hoch, "little") | int.from_bytes(g_tief, "little")).to_bytes(w * h, "little")
    img = Image.merge("RGB", [Image.frombytes("L", (w, h), k) for k in (r, g, b)])
    # Das Panel zeigt das Querbild 90° (gedreht: 270°) gegen den Uhrzeigersinn.
    img = img.transpose(Image.Transpose.ROTATE_90 if gedreht else Image.Transpose.ROTATE_270)
    pfad = os.path.join(ziel, f"{name}_{nr}.png")
    # gleiche Nummer nach einem Neustart (Spielwechsel): nicht überschreiben
    k = 1
    while os.path.exists(pfad):
        pfad = os.path.join(ziel, f"{name}_{nr}_{k}.png")
        k += 1
    img.save(pfad)
    print(f"BILD {nr} gespeichert: {pfad}")


def oeffnen(bis):
    """Port öffnen; nach einem Neustart des Boards (Spielwechsel) meldet sich
    die USB-Schnittstelle neu an – so lange erneut versuchen."""
    while True:
        try:
            return serial.Serial(port, 115200, timeout=0.2)
        except (serial.SerialException, OSError):
            if time.time() > bis:
                return None
            time.sleep(0.5)


end = time.time() + secs
s = oeffnen(end)
if s is not None and "--reset" in sys.argv:
    s.dtr = False
    s.rts = True
    time.sleep(0.1)
    s.rts = False
buf = b""
while s is not None and time.time() < end:
    try:
        # nur nehmen, was da ist: Auf 4096 Bytes zu warten kostet bis 200 ms,
        # so lange lässt das Board zwischen Kopf und Daten nicht viel übrig.
        buf += s.read(max(1, min(4096, s.in_waiting)))
        *lines, buf = buf.split(b"\n")
        for line in lines:
            t = line.decode("utf-8", errors="replace").rstrip("\r")
            print(t, flush=True)
            if ": BILD " in t and "gesendet" not in t:
                teile = t.split(": BILD ")[1].split()
                nr, w, h, baud, gedreht = int(teile[0]), int(teile[1]), int(teile[2]), int(teile[3]), teile[4] == "1"
                empfangen(s, w, h, baud, gedreht, nr)
                buf = b""
    except (serial.SerialException, OSError) as e:
        print(f"SERIELL GETRENNT {time.strftime('%H:%M:%S')}: {e}", flush=True)
        try:
            s.close()
        except Exception:
            pass
        buf = b""
        s = oeffnen(end)
        if s is not None:
            print(f"SERIELL WIEDER VERBUNDEN {time.strftime('%H:%M:%S')}", flush=True)
if s is not None:
    s.close()
