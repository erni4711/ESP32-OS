"""Z77: Board zu zufaelligen Zeiten hart zuruecksetzen, waehrend es speichert.

    python -I reset_lauf.py <COM-Port> <Anzahl> [Saat]

Nur mit einer Testfirmware `ESP32OS_SCHREIBLAST=1` und nach einer Sicherung
der Partition `daten` (espflash read-flash). Prueft bei jedem Start: Die
Ersteinrichtung bleibt erledigt, der gespeicherte Zaehler ist lesbar und
laeuft nie zurueck. Jeder dritte Reset kommt schon waehrend des Starts
(Nachholen, Heilen, Freigeben). Danach die Partition mit fat_lesen.py pruefen.
"""
import random
import re
import sys
import time

import serial


def main():
    port, anzahl = sys.argv[1], int(sys.argv[2])
    random.seed(int(sys.argv[3]) if len(sys.argv) > 3 else 1)
    s = serial.Serial(port, 115200, timeout=0.05)
    letzter, nachgeholt, ergaenzt, fehler, ohne, frueh, frei = -1, 0, 0, [], 0, 0, 0
    for i in range(anzahl):
        # Windows uebertraegt RTS erst mit dem naechsten Setzen von DTR
        s.rts = True
        s.dtr = False
        time.sleep(0.1)
        s.reset_input_buffer()
        s.rts = False
        s.dtr = False
        t, dauer, b, ab = time.time(), random.uniform(0.3, 2.5), b"", None
        # Reset schon beim Start: das Journal ist nach etwa 1,8 s dran
        start_reset = i % 3 == 2 and i + 1 < anzahl
        ende = random.uniform(1.2, 2.1) if start_reset else 15
        # sonst zaehlt die Zeit ab der ersten Zeile der Schreiblast
        while time.time() - t < ende:
            b += s.read(4096)
            if ab is None and b"Schreiblast: Stand" in b:
                ab = time.time()
            if ab is not None and time.time() - ab > dauer:
                break
        text = b.decode("utf-8", "replace")
        m = re.search(r"Schreiblast: Stand (None|Some\((\d+)\)), Einrichtung (\w+)", text)
        for n, alt in re.findall(r"Journal: (\d+) unterbrochene Schreibvorg\S+ nachgeholt, (\d+) veraltet", text):
            nachgeholt += int(n)
            if alt != "0":
                fehler.append((i, "Satz faelschlich veraltet"))
        ergaenzt += len(re.findall(r"war besch\S+digt", text))
        frei += sum(int(n) for n in re.findall(r"(\d+) verlorene Cluster freigegeben: true", text))
        if re.search(r"panic|Guru|freigegeben: false|Kopie geholt: false|ohne Schutz", text):
            fehler.append((i, "Fehlermeldung", text[-300:]))
        if start_reset and not m:
            frueh += 1
            continue
        if not m:
            ohne += 1
            fehler.append((i, "keine Meldung", text[-200:]))
            continue
        stand = int(m[2]) if m[2] else None
        if m[3] != "true":
            fehler.append((i, "Einstellungen weg"))
        if stand is None and letzter > 0 or stand is not None and stand < letzter:
            fehler.append((i, f"Zaehler {stand} nach {letzter}"))
        # was als gespeichert gemeldet wurde, muss beim naechsten Mal da sein
        gemeldet = [int(n) for n in re.findall(r"Schreiblast: (\d+) true", text)]
        letzter = max([letzter, stand or 0] + gemeldet)
        if re.search(r"Schreiblast: \d+ false", text):
            fehler.append((i, "Speichern schlug fehl"))
    print(f"{anzahl} Resets: Zaehler {letzter}, Journal nachgeholt {nachgeholt}, FAT ergaenzt {ergaenzt}, Cluster freigegeben {frei}, Resets beim Start {frueh}, ohne Meldung {ohne}, Fehler {len(fehler)}")
    for f in fehler[:10]:
        print("  ", *f)


main()
