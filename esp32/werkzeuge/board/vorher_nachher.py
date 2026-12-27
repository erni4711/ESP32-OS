"""Vergleicht zwei Messungen des Hauptablaufs (Zeilen MESSUNG aus dem Log).

    python vorher_nachher.py <vorher> <nachher>

Gibt eine Tabelle für docs/nachweise/h3 aus: je Art der Bewegung Bilder,
ausgelassene Bilder, längste Arbeit an einem Bild und späteste Reaktion.
"""
import re
import sys

ARTEN = [
    ("auf", "Fenster öffnen"), ("zu", "Fenster schliessen"), ("ziehen", "Liste mit dem Finger rollen"),
    ("schwung", "Liste mit Schwung"), ("zurueck", "zurück an den Anfang"), ("titel", "Fenster am Titel ziehen"),
    ("tippen", "Tippen"),
]
ZEILE = re.compile(
    r"MESSUNG (.+?): [\d.]+ s, (\d+) Bilder, (\d+) ausgelassen, .*?Arbeit Mittel ([\d.]+) ms, max ([\d.]+) ms; "
    r"(\d+) Berührungen, zu sehen nach [\d.]+ \(max (\d+)\) Bildwechseln, (\d+) zu spät"
)
# Der letzte Punkt des Fingers bewirkt nichts mehr; das Nächste, was sich
# ändert, ist etwa der Sekundenzeiger: kein Mangel
OHNE_WIRKUNG = {"uhr titel", "radio ziehen", "radio schwung", "wlananalyse ziehen", "einstellungen style ziehen", "einstellungen storage titel"}


def lesen(datei):
    summe = {}
    for name, bilder, aus, mittel, laengste, _, reaktion, spaet in ZEILE.findall(open(datei, encoding="utf-8", errors="replace").read()):
        if name == "start":
            continue
        art = next((a for a, _ in ARTEN if name.split()[-1] == a), "sonst")
        s = summe.setdefault(art, [0, 0, 0.0, 0.0, 0, 0])
        s[0] += int(bilder)
        s[1] += int(aus)
        s[2] += int(bilder) * float(mittel)
        s[3] = max(s[3], float(laengste))
        if name not in OHNE_WIRKUNG:
            s[4] = max(s[4], int(reaktion))
            s[5] += int(spaet)
    return summe


def main():
    v, n = lesen(sys.argv[1]), lesen(sys.argv[2])
    print("| Bewegung | Bilder | ausgelassen | Arbeit je Bild, Mittel (ms) | längste (ms) | Reaktion höchstens (Bilder) | Reaktion zu spät |")
    print("|---|---|---|---|---|---|---|")
    leer = [0, 0, 0.0, 0.0, 0, 0]
    alle = [list(leer), list(leer)]
    zeilen = [*ARTEN, ("sonst", "Startmenü, Übersicht, Wischen, Spiele und Übriges")]
    for art, text in zeilen:
        a, b = v.get(art, leer), n.get(art, leer)
        if a[0] == b[0] == 0:
            continue
        for ziel, s in zip(alle, (a, b)):
            for i in (0, 1, 2, 5):
                ziel[i] += s[i]
            for i in (3, 4):
                ziel[i] = max(ziel[i], s[i])
        zeile(text, a, b)
    zeile("**Alles**", *alle)


def zeile(text, a, b):
    mittel = [s[2] / s[0] if s[0] else 0 for s in (a, b)]
    print(f"| {text} | {a[0]} → {b[0]} | {a[1]} → {b[1]} | {mittel[0]:.1f} → {mittel[1]:.1f} | {a[3]:.1f} → {b[3]:.1f} | {a[4]} → {b[4]} | {a[5]} → {b[5]} |")


if __name__ == "__main__":
    main()
