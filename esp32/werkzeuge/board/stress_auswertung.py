#!/usr/bin/env python3
"""Protokoll eines Stresstests auswerten (Ablauf: stress_ablauf.py).

    python stress_auswertung.py board_log.txt

Zeigt Laufzeit, Neustarts und Fehlermeldungen, die Bilder und den Speicher am
Ende jeder Runde (alles geschlossen). „Verlust je Runde“ ist die Steigung über
alle Runden ab der dritten: Vorher füllen sich noch Vorräte (Symbole, Glas).
Rückgabe 1, wenn etwas abstürzte, neu startete oder Speicher fehlt.
"""
import re
import sys

# So viel darf es je Runde schwanken, ohne als Leck zu gelten (KB)
ERLAUBT = {"intern": 0.3, "PSRAM": 3.0, "Pool": 8.0}


def steigung(v: list[int]) -> float:
    n = len(v)
    mx, my = (n - 1) / 2, sum(v) / n
    return sum((x - mx) * (y - my) for x, y in enumerate(v)) / sum((x - mx) ** 2 for x in range(n))


def main(pfad: str) -> int:
    text = open(pfad, encoding="utf-8", errors="replace").read().replace("\0", "")
    zeilen = text.splitlines()
    enden = [i for i, z in enumerate(zeilen) if "EXTREM: rundenende" in z]
    staende = []
    for i in enden:
        for z in zeilen[i : i + 400]:
            m = re.search(r"SPEICHER t=(\d+)s intern frei (\d+) KB .*?PSRAM frei (\d+) KB .*?Pool (\d+)/", z)
            if m:
                staende.append([int(x) for x in m.groups()])
                break
    abstuerze = len(re.findall(r"Guru Meditation|panicked at|abort\(\) was called|Task watchdog got", text))
    starts = len(re.findall(r"Desktop bereit", text))
    fehler = [z.strip()[:160] for z in zeilen if re.match(r"\s*E \(\d+\)", z)]
    zeit = [int(x) for x in re.findall(r"^[IWE] \((\d+)\)", text, re.M)]
    print(f"Laufzeit {max(zeit, default=0) / 60000:.1f} min, {len(enden)} Runden, {starts} Starts, {abstuerze} Abstürze, {len(fehler)} Fehlerzeilen")
    for z in sorted(set(re.sub(r"\(\d+\)", "()", f) for f in fehler))[:12]:
        print("  ", z)
    for m in re.finditer(r"MESSUNG stress: (.*)", text):
        print("Bilder:", m[1][:220])
    for s in staende:
        print(f"  t={s[0]:5} s  intern {s[1]:4} KB  PSRAM {s[2]:5} KB  Pool {s[3]:6} KB")
    schlecht = abstuerze > 0 or starts > 1 or len(staende) < 3
    if len(staende) >= 5:
        for i, (name, erlaubt) in enumerate(ERLAUBT.items(), 1):
            weg = -steigung([s[i] for s in staende[2:]])
            print(f"Verlust je Runde {name}: {weg:+.2f} KB (erlaubt {erlaubt})")
            schlecht |= weg > erlaubt
    print("NICHT BESTANDEN" if schlecht else "BESTANDEN")
    return int(schlecht)


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    sys.exit(main(sys.argv[1]))
