"""Erzeugt die Prüfdaten für den AAC-Dekoder (`desktop/src/aac.rs`).

* Töne, Pause, Rauschen und Anschläge (`signal`, dieselbe Formel steht in
  `desktop/tests/aac.rs`), kodiert vom AAC-Kodierer von Windows (über ffmpeg,
  `aac_mf`): Stereo 44,1 kHz, Mono 48 kHz (auch als MP4) und HE-AAC 48 kHz.
* Zufällige, aber gültige Rahmen mit allem, was AAC-LC kennt (`Strom`), dazu
  die Werte, die Windows bzw. ffmpeg daraus macht.

Aufruf (Windows, ffmpeg im Pfad): python test_aac.py <zielordner>
Vergleich mit ffmpeg für beliebig viele Zufallsströme: `Strom(...)` benutzen.
"""

import array
import math
import random
import re
import subprocess
import sys
import tempfile
import wave
from pathlib import Path

QUELLE = Path(__file__).parent.parent / "desktop/src/aac.rs"
RATEN = [96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000]


# ------------------------------------------------------------------ Töne


def signal(rate, kanal, n):
    t = n / rate
    if t < 1.0:
        return 0.25 * math.sin(2 * math.pi * 1500 * t) if kanal else 0.4 * math.sin(2 * math.pi * 1000 * t)
    if t < 1.2:
        return 0.0
    if t < 2.0:
        x = ((2 * n + kanal) * 1664525 + 1013904223) & 0xFFFFFFFF
        x ^= x >> 15
        x = x * 0x2C1B3C6D & 0xFFFFFFFF
        x ^= x >> 12
        return (x / 2**31 - 1) * 0.2
    return 0.3 * math.sin(2 * math.pi * 440 * t) * math.exp(-8 * (4 * t % 1))


def wav(pfad, rate, kanaele):
    werte = array.array("h", (round(signal(rate, k, n) * 32767) for n in range(3 * rate) for k in range(kanaele)))
    with wave.open(str(pfad), "wb") as w:
        w.setnchannels(kanaele)
        w.setsampwidth(2)
        w.setframerate(rate)
        w.writeframes(werte.tobytes())


def ffmpeg(*was):
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-bitexact", *map(str, was)], check=True)


# ------------------------------------------------- zufällige gültige Rahmen


def liste(name, text):
    return re.search(name + r": \[[^=]*= \[(.*?)\n\];", text, re.S).group(1)


def tabellen():
    """Codebücher und Bänder aus dem Dekoder, damit sie nur einmal dastehen."""
    text = QUELLE.read_text(encoding="utf-8")
    zahlen = lambda s: [int(z) for z in re.findall(r"\d+", s)]
    anzahl = [zahlen(z) for z in liste("ANZAHL", text).strip().splitlines()]
    werte = zahlen(liste("WERTE", text))
    elf = zahlen(liste("WERTE_11", text))
    buecher, ab = [], 0
    for nr, je_laenge in enumerate(anzahl):
        w = elf if nr == 11 else werte[ab : ab + sum(je_laenge)]
        ab += sum(je_laenge)
        buch, code, i = {}, 0, 0
        for laenge, n in enumerate(je_laenge, 1):
            code <<= 1
            for _ in range(n):
                buch[w[i]] = (code, laenge)
                code, i = code + 1, i + 1
        buecher.append(buch)
    breiten = lambda name: [[b for n, b in zip(z[::2], z[1::2]) for _ in range(n)] for z in map(zahlen, liste(name, text).strip().splitlines())]
    je_rate = [zahlen(z) for z in liste("JE_RATE", text).strip().splitlines()]
    return buecher, breiten("LANG"), breiten("KURZ"), je_rate


BUECHER, LANG, KURZ, JE_RATE = tabellen()


class Strom:
    """ADTS-Rahmen mit zufälligem Inhalt; `pns`, `raum`, `puls`, `tns`: wie
    oft Rauschersatz, Intensity-Stereo, Pulse und TNS vorkommen."""

    def __init__(self, keim, rate, kanaele, laut=10, pns=0.0, raum=0.0, puls=0.0, tns=0.4, ms=(0, 1, 2)):
        self.z = random.Random(keim)
        self.rate, self.kanaele, self.laut = RATEN.index(rate), kanaele, laut
        self.pns, self.raum, self.puls, self.tns, self.ms = pns, raum, puls, tns, ms
        self.folge, self.b = 0, []

    def put(self, wert, n):
        self.b += [wert >> i & 1 for i in range(n - 1, -1, -1)]

    def code(self, buch, wert):
        self.put(*BUECHER[buch][wert])

    def rund(self):
        self.b += [0] * (-len(self.b) % 8)

    def teilung(self):
        z, kurz = self.z, self.folge == 2
        breiten = (KURZ if kurz else LANG)[JE_RATE[self.rate][int(kurz)]]
        baender = z.randint(1, len(breiten))
        self.put(self.folge << 1 | z.randint(0, 1), 4)
        gruppen = [1]
        if kurz:
            self.put(baender, 4)
            for _ in range(7):
                dazu = z.random() < 0.6
                self.put(dazu, 1)
                gruppen = gruppen[:-1] + [gruppen[-1] + 1] if dazu else gruppen + [1]
        else:
            self.put(baender << 1, 7)
        return kurz, breiten, baender, gruppen

    def kanal(self, t, rechts):
        z = self.z
        gesamt = z.randint(118, 140) + self.laut
        self.put(gesamt, 8)
        kurz, breiten, baender, gruppen = t or self.teilung()
        bits = 3 if kurz else 5
        voll = (1 << bits) - 1
        buecher = []
        for _ in gruppen:
            zeile = []
            while len(zeile) < baender:
                n = z.randint(1, min(baender - len(zeile), 6 if kurz else 12))
                nr = z.choice([0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 11])
                nr = 13 if z.random() < self.pns else nr
                nr = z.choice([14, 15]) if rechts and t and z.random() < self.raum else nr
                self.put(nr, 4)
                zeile += [nr] * n
                while n >= voll:
                    self.put(voll, bits)
                    n -= voll
                self.put(n, bits)
            buecher.append(zeile)
        stand, erstes = {"laut": gesamt, "pns": gesamt - 90, "raum": 0}, True
        for nr in (nr for zeile in buecher for nr in zeile if nr):
            art, ziel = ("pns", z.randint(20, 40) + self.laut) if nr == 13 else ("raum", z.randint(-10, 20)) if nr > 13 else ("laut", z.randint(100, 130) - 30 * (nr == 11) + self.laut)
            if nr == 13 and erstes:
                self.put(ziel - stand[art] + 256, 9)
                stand[art], erstes = ziel, False
                continue
            d = max(-60, min(60, ziel - stand[art]))
            self.code(0, d + 60)
            stand[art] += d
        puls = not kurz and z.random() < self.puls
        self.put(puls, 1)
        if puls:
            n = z.randint(1, 4)
            self.put(n - 1, 2)
            self.put(z.randint(0, min(baender, 30) - 1), 6)
            for _ in range(n):
                self.put(z.getrandbits(9), 9)
        tns = z.random() < self.tns
        self.put(tns, 1)
        for _ in range((8 if kurz else 1) * tns):
            filter_ = z.randint(0, 1 if kurz else 3)
            self.put(filter_, 1 if kurz else 2)
            fein = z.randint(0, 1)
            if filter_:
                self.put(fein, 1)
            for _ in range(filter_):
                self.put(z.randint(0, 15 if kurz else 40), 4 if kurz else 6)
                ordnung = z.randint(0, 7 if kurz else 12)
                self.put(ordnung, 3 if kurz else 5)
                if ordnung:
                    knapp = z.randint(0, 1)
                    self.put(z.randint(0, 1) << 1 | knapp, 2)
                    breite = 3 + fein - knapp
                    for _ in range(ordnung):
                        self.put(z.choice([0, 0, 1, -1, 1, -1, 2, -2, 3]) & (1 << breite) - 1 if breite > 2 else z.getrandbits(2), breite)
        self.put(0, 1)
        for zeile, bloecke in zip(buecher, gruppen):
            for breite, nr in zip(breiten, zeile):
                if 0 < nr < 12:
                    for _ in range(bloecke * breite // (4 if nr <= 4 else 2)):
                        self.werte(nr)

    def werte(self, nr):
        z = self.z
        wert = z.choice(list(BUECHER[nr]))
        self.code(nr, wert)
        if nr in (1, 2, 5, 6):
            return
        teile = [wert >> 6, wert >> 4 & 3, wert >> 2 & 3, wert & 3] if nr <= 4 else [wert >> 5, wert & 31] if nr == 11 else [wert >> 4, wert & 15]
        for _ in filter(None, teile):
            self.put(z.randint(0, 1), 1)
        for _ in filter(lambda v: v == 16, teile):
            n = min(8, int(z.expovariate(1.2)))
            self.put((1 << n + 1) - 2, n + 1)
            self.put(z.getrandbits(n + 4), n + 4)

    def rahmen(self):
        z, self.b = self.z, []
        self.folge = z.choice({0: [0, 0, 1], 1: [2], 2: [2, 3], 3: [0, 0, 1]}[self.folge])
        if z.random() < 0.3:  # Daten, die niemand braucht
            n = z.choice([0, 3, 300])
            self.put(4 << 5 | 1, 8)
            self.put(min(n, 255), 8)
            if n >= 255:
                self.put(n - 255, 8)
            self.rund()
            self.put(z.getrandbits(8 * n + 1) >> 1, 8 * n)
        self.put((self.kanaele - 1) << 4, 7)
        if self.kanaele == 1:
            self.kanal(None, False)
        else:
            gemeinsam = z.random() < 0.8
            self.put(gemeinsam, 1)
            t = None
            if gemeinsam:
                t = self.teilung()
                ms = z.choice(self.ms)
                self.put(ms, 2)
                for _ in range(t[2] * len(t[3]) * (ms == 1)):
                    self.put(z.randint(0, 1), 1)
            self.kanal(t, False)
            self.kanal(t, True)
        if z.random() < 0.3:  # Fülldaten
            self.put(6 << 4 | 15, 7)
            self.put(6, 8)
            self.put(0, 8 * 20)
        self.put(7, 3)
        self.rund()
        daten = bytes(int("".join(map(str, self.b[i : i + 8])), 2) for i in range(0, len(self.b), 8))
        n = len(daten) + 7
        assert n < 8192
        return bytes([0xFF, 0xF1, 1 << 6 | self.rate << 2, self.kanaele << 6 | n >> 11, n >> 3 & 255, (n & 7) << 5 | 31, 0xFC]) + daten


def windows(ein, aus):
    """Mit dem AAC-Dekoder von Windows nach WAV."""
    skript = Path(__file__).with_name("test_aac_windows.ps1")
    subprocess.run(["powershell.exe", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", str(skript), str(ein), str(aus)], check=True)


def main(ziel):
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp).resolve()
        for name, rate, kanaele, bitrate in [("aac_stereo", 44100, 2, "128k"), ("aac_mono", 48000, 1, "64k"), ("aac_he", 48000, 2, "48k")]:
            wav(tmp / "a.wav", rate, kanaele)
            ffmpeg("-i", tmp / "a.wav", "-c:a", "aac_mf", "-b:a", bitrate, ziel / f"{name}.aac")
        ffmpeg("-i", ziel / "aac_mono.aac", "-c", "copy", ziel / "aac_mono.m4a")
        strom, werte = b"", b""
        for keim, (rate, kanaele, rahmen) in enumerate([(48000, 2, 7), (44100, 2, 4), (32000, 1, 4), (24000, 1, 4), (16000, 1, 4), (8000, 1, 4), (96000, 1, 4), (64000, 1, 4)]):
            pruefbar = rate <= 48000
            s = Strom(keim, rate, kanaele, raum=0.15, puls=0.4 * pruefbar)
            alle = [s.rahmen() for _ in range(rahmen + 10)]  # Windows spielt nichts ganz Kurzes
            (tmp / "t.aac").write_bytes(b"".join(alle))
            if pruefbar:
                windows(tmp / "t.aac", tmp / "t.wav")
            else:  # so schnelle Raten kann der Dekoder von Windows nicht
                ffmpeg("-i", tmp / "t.aac", "-c:a", "pcm_s16le", tmp / "t.wav")
            with wave.open(str(tmp / "t.wav")) as w:
                assert (w.getframerate(), w.getnchannels(), w.getnframes()) == (rate, kanaele, 1024 * len(alle)), w.getparams()
                werte += w.readframes(1024 * rahmen)
            strom += b"".join(alle[:rahmen])
        (ziel / "aac_alles.aac").write_bytes(strom)
        (ziel / "aac_alles.pcm").write_bytes(werte)


if __name__ == "__main__":
    main(Path(sys.argv[1]))
