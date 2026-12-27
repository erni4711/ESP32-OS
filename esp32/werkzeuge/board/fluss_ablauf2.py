"""Zweiter Ablauf für die Messung der Bildrate (H3): was `fluss_ablauf.py`
nicht bedient – Fenster wechseln, wegklappen und zurückholen, die Übersicht,
Startmenü rollen, Suche mit Bildschirmtastatur, Blättern auf dem Desktop.
Mit `--testgeraet` dazu alles, was Spielstände, Notizen oder Einstellungen
ändert (Spiele, Malen, Wand in der WLAN-Karte, dunkles Design); das nie auf
einem Gerät mit eigenen Daten.

    python fluss_ablauf2.py <Ziel.txt> <Höhe des Schirms: 360 | 384> [--testgeraet]
"""
import sys


class Ablauf:
    def __init__(self) -> None:
        self.t, self.aus = 20_000, []

    def b(self, text: str, danach: int = 0) -> None:
        self.aus.append(f"{self.t}:!{text}")
        self.t += max(danach, 10)

    def szene(self, name: str, schritte: list[tuple[str, int]]) -> None:
        self.b(f"mess {name}")
        for text, danach in schritte:
            self.b(text, danach)
        self.b("mess", 60)

    def start(self, prog: str, warten: int = 1800) -> None:
        self.b(f"start {prog}", warten)

    def ende(self, prog: str) -> None:
        self.b(f"ende {prog}", 900)


def tipp(x: int, y: int) -> str:
    return f"zug {x} {y} {x} {y} 90"


def ablauf(h: int, testgeraet: bool) -> str:
    a = Ablauf()
    leiste = h - 22
    a.b("zeiten an", 500)
    for p in ("uhr", "rechner", "wetter"):
        a.start(p, 2200)
    eintrag = [50 + 2 + i * 44 + 22 for i in range(3)]
    a.szene("fenster wechseln", [(tipp(eintrag[0], leiste), 900), (tipp(eintrag[1], leiste), 900), (tipp(eintrag[2], leiste), 900)])
    a.szene("fenster weg und zurück", [(tipp(eintrag[2], leiste), 900), (tipp(eintrag[2], leiste), 900)])
    a.szene("übersicht auf", [(f"zug 320 {leiste} 320 {leiste - 130} 180", 1200)])
    a.szene("übersicht karte halten", [("zug 320 137 320 105 500", 1100)])
    a.szene("übersicht karte wählen", [(tipp(107, 137), 1100)])
    a.szene("übersicht wieder auf", [(f"zug 320 {leiste} 320 {leiste - 130} 180", 1200)])
    a.szene("übersicht karte weg", [("zug 107 137 107 15 220", 1300)])
    a.szene("übersicht zu", [("ende @uebersicht", 900)])
    for p in ("uhr", "rechner", "wetter"):
        a.b(f"ende {p}", 500)
    a.b("zeiten fenster", 400)
    a.szene("startmenü antippen", [(tipp(24, leiste), 1300)])
    a.szene("startmenü ziehen", [(f"zug 250 {h - 110} 250 110 1100", 1200)])
    a.szene("startmenü schwung", [(f"zug 250 {h - 110} 250 {h - 230} 110", 1300)])
    a.szene("startmenü zurück", [(f"zug 250 110 250 {h - 90} 180", 1300)])
    a.szene("startmenü zu", [("ende @menu", 900)])
    a.szene("suche auf", [("start @suche", 1600)])
    a.szene("suche tippen", [(tipp(x, h - 44 - 96), 450) for x in (100, 180, 260, 340)])
    a.szene("suche zu", [("ende @suche", 1000)])
    a.b("zeiten menüs", 400)
    a.szene("desktop blättern", [("zug 470 150 200 150 220", 1000), ("zug 200 150 470 150 220", 1000)])
    a.szene("dateien ordner", [("start dateimanager /", 1800), (tipp(320, 110), 1200)])
    a.ende("dateimanager")
    if testgeraet:
        a.start("notizen")
        a.szene("notizen tastatur auf", [(tipp(420, 150), 1300)])
        a.szene("notizen tippen", [(tipp(x, h - 44 - 96), 300) for x in (100, 180, 260, 340, 420, 500)])
        a.szene("notizen zu", [("ende notizen", 1200)])
        a.start("malen")
        a.szene("malen strich", [("zug 200 120 460 260 900", 1000), ("zug 460 120 200 260 300", 700)])
        a.ende("malen")
        a.start("wlankarte", 2500)
        a.szene("wlankarte ziehen", [("zug 200 120 460 240 900", 1100)])
        a.ende("wlankarte")
        for p, zuege in {
            "vier": [tipp(200, 200), tipp(260, 200)],
            "paare": [tipp(150, 90), tipp(250, 90)],
            "zahlenschieber": ["zug 200 180 340 180 120", "zug 260 120 260 260 120", "zug 340 180 200 180 120"],
            "schlange": ["zug 200 180 340 180 120", "zug 260 120 260 260 120"],
            "minenfeld": [tipp(200, 200), tipp(280, 160)],
            "sudoku": [tipp(150, 150), tipp(200, 200)],
            "schach": ["zug 210 260 210 190 400", tipp(250, 280)],
            "solitaer": ["zug 300 200 380 220 500", tipp(60, 80)],
        }.items():
            a.start(p)
            a.szene(f"{p} spielen", [(z, 1100) for z in zuege])
            a.ende(p)
        a.szene("design dunkel", [("stil 0 1", 2500)])
        a.szene("design hell", [("stil 0 0", 2500)])
        a.b("zeiten testgerät", 400)
    a.b("mess ende", 200)
    a.b("log fertig")
    return ",\n".join(a.aus) + "\n"


if __name__ == "__main__":
    s = ablauf(int(sys.argv[2]), "--testgeraet" in sys.argv)
    with open(sys.argv[1], "w", encoding="utf-8", newline="\n") as f:
        f.write(s)
    print(f"{sys.argv[1]}: {s.count(chr(10))} Schritte, {int(s.rstrip().rsplit(chr(10), 1)[-1].split(':')[0]) / 1000:.0f} s")
