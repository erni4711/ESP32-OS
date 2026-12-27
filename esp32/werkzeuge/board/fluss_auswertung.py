"""Liest die Zeilen `MESSUNG …` aus einem Board-Log und druckt je Ablauf eine
Tabellenzeile (Markdown), am Ende die Summe. Zweites Log: Vergleich.

    python fluss_auswertung.py <Log> [<Log nachher>]
"""
import re
import sys

MUSTER = re.compile(
    r"MESSUNG (.*?): ([\d.]+) s, (\d+) Bilder, (\d+) ausgelassen, längster Abstand (\d+) Bildwechsel, Arbeit Mittel ([\d.]+) ms, "
    r"max ([\d.]+) ms; (\d+) Berührungen, zu sehen nach ([\d.]+) \(max (\d+)\) Bildwechseln, (\d+) zu spät(?:, (\d+) gebremst)?"
)


def lesen(pfad: str) -> dict[str, tuple]:
    aus = {}
    with open(pfad, encoding="utf-8", errors="replace") as f:
        for z in f:
            m = MUSTER.search(z)
            if m and m[1].strip():
                aus[m[1].strip()] = tuple(float(x or 0) for x in m.groups()[1:])
    return aus


def zelle(w: tuple | None) -> str:
    if w is None:
        return "– | – | – | – | – | –"
    _, bilder, aus, abstand, _, amax, n, _, rmax, spaet, gebremst = w
    return f"{bilder:.0f} | {aus:.0f} | {abstand:.0f} | {amax:.1f} | " + (f"{rmax:.0f} ({spaet:.0f})" if n else "–") + f" | {gebremst:.0f}"


if __name__ == "__main__":
    laeufe = [lesen(p) for p in sys.argv[1:3]]
    spalten = "Bilder | ausgelassen | Abstand max | Arbeit max ms | Reaktion max (zu spät) | gebremst"
    print("| Ablauf | " + " | ".join([spalten] * len(laeufe)) + " |")
    print("|---" * (1 + 6 * len(laeufe)) + "|")
    namen = list(dict.fromkeys(n for l in laeufe for n in l))
    for n in namen:
        print(f"| {n} | " + " | ".join(zelle(l.get(n)) for l in laeufe) + " |")
    for l in laeufe:
        w = list(l.values())
        if w:
            print(
                f"\nSumme: {len(w)} Abläufe, {sum(x[1] for x in w):.0f} Bilder, {sum(x[2] for x in w):.0f} ausgelassen, "
                f"längster Abstand {max(x[3] for x in w):.0f}, Arbeit max {max(x[5] for x in w):.1f} ms, "
                f"Reaktion max {max(x[8] for x in w):.0f}, zu spät {sum(x[9] for x in w):.0f}, gebremst {sum(x[10] for x in w):.0f}"
            )
