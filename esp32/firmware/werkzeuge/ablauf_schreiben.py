"""Legt einen Autopilot-Ablauf ins Flash eines Boards (die letzten 64 KB von
esp32os_b), für einen Build mit `ESP32OS_AUTOPILOT_FLASH=1`. So reicht ein
Build für viele Abläufe.

    python esp32/firmware/werkzeuge/ablauf_schreiben.py waveshare|guition PORT ablauf.txt

Das Board bleibt danach angehalten, bis es jemand zurücksetzt (etwa
bildschirmfoto.py --reset).
"""
import os
import subprocess
import sys
import tempfile
import zlib

ENDE_B = {"waveshare": 0x610000 + 0x5F0000, "guition": 0x5F0000 + 0x5D0000}

board, port, ablauf = sys.argv[1:4]
roh = open(ablauf, "rb").read()
packer = zlib.compressobj(9, zlib.DEFLATED, -15)
daten = packer.compress(roh) + packer.flush()
block = b"ABLF" + len(roh).to_bytes(4, "little") + len(daten).to_bytes(4, "little") + daten
if len(block) > 0x10000:
    sys.exit(f"Ablauf zu lang: gepackt {len(daten)} Byte")
with tempfile.TemporaryDirectory() as ordner:
    datei = os.path.join(ordner, "ablauf.bin")
    open(datei, "wb").write(block.ljust(-(-len(block) // 4096) * 4096, b"\xff"))
    befehl = ["espflash", "write-bin", "--port", port, "--baud", "921600", "--non-interactive", "--after", "no-reset", hex(ENDE_B[board] - 0x10000), datei]
    sys.exit(subprocess.run(befehl).returncode)
