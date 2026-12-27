#!/usr/bin/env python3
"""Stresstest am Board: ein kurzer, harter Ablauf in Runden.

    python stress_ablauf.py [Minuten] > stress.txt

Jede Runde (rund 2 Minuten) öffnet alle Programme dicht hintereinander, zieht
und wirft ihre Listen, wechselt bei zwei und drei offenen Programmen im
Sekundentakt das Fenster, reisst Menü und Schnelleinstellungen auf und zu und
schliesst alles wieder. Nichts davon ändert Daten; Knöpfe werden keine
gedrückt. Am Ende jeder Runde ist alles zu, dann kommt eine Zeile SPEICHER
(stress_auswertung.py vergleicht sie von Runde zu Runde). Eingespielt über ESP32OS_AUTOPILOT_DATEI.
"""
import sys

PROGRAMME = [
    "einstellungen style", "dateimanager /sys", "notizen", "rechner", "uhr", "kalender", "wetter", "musik", "radio",
    "rss", "malen", "bildbetrachter /sys/logo.png", "pdfbetrachter", "umrechner", "appstore", "info", "taskmanager",
    "wlananalyse", "schach", "minenfeld", "sudoku", "vier", "schlange", "paare", "solitaer", "zahlenschieber",
    "passwordgen", "thashview", "browser",
]


def ablauf(minuten: int) -> str:
    z: list[tuple[int, str]] = []
    t = 20_000

    def b(text: str, danach: int) -> None:
        nonlocal t
        z.append((t, "!" + text))
        t += danach

    b("log runde", 0)
    b("mess stress", 10)
    anfang = t
    b("log rundenanfang", 100)
    for i, p in enumerate(PROGRAMME):
        name = p.split(" ")[0]
        b(f"start {p}", 1100 if name != "browser" else 4000)
        b("zug 400 270 400 120 150", 260)
        b("zug 400 150 400 290 120", 240)
        # mitten in die Bewegung hinein
        if i % 3 == 0:
            b("start @menu", 260)
            b("ende @menu", 200)
        elif i % 3 == 1:
            b("start @schnell", 260)
            b("ende @schnell", 200)
        b("zug 320 40 400 80 250", 300)
        b("zug 400 80 320 40 250", 300)
        b(f"ende {name}", 350)
    # zwei und drei Programme zugleich, im Sekundentakt gewechselt
    for a, c, d in (("rechner", "uhr", "umrechner"), ("dateimanager", "musik", "wetter"), ("notizen", "browser", "")):
        for p in filter(None, (a, c, d)):
            b(f"start {p}", 900)
        for _ in range(3):
            for p in filter(None, (a, c, d)):
                b(f"vorn {p}", 350)
        for p in filter(None, (a, c, d)):
            b(f"ende {p}", 150)
        b("log geschlossen", 900)
    b("log rundenende", 3000)
    b("speicher", 1000)
    runde = t - anfang
    n = max(minuten * 60_000 // runde - 1, 0)
    b(f"runden {anfang} {n}", 0)
    ende = t + n * runde + 2_000
    z += [(ende, "!mess"), (ende + 200, "!log fertig")]
    return ",\n".join(f"{ms}:{text}" for ms, text in z) + "\n"


if __name__ == "__main__":
    zahlen = [int(a) for a in sys.argv[1:] if a.isdigit()]
    sys.stdout.write(ablauf(zahlen[0] if zahlen else 30))
