"""Liest die Zeilen `SPIEL …` eines Messlaufs der Spiele (Bau mit
`ESP32OS_SPIELMESS`, siehe `konsole/src/messlauf.rs`) aus einem Board-Log und
druckt je Spiel, Szene und Takt eine Tabellenzeile (Markdown). Zweites Log:
Vergleich darunter.

    python spiel_auswertung.py <Log> [<Log nachher>]
"""
import re
import sys

MUSTER = re.compile(
    r"SPIEL (\w+) ([\d.]+) s: Szene (\d+x\d+), jeder (\d+)\. von ([\d.]+) Hz, (\d+) Bilder, (\d+) ausgelassen, "
    r"Abstand max (\d+), Arbeit Mittel ([\d.]+) ms, max ([\d.]+) ms; "
    r"Rechnen ([\d.]+), Vorbereiten ([\d.]+), Szene ([\d.]+), Anzeigen ([\d.]+), PPA ([\d.]+)"
)
AUFFAELLIG = re.compile(r"PANIK|Guru Meditation|HÄNGT|Stufe \d+: Szene|SPIELMESS|nicht verstanden|Spielstand \S+ gesichert")


def auswerten(pfad: str) -> None:
    zeilen: dict[tuple, list[tuple]] = {}
    auffaellig: list[str] = []
    with open(pfad, encoding="utf-8", errors="replace") as f:
        for z in f:
            if m := MUSTER.search(z):
                spiel, s, szene, teiler, *rest = m.groups()
                zeilen.setdefault((spiel, szene, int(teiler)), []).append((float(s), *map(float, rest)))
            elif AUFFAELLIG.search(z):
                auffaellig.append(z.strip())
    print(f"## {pfad}\n")
    print("| Spiel | Szene | Takt | Sekunden | Bilder/s | ausgelassen | Abstand max | Arbeit Mittel | max | Frist | Rechnen | Vorbereiten | Szene | Anzeigen | PPA |")
    print("|---" * 15 + "|")
    for (spiel, szene, teiler), w in zeilen.items():
        dauer, bilder = sum(x[0] for x in w), sum(x[2] for x in w)
        # (Mittelwerte nach der Zahl der Bilder gewichtet)
        mittel = lambda i: sum(x[i] * x[2] for x in w) / max(bilder, 1)
        hz = mittel(1)
        teile = " | ".join(f"{mittel(i):.1f}" for i in range(7, 12))
        print(
            f"| {spiel} | {szene} | 1/{teiler} | {dauer:.0f} | {bilder / max(dauer, 0.1):.1f} | {sum(x[3] for x in w):.0f} | {max(x[4] for x in w):.0f} "
            f"| {mittel(5):.1f} | {max(x[6] for x in w):.1f} | {1000 * teiler / max(hz, 1):.1f} | {teile} |"
        )
    if not zeilen:
        print("\n(keine Zeile „SPIEL …“ gefunden)")
    if auffaellig:
        print("\nAusserdem im Log:")
        for z in auffaellig[:60]:
            print(f"- {z}")
    print()


if __name__ == "__main__":
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    for p in sys.argv[1:3]:
        auswerten(p)
