"""Ablauf für die Dauerprobe der Oberfläche (Z81): öffnet und schliesst in
jedem Stil (Glas hell/dunkel, Schlicht, KolibriOS hell/dunkel) alle Programme,
das Startmenü und die Schnelleinstellungen. Tippt nur Harmloses an.

    python stil_dauer.py <Minuten> <Ziel.txt>
    powershell -File stabil_lauf.ps1 -Autopilot <Ziel.txt> -Minuten <Minuten + 1> ...

Am Ende gilt wieder der Stil, der im Parameter steht (Vorgabe: Glas hell).
"""
import sys

PROGRAMME = [
    "@menu", "@schnell", "einstellungen style", "einstellungen display", "einstellungen storage", "einstellungen wifi",
    "dateimanager /sys", "notizen", "rechner", "uhr", "kalender", "wetter", "musik", "radio", "rss", "malen",
    "bildbetrachter /sys/logo.png", "bildbetrachter", "pdfbetrachter", "umrechner", "appstore", "info", "taskmanager", "netzwerk",
    "wlananalyse", "wol", "schach", "minenfeld", "sudoku", "vier", "schlange", "paare", "solitaer", "zahlenschieber",
    "passwordgen", "thashview", "dateiserver", "fern", "meshtastic", "@notify Probe", "browser",
]
STILE = ["0 0", "0 1", "1 0", "2 0", "2 1"]


def neues(t: int) -> list[str]:
    """Glas-Insel und App-Übersicht (Z85, Z86): Timer läuft im Hintergrund,
    Karte auf und zu, drei Fenster in der Übersicht, alle schliessen. Im Stil
    KolibriOS gibt es beide nicht, die Tipps treffen dort nur den Schreibtisch
    oder die Taskleiste. Danach zweimal im Widget-Stapel blättern (Z110).
    Dauert 26 s."""
    def tipp(ms, x, y):
        return [f"{t + ms}:{x}:{y}:1", f"{t + ms + 80}:{x}:{y}:0"]

    def hoch(ms):
        return [f"{t + ms + 25 * k}:330:{346 - 13 * k}:1" for k in range(9)] + [f"{t + ms + 230}:330:242:0"]

    s = [f"{t}:!start uhr", f"{t + 2500}:!knopf uhr 4", f"{t + 3500}:!knopf uhr 24", f"{t + 4500}:!start kalender", f"{t + 7000}:!start rechner"]
    s += tipp(9_500, 320, 336) + tipp(12_000, 20, 200)
    s += hoch(14_000) + tipp(16_500, 320, 5) + hoch(18_000) + tipp(20_500, 320, 287)
    s += [f"{t + 22_500}:!ende {p}" for p in ("uhr", "kalender", "rechner")]
    for ms in (23_500, 24_500):
        s += [f"{t + ms + 25 * k}:530:{180 - 6 * k}:1" for k in range(9)] + [f"{t + ms + 230}:530:132:0"]
    return s


def ablauf(minuten: int, ende: str) -> str:
    # alle Widgets an: Was keinen Platz findet, stapelt sich (Z110)
    t, bis, aus, runde = 15_000, minuten * 60_000 - 20_000, ["14000:!widgets 255"], 0
    while True:
        aus.append(f"{t}:!log runde {runde} stil {STILE[runde % len(STILE)]}")
        aus.append(f"{t + 10}:!stil {STILE[runde % len(STILE)]}")
        t += 4_000
        for i, p in enumerate(PROGRAMME):
            name = p.split(" ")[0]
            dauer = 9_000 if name == "browser" else 4_500
            if t + dauer > bis:
                aus.append(f"{t}:!stil {ende}")
                aus.append(f"{t + 2_000}:!widgets 47")
                aus.append(f"{t + 4_000}:!pruef {len(aus)}")
                return ",\n".join(aus) + "\n"
            aus.append(f"{t}:!start {p}")
            # wischen: Listen bewegen sich, Knöpfe lösen dabei nicht aus
            # (Einstellungen nur auf der Seite ohne Regler)
            if not name.startswith("@") and (name != "einstellungen" or p.endswith("style")) and name not in ("malen", "paare", "solitaer", "schach", "zahlenschieber", "schlange", "vier"):
                for k in range(8):
                    aus.append(f"{t + 2_000 + 40 * k}:420:{250 - 15 * k}:1")
                aus.append(f"{t + 2_340}:420:145:0")
            aus.append(f"{t + dauer - 700}:!ende {name}")
            t += dauer
        if t + 26_000 < bis:
            aus += neues(t)
            t += 26_000
        aus.append(f"{t}:!pruef {runde}")
        t += 1_000
        runde += 1


if __name__ == "__main__":
    ziel = sys.argv[2]
    s = ablauf(int(sys.argv[1]), sys.argv[3] if len(sys.argv) > 3 else "0 0")
    with open(ziel, "w", encoding="utf-8", newline="\n") as f:
        f.write(s)
    print(f"{ziel}: {s.count(chr(10))} Schritte")
