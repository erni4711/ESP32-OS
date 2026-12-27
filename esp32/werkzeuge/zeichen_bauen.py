"""Einfarbige Zeichen der Oberflaeche (Z81), selbst gezeichnet.

    python zeichen_bauen.py <Ziel zeichen.z> [Bogen.png]
    python zeichen_bauen.py <Ziel zeichen_5.z> --mass 5    (Guition, 1,25-fach)
    python zeichen_bauen.py <Ziel zeichen_8.z> --mass 8    (Waveshare, 2-fach)

24er Raster, Strich 1,7-2, runde Enden, achtfach ueberabgetastet. Ausgabe im
Format von schrift_bauen.py mit vier "Schriften" (30 = 16 px, 31 = 20 px,
32 = 24 px, 33 = 30 px), Codepunkt 0xE000 + Stelle in NAMEN (gleiche Reihenfolge wie
`Zeichen` in kern/src/glatt.rs), gepackt: 4 Byte Groesse, dann DEFLATE. Mit
--mass (in Vierteln) entstehen dieselben vier Groessen in den Punkten des
Displays; Lage und Groesse der Zeichen stehen dann auch in Geraetepunkten.
"""
import struct
import sys
import zlib

import numpy as np
from PIL import Image, ImageDraw

NAMEN = """zurueck vor hoch runter menue mehr plus minus zu haken suche zahnrad papierkorb ordner_neu kopieren
ausschneiden einfuegen umbenennen teilen laden speichern stern stern_voll herz wlan0 wlan1 wlan2 wlan3 wlan_aus
akku_rahmen blitz tastatur mond sonne lautsprecher lautsprecher_aus schloss schloss_offen glocke glocke_aus uhr
kalender start pause stopp naechster voriger zufall wiederholen drehen aktualisieren neustart aus info warnung frage
thermometer wind tropfen ort karte telefon monitor maus stift radierer eimer pipette rueckgaengig wiederherstellen
vollbild verkleinern link qr funk sd chip palette welt bild
ordner datei note loeschen eingabe umschalt
rechner wuerfel zeitung konsole karten schlange mine figur pudding lineal schluessel wolke puls gitter zahlen viererreihe spiel
kontrast aufloesen wlan_aus_alt""".split()
Q = 8


class Stift:
    def __init__(s, px):
        s.px, s.k = px, px * Q / 24
        s.im = Image.new("L", (px * Q, px * Q), 0)
        s.d = ImageDraw.Draw(s.im)

    def P(s, x, y, r, f=255):
        s.d.ellipse([(x - r) * s.k, (y - r) * s.k, (x + r) * s.k, (y + r) * s.k], fill=f)

    def L(s, pts, w=1.8, zu=False, f=255):
        pts = list(pts) + ([pts[0]] if zu else [])
        for a, b in zip(pts, pts[1:]):
            dx, dy = b[0] - a[0], b[1] - a[1]
            l = (dx * dx + dy * dy) ** .5 + 1e-9
            nx, ny = -dy / l * w / 2, dx / l * w / 2
            s.F([(a[0] + nx, a[1] + ny), (b[0] + nx, b[1] + ny), (b[0] - nx, b[1] - ny), (a[0] - nx, a[1] - ny)], f)
        for q in pts:
            s.P(q[0], q[1], w / 2, f)

    def B(s, cx, cy, r, a0, a1, w=1.8, f=255):
        n = max(10, int(abs(a1 - a0) / 4))
        t = np.radians(np.linspace(a0, a1, n + 1))
        s.L([(cx + r * np.cos(q), cy + r * np.sin(q)) for q in t], w, f=f)

    def F(s, pts, f=255):
        s.d.polygon([(x * s.k, y * s.k) for x, y in pts], fill=f)

    def R(s, x0, y0, x1, y1, r, f=255):
        s.d.rounded_rectangle([x0 * s.k, y0 * s.k, x1 * s.k, y1 * s.k], r * s.k, fill=f)

    def K(s, x0, y0, x1, y1, r, w=1.7):
        h = w / 2
        s.R(x0 - h, y0 - h, x1 + h, y1 + h, r + h)
        s.R(x0 + h, y0 + h, x1 - h, y1 - h, max(r - h, .1), 0)

    def maske(s):
        return np.asarray(s.im, np.float32).reshape(s.px, Q, s.px, Q).mean((1, 3)) / 255


def stern(r1, r2, cx=12, cy=12.6):
    return [(cx + (r1 if i % 2 == 0 else r2) * np.sin(np.pi * i / 5), cy - (r1 if i % 2 == 0 else r2) * np.cos(np.pi * i / 5)) for i in range(10)]


def wlan(s, n):
    for i, r in enumerate((5.6, 10, 14.2)):
        s.B(12, 18.6, r, -131, -49, 2.0, 255 if i < n else 82)
    s.P(12, 18.3, 1.7)


def schraeg(s):
    # etwas rechts der Mitte: Bei "wlan_aus" blieben links des Strichs sonst
    # nur Punkte von den Boegen uebrig
    s.L([(5.6, 3.2), (20.4, 18.8)], 4, f=0)
    s.L([(5.6, 3.2), (20.4, 18.8)], 1.8)


def zeichnen(n, px):
    s = Stift(px)
    P, L, B, F, R, K = s.P, s.L, s.B, s.F, s.R, s.K
    pfeil = lambda x, y, dx, dy, g=4.2, w=1.9: L([(x - dx * g - dy * g, y - dy * g - dx * g), (x, y), (x - dx * g + dy * g, y - dy * g + dx * g)], w)
    if n == "zurueck": L([(14.6, 5.4), (8, 12), (14.6, 18.6)], 2.1)
    elif n == "vor": L([(9.4, 5.4), (16, 12), (9.4, 18.6)], 2.1)
    elif n == "hoch": L([(5.4, 14.8), (12, 8.2), (18.6, 14.8)], 2.1)
    elif n == "runter": L([(5.4, 9.2), (12, 15.8), (18.6, 9.2)], 2.1)
    elif n == "menue":
        for y in (5.6, 12, 18.4):
            for x in (5.6, 12, 18.4): P(x, y, 1.75)
    elif n == "mehr":
        for x in (5.4, 12, 18.6): P(x, 12, 1.8)
    elif n == "plus": L([(12, 5), (12, 19)], 2); L([(5, 12), (19, 12)], 2)
    elif n == "minus": L([(5.6, 12), (18.4, 12)], 2)
    elif n == "zu": L([(6.8, 6.8), (17.2, 17.2)], 2); L([(17.2, 6.8), (6.8, 17.2)], 2)
    elif n == "haken": L([(5.4, 12.8), (10, 17.4), (18.8, 7.2)], 2.3)
    elif n == "suche": B(10.6, 10.6, 6.1, 0, 360, 1.8); L([(15.2, 15.2), (19.6, 19.6)], 2.1)
    elif n == "zahnrad":
        for i in range(8):
            q = np.radians(i * 45 + 22.5); L([(12 + 6 * np.cos(q), 12 + 6 * np.sin(q)), (12 + 8.4 * np.cos(q), 12 + 8.4 * np.sin(q))], 3.4)
        P(12, 12, 7.2); P(12, 12, 5.3, 0); B(12, 12, 6.2, 0, 360, 1.8); P(12, 12, 2.7); P(12, 12, 1.1, 0)
    elif n == "papierkorb":
        L([(4.8, 7), (19.2, 7)], 1.7); L([(9.2, 6.6), (9.8, 4.2), (14.2, 4.2), (14.8, 6.6)], 1.7)
        L([(6.4, 7.4), (7.3, 19), (8.6, 20.2), (15.4, 20.2), (16.7, 19), (17.6, 7.4)], 1.7); L([(10.2, 10.6), (10.5, 16.6)], 1.5); L([(13.8, 10.6), (13.5, 16.6)], 1.5)
    elif n == "ordner_neu":
        L([(20.4, 11.2), (20.4, 9.4), (18.8, 7.8), (11.6, 7.8), (9.6, 5.6), (5.2, 5.6), (3.6, 7.2), (3.6, 17), (5.2, 18.6), (12, 18.6)], 1.7)
        L([(17.6, 13.6), (17.6, 20.8)], 1.8); L([(14, 17.2), (21.2, 17.2)], 1.8)
    elif n == "kopieren": L([(15.4, 5.2), (14, 3.8), (5.6, 3.8), (4.2, 5.2), (4.2, 14), (5.6, 15.4)], 1.7); K(8.6, 8.2, 19.8, 20.2, 2.4)
    elif n == "ausschneiden":
        B(6.6, 17.4, 2.7, 0, 360, 1.7); B(17.4, 17.4, 2.7, 0, 360, 1.7); L([(8.2, 15.2), (16.6, 4)], 1.8); L([(15.8, 15.2), (7.4, 4)], 1.8)
    elif n == "einfuegen": K(5, 5.2, 19, 20.4, 2.4); R(8.4, 2.8, 15.6, 7.4, 1.6, 0); R(9, 3.2, 15, 6.8, 1.4); L([(9, 11.6), (15, 11.6)], 1.6); L([(9, 15.4), (13.4, 15.4)], 1.6)
    elif n == "umbenennen": L([(4, 19.4), (4.8, 15.4), (15.6, 4.6), (19.4, 8.4), (8.6, 19.2)], 1.8, True); L([(13.2, 7), (17, 10.8)], 1.7)
    elif n == "teilen": L([(12, 3.8), (12, 14.4)], 1.9); L([(8, 7.6), (12, 3.6), (16, 7.6)], 1.9); L([(7.4, 10.8), (5.2, 10.8), (5.2, 20), (18.8, 20), (18.8, 10.8), (16.6, 10.8)], 1.7)
    elif n == "laden": L([(12, 3.8), (12, 14.6)], 1.9); L([(7.6, 10.4), (12, 14.8), (16.4, 10.4)], 1.9); L([(4.6, 15.6), (4.6, 19.6), (19.4, 19.6), (19.4, 15.6)], 1.8)
    elif n == "speichern": L([(4.4, 5.6), (5.6, 4.4), (16, 4.4), (19.6, 8), (19.6, 18.4), (18.4, 19.6), (5.6, 19.6), (4.4, 18.4)], 1.7, True); L([(8, 19), (8, 13.4), (16, 13.4), (16, 19)], 1.6); L([(8.4, 5), (8.4, 8.6), (13.6, 8.6)], 1.6)
    elif n == "stern": L(stern(9, 3.9), 1.7, True)
    elif n == "stern_voll": F(stern(9.2, 4)); L(stern(8.8, 3.8), 1.4, True)
    elif n == "herz":
        t = np.linspace(0, 2 * np.pi, 60); h = [(12 + 8.6 * np.sin(q) ** 3, 11.6 - (7 * np.cos(q) - 2.7 * np.cos(2 * q) - 1.1 * np.cos(3 * q) - .5 * np.cos(4 * q)) * 1.02) for q in t]; F(h)
    elif n.startswith("wlan") and n[4].isdigit(): wlan(s, int(n[4]))
    elif n == "wlan_aus_alt": wlan(s, 3); schraeg(s)  # Stil „KolibriOS“, wie frueher
    elif n == "wlan_aus":
        # nur zwei Boegen, der Strich steiler: mit dreien blieben links davon
        # bloss Kruemel uebrig
        for r in (8.4, 14): B(12, 18.8, r, -136, -44, 2.0)
        L([(6, 3.4), (18.6, 20.8)], 4.8, f=0); L([(6, 3.4), (18.6, 20.8)], 1.9); P(12, 18.4, 1.9)
    elif n == "akku_rahmen": K(2.4, 7, 19, 17, 3); R(20.8, 10, 22.4, 14, .8)
    elif n == "blitz": F([(13.6, 2.6), (5.4, 13.4), (11.2, 13.4), (10, 21.4), (18.6, 10), (12.6, 10)]); L([(13.6, 3), (6, 13), (11.6, 13), (10.4, 20.8), (18, 10.4), (12.4, 10.4)], .9, True)
    elif n == "tastatur":
        K(2.6, 6, 21.4, 18.4, 3)
        for x in (6.6, 10.2, 13.8, 17.4): P(x, 10, 1.05)
        L([(8.2, 14.6), (15.8, 14.6)], 1.7)
    elif n == "mond": P(11.6, 12.2, 8.2); P(15.8, 9.2, 7.2, 0)
    elif n == "sonne":
        P(12, 12, 3.9)
        for i in range(8):
            q = np.radians(i * 45); L([(12 + 6.9 * np.cos(q), 12 + 6.9 * np.sin(q)), (12 + 9.2 * np.cos(q), 12 + 9.2 * np.sin(q))], 1.9)
    elif n in ("lautsprecher", "lautsprecher_aus"):
        F([(3.4, 9.4), (7, 9.4), (11.8, 5.2), (11.8, 18.8), (7, 14.6), (3.4, 14.6)]); L([(3.4, 9.6), (6.9, 9.6), (11.4, 5.7), (11.4, 18.3), (6.9, 14.4), (3.4, 14.4)], 1.4, True)
        if n == "lautsprecher": B(12.2, 12, 4.4, -42, 42); B(12.2, 12, 8, -42, 42)
        else: L([(15.4, 9.4), (20.6, 14.6)], 1.9); L([(20.6, 9.4), (15.4, 14.6)], 1.9)
    elif n in ("schloss", "schloss_offen"):
        R(5.5, 10.5, 18.5, 20.2, 2.8); d = 0 if n == "schloss" else 6.4
        B(12 + d, 9.2, 3.9, 180, 360, 1.9); L([(8.1 + d, 9.2), (8.1 + d, 11)], 1.9)
        if not d: L([(15.9, 9.2), (15.9, 11)], 1.9)
    elif n in ("glocke", "glocke_aus"):
        L([(5.2, 16.8), (18.8, 16.8)], 1.8); B(12, 10, 5.4, 180, 360); L([(6.6, 10), (6.6, 13.4), (5.2, 16.6)]); L([(17.4, 10), (17.4, 13.4), (18.8, 16.6)]); B(12, 18.4, 2.1, 15, 165); L([(12, 3), (12, 4.4)])
        if n == "glocke_aus": schraeg(s)
    elif n == "uhr": B(12, 12, 8.4, 0, 360, 1.7); L([(12, 7), (12, 12), (15.4, 13.8)], 1.8)
    elif n == "kalender": K(4, 5.4, 20, 19.8, 3); L([(4.4, 10), (19.6, 10)], 1.7); L([(8.4, 3.4), (8.4, 6.4)]); L([(15.6, 3.4), (15.6, 6.4)])
    elif n == "start": F([(7.4, 4.8), (7.4, 19.2), (19, 12)]); L([(7.6, 5.2), (7.6, 18.8), (18.6, 12)], 1.8, True)
    elif n == "pause": R(6.2, 4.8, 10, 19.2, 1.4); R(14, 4.8, 17.8, 19.2, 1.4)
    elif n == "stopp": R(5.4, 5.4, 18.6, 18.6, 2.6)
    elif n in ("naechster", "voriger"):
        m = (lambda p: [(24 - x, y) for x, y in p]) if n == "voriger" else (lambda p: p)
        for x in (3.8, 10.8): F(m([(x, 6), (x, 18), (x + 7.6, 12)])); L(m([(x + .2, 6.4), (x + .2, 17.6), (x + 7.2, 12)]), 1.2, True)
        L(m([(20, 6.4), (20, 17.6)]), 2)
    elif n == "zufall":
        L([(3.4, 7), (7.4, 7), (15, 17), (19.6, 17)]); L([(3.4, 17), (7.4, 17), (9.4, 14.4)]); L([(12.8, 9.8), (15, 7), (19.6, 7)]); L([(17.4, 4.6), (20, 7), (17.4, 9.4)]); L([(17.4, 14.6), (20, 17), (17.4, 19.4)])
    elif n == "wiederholen":
        L([(4.6, 11.4), (4.6, 9.2), (6.8, 7), (18.6, 7)]); L([(15.8, 4.2), (18.8, 7), (15.8, 9.8)]); L([(19.4, 12.6), (19.4, 14.8), (17.2, 17), (5.4, 17)]); L([(8.2, 14.2), (5.2, 17), (8.2, 19.8)])
    elif n in ("aktualisieren", "drehen"):
        B(12, 12, 7.6, -160, -20); B(12, 12, 7.6, 20, 160); L([(19.6, 4.8), (19.4, 9.2), (15, 9)]); L([(4.4, 19.2), (4.6, 14.8), (9, 15)])
        if n == "drehen": P(12, 12, 1.9)
    elif n == "neustart": B(12, 12.6, 7, -28, 262); L([(18.9, 4.6), (18.9, 9.2), (14.3, 9.2)])
    elif n == "aus": B(12, 12.8, 7.4, -58, 238); L([(12, 3.8), (12, 11.6)], 1.9)
    elif n == "info": B(12, 12, 8.6, 0, 360, 1.7); P(12, 8.1, 1.2); L([(12, 11.6), (12, 16.2)], 1.9)
    elif n == "warnung": L([(12, 4), (20.8, 19), (3.2, 19)], 1.8, True); L([(12, 9.6), (12, 13.4)], 1.9); P(12, 16.3, 1.15)
    elif n == "frage": B(12, 12, 8.6, 0, 360, 1.7); B(12, 9.8, 2.6, 180, 390, 1.7); L([(14.2, 11.1), (12, 12.6), (12, 13.6)], 1.7); P(12, 16.6, 1.1)
    elif n == "thermometer": L([(9.4, 13.6), (9.4, 6), (12, 3.6), (14.6, 6), (14.6, 13.6)], 1.7); B(12, 16.8, 4, -52, 232, 1.7); P(12, 16.8, 2.2); L([(12, 9), (12, 16)], 1.8)
    elif n == "wind": L([(3.4, 9.6), (13, 9.6)]); B(13, 7.2, 2.4, -140, 90); L([(3.4, 13.2), (18, 13.2)]); B(18, 10.8, 2.4, -140, 90); L([(6, 16.8), (12.6, 16.8)]); B(12.6, 18.8, 2, -90, 130)
    elif n == "tropfen": L([(12, 3.6), (7, 10.6)]); L([(12, 3.6), (17, 10.6)]); B(12, 14, 6, -34, 214)
    elif n == "ort": B(12, 9.8, 6.2, 150, 390); L([(6.6, 12.9), (12, 20.8), (17.4, 12.9)]); P(12, 9.8, 2.2)
    elif n == "karte": L([(3.8, 6.4), (9.4, 4.2), (14.6, 6.4), (20.2, 4.2), (20.2, 17.6), (14.6, 19.8), (9.4, 17.6), (3.8, 19.8)], 1.7, True); L([(9.4, 4.6), (9.4, 17.4)], 1.5); L([(14.6, 6.6), (14.6, 19.4)], 1.5)
    elif n == "telefon": K(6.6, 3, 17.4, 21, 2.8); L([(10.6, 18), (13.4, 18)], 1.5)
    elif n == "monitor": K(3, 4.8, 21, 16.6, 2.4); L([(8.6, 20.2), (15.4, 20.2)])
    elif n == "maus": K(6.6, 3.4, 17.4, 20.6, 5.2); L([(12, 7), (12, 10)], 1.8)
    elif n == "stift": L([(4, 20), (5, 15.4), (16, 4.4), (19.6, 8), (8.6, 19)], 1.8, True)
    elif n == "radierer": L([(9.6, 19.4), (4.2, 14), (13.6, 4.6), (20, 11), (11.6, 19.4)], 1.8, True); L([(8.8, 9.4), (15.2, 15.8)], 1.7); L([(9.6, 19.6), (20, 19.6)], 1.7)
    elif n == "eimer": L([(11.4, 3.8), (19, 11.4), (11.4, 19), (3.8, 11.4)], 1.8, True); F([(5, 11.4), (17.8, 11.4), (11.4, 17.8)]); P(20.4, 17.6, 1.9); L([(20.4, 14.2), (20.4, 17)], 1.4)
    elif n == "pipette": L([(4.2, 19.8), (5, 16.2), (13, 8.2), (15.8, 11), (7.8, 19)], 1.7, True); L([(11.6, 6.8), (17.2, 12.4)], 2); L([(14.6, 9.4), (18, 6)], 5)
    elif n in ("rueckgaengig", "wiederherstellen"):
        m = (lambda p: [(24 - x, y) for x, y in p]) if n == "wiederherstellen" else (lambda p: p)
        t = np.radians(np.linspace(-90, 90, 24)); L(m([(4.4, 8.6), (14, 8.6)] + [(14 + 5 * np.cos(q), 13.6 + 5 * np.sin(q)) for q in t] + [(8.4, 18.6)])); L(m([(8, 4.8), (4.2, 8.6), (8, 12.4)]))
    elif n in ("vollbild", "verkleinern"):
        for sx, sy in ((1, 1), (-1, 1), (1, -1), (-1, -1)):
            f = lambda x, y: (12 + sx * x, 12 + sy * y)
            L([f(8, 3), f(8, 8), f(3, 8)] if n == "vollbild" else [f(3, 8), f(3, 3), f(8, 3)], 1.9)
    elif n == "link":
        for a in (0, 1):
            m = (lambda p: [(24 - x, 24 - y) for x, y in p]) if a else (lambda p: p)
            L(m([(10.4, 13.6), (8.8, 12), (8.8, 9.8), (13.6, 5), (15.8, 5), (19, 8.2), (19, 10.4), (16.2, 13.2)]))
    elif n == "qr":
        for x, y in ((4, 4), (14, 4), (4, 14)): K(x, y, x + 6, y + 6, 1, 1.7); P(x + 3, y + 3, 1.2)
        for x, y in ((14.4, 14.4), (17.4, 17.4), (20, 14.4), (14.4, 20), (20, 20)): R(x - 1, y - 1, x + 1, y + 1, .3)
    elif n == "funk": P(12, 12, 2.1); [B(12, 12, r, a - 38, a + 38) for r in (5.6, 9.4) for a in (0, 180)]
    elif n == "sd":
        L([(6, 5.2), (7.2, 4), (14, 4), (18, 8), (18, 18.8), (16.8, 20), (7.2, 20), (6, 18.8)], 1.7, True)
        for x in (9.2, 12): L([(x, 7), (x, 9.4)], 1.6)
    elif n == "chip":
        K(6.6, 6.6, 17.4, 17.4, 2.4); R(9.9, 9.9, 14.1, 14.1, 1)
        for q in (9.4, 14.6):
            L([(q, 3.4), (q, 5.4)], 1.6); L([(q, 18.6), (q, 20.6)], 1.6); L([(3.4, q), (5.4, q)], 1.6); L([(18.6, q), (20.6, q)], 1.6)
    elif n == "palette":
        t = np.radians(np.linspace(38, 322, 40))
        L([(12 + 8.6 * np.cos(q), 12 + 8.6 * np.sin(q)) for q in t] + [(16.6, 8.6), (13.6, 11), (14.2, 14.2), (17.4, 15)], 1.8, True)
        for x, y in ((8, 9), (12, 6.9), (7.4, 13.6), (10.8, 16.8)): P(x, y, 1.35)
    elif n == "welt":
        B(12, 12, 8.6, 0, 360, 1.7); L([(3.6, 12), (20.4, 12)], 1.6)
        t = np.radians(np.linspace(0, 360, 60)); L([(12 + 3.9 * np.cos(q), 12 + 8.6 * np.sin(q)) for q in t], 1.6)
    elif n == "bild": K(3.6, 5, 20.4, 19, 2.8); P(8.6, 9.8, 1.6); L([(4.4, 17), (9.4, 13.4), (12, 15.4), (16, 11.2), (19.8, 14.8)], 1.7)
    elif n == "ordner": L([(3.6, 7.2), (5.2, 5.6), (9.6, 5.6), (11.6, 7.8), (18.8, 7.8), (20.4, 9.4), (20.4, 17), (18.8, 18.6), (5.2, 18.6), (3.6, 17)], 1.7, True)
    elif n == "datei": L([(6, 4.8), (7.2, 3.6), (13.8, 3.6), (18, 7.8), (18, 19.2), (16.8, 20.4), (7.2, 20.4), (6, 19.2)], 1.7, True); L([(9.4, 11.6), (14.6, 11.6)], 1.6); L([(9.4, 15.4), (13, 15.4)], 1.6)
    elif n == "note": P(7.4, 17.4, 2.9); P(16.8, 15.6, 2.9); L([(9.6, 17), (9.6, 6), (19, 4), (19, 15.2)], 1.8); L([(9.6, 9), (19, 7)], 1.8)
    elif n == "loeschen": L([(8.6, 5.8), (20.4, 5.8), (20.4, 18.2), (8.6, 18.2), (3.2, 12)], 1.7, True); L([(11.6, 9.4), (16.8, 14.6)], 1.7); L([(16.8, 9.4), (11.6, 14.6)], 1.7)
    elif n == "eingabe": L([(19.4, 6), (19.4, 13.4), (5.4, 13.4)], 1.9); L([(9.6, 9.2), (5.2, 13.4), (9.6, 17.6)], 1.9)
    elif n == "umschalt": L([(12, 4.2), (19.6, 12), (15.4, 12), (15.4, 19.4), (8.6, 19.4), (8.6, 12), (4.4, 12)], 1.7, True)
    elif n == "rechner":
        K(4.6, 3.4, 19.4, 20.6, 3); R(7.6, 6.2, 16.4, 9.6, 1)
        for y in (13, 17):
            for x in (8.4, 12, 15.6): P(x, y, 1.25)
    elif n == "wuerfel": L([(12, 3.2), (19.8, 7.6), (19.8, 16.4), (12, 20.8), (4.2, 16.4), (4.2, 7.6)], 1.8, True); L([(4.4, 7.7), (12, 12), (19.6, 7.7)], 1.8); L([(12, 12), (12, 20.6)], 1.8)
    elif n == "zeitung":
        L([(17, 8), (20.6, 8), (20.6, 17.6), (18.8, 19.4), (17, 17.6)], 1.7); K(3.4, 4.6, 17, 19.4, 1.8); R(6.2, 7.4, 10.4, 11.4, .6)
        L([(12.6, 8.2), (14.4, 8.2)], 1.5); L([(12.6, 11), (14.4, 11)], 1.5); L([(6.6, 14), (14.2, 14)], 1.5); L([(6.6, 16.6), (12, 16.6)], 1.5)
    elif n == "konsole": K(3, 4.6, 21, 19.4, 3); L([(7, 9), (10.4, 12), (7, 15)], 1.9); L([(12.6, 15.2), (16.8, 15.2)], 1.9)
    elif n == "karten":
        L([(9, 4.6), (4.6, 5.8), (3.4, 7.8), (6, 17.4)], 1.7); K(9.4, 4.4, 20, 19.6, 2.2); F([(14.7, 8), (17.6, 12), (14.7, 16), (11.8, 12)])
    elif n == "schlange": L([(4, 17.6), (9.6, 17.6), (11.4, 15.8), (11.4, 9), (13.4, 7), (18.2, 7)], 3.6); P(18.6, 7, 2.9); P(19.2, 6.4, .8, 0); L([(4, 17.6), (4, 14)], 3)
    elif n == "mine":
        P(12, 12.6, 6)
        for i in range(8):
            q = np.radians(i * 45); L([(12 + 6 * np.cos(q), 12.6 + 6 * np.sin(q)), (12 + 8.8 * np.cos(q), 12.6 + 8.8 * np.sin(q))], 2)
        P(10, 10.6, 1.4, 0)
    elif n == "figur": P(12, 6.6, 3.3); R(8.2, 10, 15.8, 12, 1); F([(10.4, 11.6), (13.6, 11.6), (16, 18), (8, 18)]); R(5.8, 17.6, 18.2, 20.8, 1.3)
    elif n == "pudding": F([(8, 7.4), (16, 7.4), (18.6, 16.4), (5.4, 16.4)]); L([(8, 7.4), (16, 7.4), (18.6, 16.4), (5.4, 16.4)], 1.6, True); L([(3.4, 19.4), (20.6, 19.4)], 2.2); P(12, 4.4, 1.9)
    elif n == "lineal":
        L([(3.6, 15), (15, 3.6), (20.4, 9), (9, 20.4)], 1.8, True)
        for i in (1, 2, 3): L([(3.6 + 2.85 * i, 15 - 2.85 * i), (5.7 + 2.85 * i + (.8 if i == 2 else 0), 17.1 - 2.85 * i + (.8 if i == 2 else 0))], 1.5)
    elif n == "schluessel": B(8, 15.8, 4.2, 0, 360, 2); L([(11, 12.8), (19.6, 4.2)], 2.1); L([(16.2, 7.6), (19.2, 10.6)], 2.1)
    elif n == "wolke": P(8, 14, 4.4); P(13, 10.6, 5.4); P(17.2, 14.4, 3.9); R(4.6, 13.4, 20.4, 18.4, 2.4)
    elif n == "puls": L([(2.8, 12.6), (7.2, 12.6), (9.4, 6), (13.4, 18.6), (16, 11), (17.2, 12.6), (21.2, 12.6)], 2)
    elif n == "gitter":
        K(4, 4, 20, 20, 2.2)
        for q in (9.33, 14.67): L([(q, 4.4), (q, 19.6)], 1.5); L([(4.4, q), (19.6, q)], 1.5)
        P(6.7, 6.7, 1.1); P(12, 12, 1.1); P(17.3, 12, 1.1); P(12, 17.3, 1.1)
    elif n == "zahlen":
        for x, y, f in ((4, 4, 1), (13, 4, 0), (4, 13, 0), (13, 13, 1)):
            R(x, y, x + 7.2, y + 7.2, 1.8) if f else K(x + .8, y + .8, x + 6.4, y + 6.4, 1.4)
    elif n == "viererreihe":
        for y in (6, 12, 18):
            for x in (6, 12, 18):
                P(x, y, 2.5)
                if (x, y) not in ((6, 18), (12, 12), (18, 6)): P(x, y, 1.2, 0)
    elif n == "spiel": R(2.6, 7.2, 21.4, 17.6, 5.2); L([(8, 10.2), (8, 14.6)], 1.8, f=0); L([(5.8, 12.4), (10.2, 12.4)], 1.8, f=0); P(15, 13.8, 1.3, 0); P(17.8, 11, 1.3, 0)
    elif n == "kontrast":
        t = np.radians(np.linspace(-90, 90, 40)); B(12, 12, 8.4, 0, 360, 1.7); F([(12 + 8 * np.cos(q), 12 + 8 * np.sin(q)) for q in t])
    elif n == "aufloesen":
        for x, y in ((4.6, 4.6), (13.8, 4.6), (4.6, 13.8), (13.8, 13.8)): K(x, y, x + 5.6, y + 5.6, 1.6)
    else:
        raise KeyError(n)
    return s.maske()


def bauen(mass=4):
    tabellen, daten = [], bytearray()
    for kennung, px in ((30, 16), (31, 20), (32, 24), (33, 30)):
        px = (px * mass + 2) // 4
        t = []
        for i, n in enumerate(NAMEN):
            m = np.round(zeichnen(n, px) * 15).astype(int)
            y, x = np.nonzero(m)
            x0, x1, y0, y1 = x.min(), x.max() + 1, y.min(), y.max() + 1
            t.append((0xE000 + i, px, x0, y0, x1 - x0, y1 - y0, len(daten)))
            for z in m[y0:y1, x0:x1]:
                z = list(z) + [0]
                daten += bytes(z[j] | z[j + 1] << 4 for j in range(0, x1 - x0, 2))
        tabellen.append((kennung, px, t))
    kopf = 8 + 16 * len(tabellen)
    ab = kopf + sum(12 * len(t) for _, _, t in tabellen)
    aus, o = bytearray(b"GLAT" + struct.pack("<HH", len(tabellen), 0)), kopf
    for kennung, px, t in tabellen:
        aus += struct.pack("<BBBBHHII", kennung, px, px, 0, len(t), 0, o, 0)
        o += 12 * len(t)
    for _, _, t in tabellen:
        for c, vor, dx, dy, b, h, d in t:
            aus += struct.pack("<HBbbBBBI", c, vor, dx, dy, b, h, 0, ab + d)
    return bytes(aus + daten)


if __name__ == "__main__":
    mass = 4
    if "--mass" in sys.argv:
        i = sys.argv.index("--mass")
        mass = int(sys.argv[i + 1])
        del sys.argv[i:i + 2]
    d = bauen(mass)
    c = zlib.compressobj(9, zlib.DEFLATED, -15, 9)
    z = c.compress(d) + c.flush()
    open(sys.argv[1], "wb").write(len(d).to_bytes(4, "little") + z)
    print(len(NAMEN), "Zeichen,", len(d), "Byte, gepackt", len(z) + 4)
    if len(sys.argv) > 2:
        b = np.ones((-(-len(NAMEN) // 11) * 40, 11 * 58), np.float32)
        for i, n in enumerate(NAMEN):
            x, y = i % 11 * 58 + 4, i // 11 * 40 + 8
            for px, dx in ((24, 0), (16, 30)):
                b[y:y + px, x + dx:x + dx + px] *= 1 - zeichnen(n, px)
        im = Image.fromarray((b * 255).astype(np.uint8))
        im.resize((im.width * 2, im.height * 2), Image.BILINEAR).save(sys.argv[2])
