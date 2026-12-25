"""Z61: „Dateien über WLAN“ am Board vom PC aus prüfen (nur lesen).

Läuft neben `presse_lauf.ps1 -Szenen dateiserver` (Testbuild mit festem
Schlüssel). Wartet, bis der Server antwortet, liest die Ordnerseite der
SD-Karte, lädt die erste Datei bis 4 MB zweimal herunter (gleicher Inhalt,
Geschwindigkeit) und prüft die Abweisungen (falscher Schlüssel, „..“).
Schreibt nichts auf die Karte. Namen von Dateien werden nicht ausgegeben.

    python -I dateiserver_pruefen.py 192.168.1.161[,192.168.1.142] [Wartezeit_s]
"""

import hashlib
import re
import sys
import time
import urllib.error
import urllib.request

SCHLUESSEL = "esp32test"


def holen(url, zeit=20):
    try:
        with urllib.request.urlopen(url, timeout=zeit) as r:
            return r.status, r.read()
    except urllib.error.HTTPError as e:
        return e.code, b""


def main():
    ips = sys.argv[1].split(",")
    warten = int(sys.argv[2]) if len(sys.argv) > 2 else 900
    beginn = time.time()
    gefunden = None
    while gefunden is None:
        for ip in ips:
            try:
                st, seite = holen(f"http://{ip}:8080/{SCHLUESSEL}/", 5)
                gefunden = ip
                break
            except OSError:
                pass
        if gefunden is None:
            if time.time() - beginn > warten:
                print("FEHLER: Server antwortet nicht")
                return 1
            time.sleep(3)
    ip = gefunden
    basis = f"http://{ip}:8080/{SCHLUESSEL}/"
    print(f"Server da nach {time.time() - beginn:.0f} s, Ordnerseite HTTP {st}, {len(seite)} B")
    text = seite.decode("utf-8", "replace")
    ordner = re.findall(r'href="\?d=([^"]+)"', text)
    dateien = re.findall(r'href="f\?p=([^"]+)"[^<]*</a><span class=g>([0-9.]+) (B|KB|MB)', text)
    print(f"Einträge: {len(ordner)} Ordner, {len(dateien)} Dateien")
    ok = st == 200
    # erste Datei bis 4 MB, sonst in den ersten Ordnern suchen
    kandidaten = [(p, float(g) * {"B": 1, "KB": 1024, "MB": 1048576}[e]) for p, g, e in dateien]
    for o in ordner[:5]:
        if any(g <= 4 << 20 for _, g in kandidaten):
            break
        st2, s2 = holen(basis + "?d=" + o)
        for p, g, e in re.findall(r'href="f\?p=([^"]+)"[^<]*</a><span class=g>([0-9.]+) (B|KB|MB)', s2.decode("utf-8", "replace")):
            kandidaten.append((p, float(g) * {"B": 1, "KB": 1024, "MB": 1048576}[e]))
    kandidaten = [k for k in kandidaten if 0 < k[1] <= 4 << 20]
    if kandidaten:
        p, _ = max(kandidaten, key=lambda k: k[1])
        hashes = []
        for i in range(2):
            t0 = time.time()
            st3, d = holen(basis + "f?p=" + p, 120)
            dt = time.time() - t0
            hashes.append(hashlib.sha256(d).hexdigest())
            print(f"Herunterladen {i + 1}: HTTP {st3}, {len(d)} B in {dt:.1f} s = {len(d) / 1024 / max(dt, 0.001):.0f} KB/s")
            ok &= st3 == 200 and len(d) > 0
        print("Zweimal gleicher Inhalt:", hashes[0] == hashes[1])
        ok &= hashes[0] == hashes[1]
    else:
        print("Keine Datei bis 4 MB gefunden (nur Ordnerseite geprüft)")
    for pfad, soll in [("/falsch/", 403), ("/", 403), (f"/{SCHLUESSEL}/?d=..", 400), (f"/{SCHLUESSEL}/f?p=../sys/settings/esp32os.ini", 400)]:
        st4, _ = holen(f"http://{ip}:8080{pfad}")
        print(f"{pfad} -> {st4} (soll {soll})")
        ok &= st4 == soll
    print("ERGEBNIS:", "OK" if ok else "FEHLER")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
