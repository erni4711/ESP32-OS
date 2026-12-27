"""Jeden Bildschirm des Geräts fotografieren (H8): öffnet nacheinander alles,
lässt es fertig werden und schickt den Bildspeicher. Ändert nichts am Gerät.

    python foto_ablauf.py <Ziel.txt>            Ablauf schreiben
    python foto_ablauf.py --namen <Ordner>      Fotos danach benennen
"""
import os
import re
import sys

SEITEN = ["", "wifi", "style", "wallpaper", "widgets", "display", "sound", "power", "battery", "time", "touch", "language", "storage", "system"]
PROGRAMME = [
    "dateimanager /", "dateimanager /sys", "notizen", "rechner", "uhr", "kalender", "wetter", "musik", "radio", "rss", "malen",
    "bildbetrachter /sys/logo.png", "pdfbetrachter", "umrechner", "appstore", "info", "taskmanager", "netzwerk", "wlananalyse", "wol",
    "schach", "minenfeld", "sudoku", "vier", "schlange", "paare", "solitaer", "zahlenschieber", "passwordgen", "thashview",
    "dateiserver", "fern", "meshtastic", "browser",
]
# Weitere Reiter: Knopf antippen, noch ein Foto
REITER = {"uhr": (3, 4), "netzwerk": (11,), "wlananalyse": (11, 12), "umrechner": (37,), "malen": ()}
KLAPPEN = ["@menu", "@schnell", "@suche", "@sperre"]
# Namen von Netzen in der Nachbarschaft: bleiben am PC
PRIVAT = ("einstellungen_wifi", "wlananalyse", "netzwerk")


def schritte() -> list[tuple[str, list[str], int]]:
    """(Name, Autopilot-Befehle vor dem Foto, Wartezeit in ms)"""
    aus: list[tuple[str, list[str], int]] = [("desktop", [], 500)]
    for k in KLAPPEN:
        aus.append((k[1:], [f"start {k}"], 1800))
        aus.append(("", [f"ende {k}"], 700))
    alle = [("einstellungen_" + (s or "start"), f"einstellungen {s}".strip()) for s in SEITEN] + [(p.replace(" ", "_").replace("/", "") or p, p) for p in PROGRAMME]
    for name, start in alle:
        prog = start.split(" ")[0]
        aus.append((name.rstrip("_"), [f"start {start}"], 9000 if prog == "browser" else 5000 if prog in ("wetter", "rss", "wlananalyse", "pdfbetrachter") else 2800))
        for k in REITER.get(prog, ()):
            aus.append((f"{prog}_{k}", [f"knopf {prog} {k}"], 1200))
        aus.append(("", [f"ende {prog}"], 900))
    return aus


def ablauf() -> str:
    t, nr, aus = 22_000, 0, []
    for name, befehle, warten in schritte():
        for b in befehle:
            aus.append(f"{t}:!{b}")
            t += 10
        t += warten
        if name:
            nr += 1
            aus.append(f"{t}:!foto {nr}")
            t += 300
    aus.append(f"{t + 200}:!log fertig")
    return ",\n".join(aus) + "\n"


def benennen(ordner: str) -> None:
    namen = [n for n, _, _ in schritte() if n]
    for f in sorted(os.listdir(ordner)):
        m = re.fullmatch(r"\D*?_?(\d+)\.png", f)
        if m and 1 <= int(m[1]) <= len(namen):
            n = namen[int(m[1]) - 1]
            ziel = f"{int(m[1]):02}_{n}{'.privat' if n.startswith(PRIVAT) else ''}.png"
            os.replace(os.path.join(ordner, f), os.path.join(ordner, ziel))
            print(ziel)


if __name__ == "__main__":
    if sys.argv[1] == "--namen":
        benennen(sys.argv[2])
    else:
        s = ablauf()
        with open(sys.argv[1], "w", encoding="utf-8", newline="\n") as f:
            f.write(s)
        print(f"{sys.argv[1]}: {s.count('foto')} Fotos, {int(s.rstrip().rsplit(chr(10), 1)[-1].split(':')[0]) // 1000} s ohne die Übertragung (je rund 7 s)")
