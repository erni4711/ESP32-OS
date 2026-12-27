"""Ablauf für die Messung der Bildrate (H3): öffnet jedes Programm, scrollt
langsam und mit Schwung, schliesst es wieder und meldet je Abschnitt Bilder,
ausgelassene Bilder, längste Bildzeit und die Verzögerung nach der Berührung.
Bedient nur Harmloses; am Stil und an den Widgets ändert er nichts.

    python fluss_ablauf.py <Ziel.txt> [--last] [Programm …]
    ESP32OS_AUTOPILOT_DATEI=<Ziel.txt>, danach `fluss_auswertung.py <Log>`
"""
import sys

# --last: diese Programme bleiben offen, WLAN-Last kommt mit einem Build mit
# ESP32OS_DURCHSATZ=1 und werkzeuge/durchsatz.py am PC dazu
LAST_OFFEN = ["uhr", "wetter", "notizen", "browser"]
LAST = ["einstellungen style", "dateimanager /sys", "taskmanager", "rechner", "malen"]
PROGRAMME = [
    "einstellungen style", "einstellungen display", "einstellungen storage", "dateimanager /sys", "notizen", "rechner", "uhr",
    "kalender", "wetter", "musik", "radio", "rss", "malen", "bildbetrachter /sys/logo.png", "pdfbetrachter", "umrechner",
    "appstore", "info", "taskmanager", "netzwerk", "wlananalyse", "wol", "schach", "minenfeld", "sudoku", "vier", "schlange",
    "paare", "solitaer", "zahlenschieber", "passwordgen", "thashview", "dateiserver", "fern", "meshtastic", "browser",
]
# Hier verschiebt ein Zug keine Liste, sondern malt, spielt, verstellt oder
# bewirkt nichts (dann zählte die nächste Sekunde der Uhr als späte Antwort)
OHNE_ZUG = {
    "malen", "schach", "schlange", "vier", "paare", "solitaer", "zahlenschieber", "sudoku", "minenfeld", "einstellungen display",
    "rechner", "uhr", "umrechner", "dateiserver", "passwordgen", "fern", "bildbetrachter", "musik",
}
# Harmlose Knöpfe (Reiter, Ziffern, Blättern): Tippen, bis die Antwort steht
TIPPS = {
    "einstellungen style": (203, 204, 202), "rechner": (22, 23, 24), "uhr": (3, 4, 2), "kalender": (3, 3, 2), "umrechner": (36, 37, 38),
    "netzwerk": (11, 13, 10), "wlananalyse": (11, 12, 10), "rss": (11, 10), "malen": (21, 26), "minenfeld": (10, 10),
}


def ablauf(programme: list[str], offen: list[str] = []) -> str:
    t, aus = 20_000, []

    def b(ms: int, text: str) -> None:
        aus.append(f"{t + ms}:!{text}")

    for p in offen:
        b(0, f"start {p}")
        t += 6000 if p == "browser" else 2500
    # Schreibtisch: Startmenü und Schnelleinstellungen auf und zu
    for name in ("@menu", "@schnell"):
        b(0, f"mess {name} auf"), b(10, f"start {name}")
        b(1500, f"mess {name} zu"), b(1510, f"ende {name}")
        b(2900, "mess")
        t += 3000
    for p in programme:
        name = p.split(" ")[0]
        lang = 6000 if name == "browser" else 2000
        b(0, f"mess {p} auf"), b(10, f"start {p}")
        t += lang
        if p not in OHNE_ZUG and name not in OHNE_ZUG:
            b(0, f"mess {p} ziehen"), b(10, "zug 400 270 400 120 1200")
            b(1300, f"mess {p} schwung"), b(1310, "zug 400 270 400 150 120")
            b(2700, f"mess {p} zurueck"), b(2710, "zug 400 130 400 280 200")
            t += 4200
        if p in TIPPS:
            b(0, f"mess {p} tippen")
            for i, k in enumerate(TIPPS[p]):
                b(10 + 700 * i, f"knopf {name} {k}")
            t += 700 * len(TIPPS[p]) + 200
        b(0, f"mess {p} titel"), b(10, "zug 320 40 420 90 700"), b(720, "zug 420 90 320 40 700")
        t += 1700
        b(0, f"mess {p} zu"), b(10, f"ende {name}")
        b(1300, "mess")
        t += 1500
    b(0, "mess ende"), b(200, "log fertig")
    return ",\n".join(aus) + "\n"


if __name__ == "__main__":
    last = "--last" in sys.argv
    wahl = [a for a in sys.argv[2:] if a != "--last"]
    s = ablauf(wahl or (LAST if last else PROGRAMME), LAST_OFFEN if last else [])
    with open(sys.argv[1], "w", encoding="utf-8", newline="\n") as f:
        f.write(s)
    ende = int(s.rstrip().rsplit(",\n", 1)[-1].split(":")[0])
    print(f"{sys.argv[1]}: {s.count(chr(10))} Schritte, {ende / 1000:.0f} s")
