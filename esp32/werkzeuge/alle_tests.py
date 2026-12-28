"""Alle Testsuiten vor einem Commit (aufgerufen von alle_tests.sh).

64 Bit alle Crates, i686 (32 Bit wie das Board) kern, kolibri, netsurf und
die 32-Bit-Tests des Desktops. Cargo übersetzt nur; die fertigen
Testprogramme laufen gleichzeitig, jedes in seinem eigenen Ordner für
Dateien. Was dabei fehlschlägt, läuft am Ende noch einmal allein: Einige
Tests messen Zeiten und vertragen keine volle Maschine. Schlägt es auch
dann fehl, ist es ein Fehler.

Eine Zeile je Suite, am Ende FEHLER=0 oder 1.

  ALLE_TESTS_GLEICHZEITIG=4   so viele Testprogramme auf einmal
  ALLE_TESTS_NUR=desktop      nur Suiten, deren Name das enthält
  ERWARTET_NEU=1              Erwartungsbilder erneuern (gilt für die Tests)
"""
import json
import os
import re
import shutil
import subprocess
import sys
import threading
import time
from pathlib import Path

WURZEL = Path(__file__).resolve().parent.parent
ZIEL = WURZEL / "target"
I686 = ["--target", "i686-pc-windows-msvc"]
DESKTOP_32 = """c_programme thashview c_beenden umschalten konsole_sicht menue_start stabil browser_menue
browser_zurueck browser_rollen konsole_touch standby_touch ersteinrichtung_kreuz fps_lauf fenster_raender leck_system
extrem dienst_vorbehalt heap_zerstueckelt insel uebersicht mitteilungen galerie widget_stapel dateien_vorschau
bild_menue speicher_dauer einstellungen_sammeln vorne_zuerst notiz_foto_widget desktop_menue menue_vorab ordner tempo
tastatur_finger gesten uhr musik_cover musik_spulen suche notizen rss radio affe""".split()
SUITEN = [
    ("64 kern", ["-p", "kern"]),
    ("64 kolibri", ["-p", "kolibri"]),
    ("64 desktop", ["-p", "desktop"]),
    # Anzeige-Kern (Streifen, Vergrössern, S3: CPU-Ausgabe gleich dem PPA-Weg)
    ("64 pudding-core", ["-p", "pudding-core"]),
    # Konsole und Spiele (Bilder in Displaypunkten, Übergänge, Welt)
    ("64 konsole", ["-p", "konsole"]),
    ("64 wuerfelwelt", ["-p", "wuerfelwelt"]),
    ("64 doom", ["-p", "doom"]),
    ("64 quake", ["-p", "quake"]),
    ("64 netsurf", ["-p", "netsurf"]),
    ("i686 kern", ["-p", "kern", *I686]),
    ("i686 kolibri", ["-p", "kolibri", *I686]),
    ("i686 desktop", ["-p", "desktop", *I686, "--lib", *[a for t in DESKTOP_32 for a in ("--test", t)]]),
    ("i686 netsurf", ["-p", "netsurf", *I686]),
]
# Dauer der letzten Läufe: Die langen Tests beginnen zuerst
DAUER = ZIEL / "alle_tests_dauer.json"
FRIST = 3600


class Lauf:
    def __init__(self, suite, name, exe, ordner):
        self.suite, self.name, self.exe, self.ordner = suite, name, exe, ordner
        self.ok = self.schlecht = 0
        self.aus = ""
        self.rueckgabe = None

    def schluessel(self):
        return f"{self.suite} {self.name}"

    def los(self):
        tmp = ZIEL / "tmp" / re.sub(r"\W+", "_", self.schluessel())
        shutil.rmtree(tmp, ignore_errors=True)
        tmp.mkdir(parents=True, exist_ok=True)
        umgebung = dict(os.environ, CARGO_MANIFEST_DIR=str(self.ordner), TMP=str(tmp), TEMP=str(tmp), TMPDIR=str(tmp))
        beginn = time.time()
        try:
            r = subprocess.run([self.exe], cwd=self.ordner, env=umgebung, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=FRIST)
            self.rueckgabe, aus = r.returncode, r.stdout
        except subprocess.TimeoutExpired as e:
            self.rueckgabe, aus = -1, (e.stdout or b"") + b"\nerror: haengt\n"
        self.dauer = time.time() - beginn
        self.aus = aus.decode("utf-8", "replace")
        zeilen = re.findall(r"^test result: \w+\. (\d+) passed; (\d+) failed", self.aus, re.M)
        self.ok, self.schlecht = sum(int(z[0]) for z in zeilen), sum(int(z[1]) for z in zeilen)
        shutil.rmtree(tmp, ignore_errors=True)


def gruende(aus):
    """Zeilen, die einen Ausfall erklären: Rust schreibt die Meldung in die
    Zeile nach „panicked at“."""
    z = aus.splitlines()
    return [v for i, v in enumerate(z) if re.search(r"^error|panicked|FAILED", v) or i and "panicked at" in z[i - 1]]


def main():
    nur = os.environ.get("ALLE_TESTS_NUR", "")
    suiten = [s for s in SUITEN if nur in s[0]]
    gleichzeitig = int(os.environ.get("ALLE_TESTS_GLEICHZEITIG", max(2, (os.cpu_count() or 4) // 2)))
    try:
        dauer = json.loads(DAUER.read_text())
    except (OSError, ValueError):
        dauer = {}
    schloss = threading.Condition()
    wartend, laufend, fertig = [], set(), []
    alles_gebaut = False
    baufehler = {}

    def arbeiter():
        while True:
            with schloss:
                while True:
                    # Derselbe Test in 64 und 32 Bit schreibt dieselben Bilder: nie zugleich
                    frei = [l for l in wartend if l.name not in laufend]
                    if frei:
                        break
                    if alles_gebaut and not wartend:
                        return
                    schloss.wait()
                lauf = max(frei, key=lambda l: dauer.get(l.schluessel(), 30))
                wartend.remove(lauf)
                laufend.add(lauf.name)
            lauf.los()
            with schloss:
                laufend.discard(lauf.name)
                fertig.append(lauf)
                if lauf.rueckgabe != 0:
                    print(f"  … {lauf.schluessel()}: Rückgabe {lauf.rueckgabe}, läuft am Ende noch einmal", flush=True)
                schloss.notify_all()

    faeden = [threading.Thread(target=arbeiter) for _ in range(gleichzeitig)]
    for f in faeden:
        f.start()
    for suite, was in suiten:
        # Ohne die Optimierung über alle Crates (Profil `release`): Sie baute
        # jedes der über 250 Testprogramme minutenlang
        p = subprocess.Popen(["cargo", "test", "--profile", "sim", "--no-run", "--message-format=json-render-diagnostics", *was], cwd=WURZEL, stdout=subprocess.PIPE, stderr=subprocess.PIPE, encoding="utf-8", errors="replace")
        meldungen = []
        leser = threading.Thread(target=lambda e=p.stderr, m=meldungen: m.extend(e))
        leser.start()
        for zeile in p.stdout:
            try:
                m = json.loads(zeile)
            except ValueError:
                continue
            exe = m.get("executable")
            if m.get("reason") != "compiler-artifact" or not exe:
                continue
            # (bis 10 MB je Programm, und niemand sucht hier nach Zeilen)
            for datei in m.get("filenames", []):
                if datei.endswith(".pdb"):
                    Path(datei).unlink(missing_ok=True)
            if not m["profile"]["test"]:
                continue
            with schloss:
                wartend.append(Lauf(suite, m["target"]["name"], exe, Path(m["manifest_path"]).parent))
                schloss.notify_all()
        p.wait()
        leser.join()
        if p.returncode != 0:
            baufehler[suite] = [z.rstrip() for z in meldungen if re.match(r"error|\s+-->", z)][:20]
            print(f"{suite}: übersetzt nicht", *baufehler[suite], sep="\n", flush=True)
    with schloss:
        alles_gebaut = True
        schloss.notify_all()
    for f in faeden:
        f.join()

    fehler = bool(baufehler)
    for lauf in fertig:
        dauer[lauf.schluessel()] = round(lauf.dauer, 1)
    DAUER.write_text(json.dumps(dauer, indent=0, sort_keys=True))
    for lauf in fertig:
        if lauf.rueckgabe != 0:
            erster = lauf.aus
            lauf.los()
            if lauf.rueckgabe == 0:
                grund = " ".join(gruende(erster)[:6])[:900]
                print(f"  {lauf.schluessel()}: erst allein grün. {grund}", flush=True)
    for suite, _ in suiten:
        v = [l for l in fertig if l.suite == suite]
        rot = [l for l in v if l.rueckgabe != 0]
        r = 101 if rot or suite in baufehler else 0
        print(f"{suite}: Rückgabe {r}, {sum(l.ok for l in v)} ok, {sum(l.schlecht for l in v)} fehlgeschlagen ({len(v)} Programme)", flush=True)
        for l in rot:
            fehler = True
            print(f"  {l.name}:", *gruende(l.aus)[:20], sep="\n    ", flush=True)
    print(f"FEHLER={int(fehler)}")
    return int(fehler)


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    sys.exit(main())
