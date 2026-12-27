"""Auswertung des Extremtests am Board (extrem_lauf.ps1).

    python extrem_auswertung.py BOARD_LOG ERWARTUNG [AUSGABE]

Vergleicht das Board-Log mit `extrem_erwartung.txt` (vom PC-Test
desktop/tests/extrem.rs geschrieben):
* jedes Szenario hat begonnen (`EXTREM: szenario n name`),
* jeder Prüfpunkt kam an und zeigt dieselben offenen Programme und denselben
  Tastaturzustand wie der Ablauf am PC (Prüfpunkte mit „frei“: nur erreicht –
  wenig Speicher, das grosse Programm darf mit Meldung ablehnen),
* die Log-Muster jedes Szenarios stehen in seinem Abschnitt,
* die Ordnerlisten (`LISTE pfad: [...]`) stimmen,
* keine Abstürze (Guru Meditation, abort, Panik, Programm abgestürzt,
  Stapelüberlauf, Wachhund, Speicherfehler), keine ungeplanten Neustarts (Starts minus
  geplante Spielwechsel), keine hängenden Bilder (HÄNGT, ausser beim Start),
* Speicherverlauf aus den `SPEICHER`-Zeilen (intern/PSRAM: Anfang, Minimum,
  Ende, je Viertel).

Exit 0 nur, wenn alles stimmt.
"""
import re
import sys

sys.stdout.reconfigure(encoding="utf-8", errors="replace")
log_pfad, erw_pfad = sys.argv[1], sys.argv[2]
aus_pfad = sys.argv[3] if len(sys.argv) > 3 else None

zeilen = open(log_pfad, encoding="utf-8", errors="replace").read().splitlines()
erw = open(erw_pfad, encoding="utf-8").read().splitlines()

kopf = erw[0] if erw and erw[0].startswith("#") else ""
szenarien, pruef, muster, listen = {}, {}, [], []
for z in erw:
    if z.startswith("szenario "):
        n, name = z[9:].split(" ", 1)
        szenarien[int(n)] = name
    elif z.startswith("pruef "):
        n, progs, tast, frei = z[6:].split("|")
        pruef[int(n)] = (sorted(p for p in progs.split(",") if p), tast == "1", frei == "1")
    elif z.startswith("log "):
        n, m = z[4:].split("|", 1)
        muster.append((int(n), m))
    elif z.startswith("liste "):
        n, pfad, namen = z[6:].split("|", 2)
        listen.append((int(n), pfad, sorted(x for x in namen.split(",") if x)))

# Abschnitte je Szenario (Zeilenbereiche)
beginn = {}
for i, z in enumerate(zeilen):
    m = re.search(r"EXTREM: szenario (\d+) (\S+)", z)
    if m and int(m.group(1)) not in beginn:
        beginn[int(m.group(1))] = i
reihe = sorted(beginn.items(), key=lambda x: x[1])
abschnitt = {}
for k, (n, i) in enumerate(reihe):
    ende = reihe[k + 1][1] if k + 1 < len(reihe) else len(zeilen)
    abschnitt[n] = (i, ende)

fehler = []
bericht = [f"Extremtest-Auswertung: {log_pfad}", kopf]

# Speicher-Szenario: Am Board ist der Speicher begrenzt (am PC nicht). Ein
# gewöhnliches Programm, das dort sauber mit „Speicher voll“ abgelehnt wird
# (Meldung, kein Absturz anderer Programme), ist ein richtiges Ergebnis.
# Dienste („@…“) müssen immer gehen.
ABGELEHNT = re.compile(r"ABSTURZ: Programm ([^@:][^:]*): (?:program memory full|Speicher des Programms voll)|Start ([^@: ][^: ]*): System-Heap unter \d+ KB – kein Start")


def abschnitt_von(i):
    for n, (a, e) in abschnitt.items():
        if a <= i < e:
            return n
    return None


abgelehnt_zeilen = set()
abgelehnt_in = {}
for i, z in enumerate(zeilen):
    m = ABGELEHNT.search(z)
    n = abschnitt_von(i) if m else None
    if m and n is not None and szenarien.get(n, "").startswith("speicher"):
        abgelehnt_zeilen.add(i)
        abgelehnt_in.setdefault(n, []).append(m.group(1) or m.group(2))

# 1) Szenarien
fehlend = [n for n in szenarien if n not in beginn]
bericht.append(f"Szenarien: {len(szenarien)} erwartet, {len(beginn)} begonnen")
for n in fehlend:
    fehler.append(f"Szenario {n} ({szenarien[n]}) nicht begonnen")

# 2) Prüfpunkte
gesehen = {}
# „hintergrund“: Programme ohne Fenster, die noch Daten sichern (Browser nach
# dem Schliessen) – zählen nicht als offen, am letzten Prüfpunkt muss die
# Liste aber leer sein (nichts bleibt unsichtbar hängen)
hintergrund = {}
for i, z in enumerate(zeilen):
    m = re.search(r"PRUEFPUNKT (\d+) bei (\d+) ms: programme \[(.*?)\] tastatur (\d)(?: hintergrund \[(.*?)\])?", z)
    if m:
        progs = sorted(re.findall(r'"([^"]*)"', m.group(3)))
        gesehen.setdefault(int(m.group(1)), (progs, m.group(4) == "1", abschnitt_von(i)))
        hintergrund.setdefault(int(m.group(1)), sorted(re.findall(r'"([^"]*)"', m.group(5) or "")))


def sauber_abgelehnt(bp, progs, sz):
    """Board-Liste = erwartet ohne abgelehnte Programme, dafür höchstens so
    viele offene Meldungen wie Ablehnungen (Speicher-Szenario)."""
    weg = list(abgelehnt_in.get(sz, []))
    if not weg:
        return False
    rest = list(progs)
    for w in weg:
        if w in rest:
            rest.remove(w)
    ohne_meldung = [p for p in bp if p != "@meldung"]
    meldungen = len(bp) - len(ohne_meldung)
    return sorted(ohne_meldung) == sorted(p for p in rest if p != "@meldung") and meldungen <= len(weg) + progs.count("@meldung")


ok_pruef = abgelehnt_ok = 0
for n, (progs, tast, frei) in sorted(pruef.items()):
    if n not in gesehen:
        fehler.append(f"Prüfpunkt {n} fehlt")
        continue
    bp, bt, sz = gesehen[n]
    if frei or (bp == progs and bt == tast):
        ok_pruef += 1
    elif bt == tast and sz is not None and sauber_abgelehnt(bp, progs, sz):
        ok_pruef += 1
        abgelehnt_ok += 1
    else:
        fehler.append(f"Prüfpunkt {n}: Board {bp} Tastatur {int(bt)}, erwartet {progs} Tastatur {int(tast)}")
bericht.append(f"Prüfpunkte: {ok_pruef} von {len(pruef)} richtig (davon {abgelehnt_ok} mit sauber abgelehntem Programm im Speicher-Szenario)")
mit_hintergrund = [n for n, h in hintergrund.items() if h]
bericht.append(f"Prüfpunkte mit Programm im Hintergrund (ohne Fenster, sichert noch): {len(mit_hintergrund)}")
if pruef and max(pruef) in hintergrund and hintergrund[max(pruef)]:
    fehler.append(f"letzter Prüfpunkt {max(pruef)}: im Hintergrund noch {hintergrund[max(pruef)]}")

# 3) Log-Muster je Szenario
ok_muster = 0
for n, m in muster:
    if n not in abschnitt:
        fehler.append(f"Muster in Szenario {n} ({m}): Szenario fehlt")
        continue
    a, e = abschnitt[n]
    if any(re.search(m, z) for z in zeilen[a:e]):
        ok_muster += 1
    else:
        fehler.append(f"Szenario {n} ({szenarien.get(n, '?')}): Log-Muster fehlt: {m}")
bericht.append(f"Log-Muster: {ok_muster} von {len(muster)} gefunden")

# 4) Ordnerlisten
ok_listen = 0
# mehrere Listen desselben Ordners in einem Szenario (vorher/nachher):
# die k-te erwartete Liste mit der k-ten Board-Zeile vergleichen
schon = {}
for n, pfad, namen in listen:
    a, e = abschnitt.get(n, (0, 0))
    k = schon.get((n, pfad), 0)
    schon[(n, pfad)] = k + 1
    gefunden = None
    for z in zeilen[a:e]:
        m = re.search(r"LISTE (.+?): \[(.*)\]", z)
        if m and m.group(1) == pfad:
            if k == 0:
                gefunden = sorted(re.findall(r'"([^"]*)"', m.group(2)))
                break
            k -= 1
    if gefunden == namen:
        ok_listen += 1
    else:
        fehler.append(f"Szenario {n}: Liste {pfad} ist {gefunden}, erwartet {namen}")
bericht.append(f"Ordnerlisten: {ok_listen} von {len(listen)} richtig")

# 5) Abstürze, Neustarts, Hänger
ABSTURZ = {
    "Guru Meditation": r"Guru Meditation",
    "abort()": r"abort\(\) was called",
    "Rust-Panik": r"PANIK:|panicked at",
    "Programm abgestürzt": r"ABSTURZ: Programm|Absturz von",
    "Stapelüberlauf": r"[Ss]tack overflow|Stapelüberlauf",
    "Wachhund": r"[Ww]atchdog got triggered|task_wdt:",
    # Heap eines Programms lehnt eine Freigabe ab (doppelt, Extremtest 07.12.)
    "Speicherfehler": r"Speicherfehler:",
}
summe_absturz = 0
for name, mu in ABSTURZ.items():
    treffer = [z for i, z in enumerate(zeilen) if re.search(mu, z) and i not in abgelehnt_zeilen]
    summe_absturz += len(treffer)
    bericht.append(f"  {name:<30} {len(treffer)}")
    for t in treffer[:5]:
        fehler.append(f"{name}: {t.strip()[:200]}")
bericht.append(f"  {'sauber abgelehnt (Speicher voll)':<30} {len(abgelehnt_zeilen)}")
# Der Ablauf spielt nur Doom und Quake; ein anderes Spiel (Würfelwelt,
# Pudding) hiess: ein Tippen traf daneben (falsches Ergebnis)
for z in [z for z in zeilen if re.search(r"\[debug\] Spiel starten: (?!Doom|Quake)|Extremtest: unerwartetes Startziel", z)][:5]:
    fehler.append(f"ungeplantes Spiel: {z.strip()[:200]}")
# Starts zählt die Zeile des Boot-ROMs; jeder geplante Neustart kündigt sich
# vorher an (Spielstart, Umschalten auf die Spiel-Partition, Rückkehr)
# Am Guition (USB-Serial-JTAG) kann die ROM-Zeile beim Neuverbinden fehlen:
# zusätzlich die Zeile des Bootloaders (seit dem 25.12. still, dann die erste
# des Programms) zählen und das Grösste nehmen;
# jeder Reset-Grund ausser System-Reset (alle geplanten Neustarts, hw.rs),
# Einschalten und USB-Reset ist verdächtig (SW_CPU_RESET: Panik)
starts_rom = sum(1 for z in zeilen if re.match(r"rst:0x", z))
starts_bl = sum(1 for z in zeilen if re.search(r"boot: ESP-IDF .* 2nd stage bootloader", z))
starts_os = sum(1 for z in zeilen if "ESP32-OS startet …" in z)
starts = max(starts_rom, starts_bl, starts_os)
fremd_reset = [z for i, z in enumerate(zeilen) if re.match(r"rst:0x", z) and not re.search(r"SW_SYS_RESET|CHIP_USB_UART_RESET|POWERON", z)]
for z in fremd_reset[:5]:
    fehler.append(f"Reset-Grund verdächtig: {z.strip()}")
geplant = sum(1 for z in zeilen if re.search(r"\[debug\] Spiel starten: |liegt in .* – Neustar|Wechsel \w+ -> \w+ \(Neustart\)|Spieldaten nicht ladbar – zurück in den Desktop", z))
ungeplant = starts - 1 - geplant
bericht.append(f"Starts (Boot-ROM): {starts}, davon geplant {geplant} + erster Start → ungeplante Neustarts {ungeplant}")
if ungeplant != 0:
    fehler.append(f"ungeplante Neustarts: {ungeplant}")
# Hänger: nicht während ein Bildschirmfoto gesendet wird (die Schleife steht
# dafür absichtlich) und nicht in den ersten 8 s nach einem Start (Laden)
# Der Wächter meldet die Foto-Pause erst, wenn die Schleife wieder läuft:
# bis 2 s nach „gesendet“ zählt noch zum Foto
# Nach einem angekündigten Neustart (Spielwechsel) prüft das System das
# Image der Zielpartition und startet neu – die Schleife steht dann
# absichtlich bis zum Boot-ROM (Waveshare: ~1,4 s, X4 Lauf 2)
haenger, foto, foto_ende, wechsel, letzte_zeit = [], False, -10**9, False, 0
for z in zeilen:
    zeit = re.match(r"[IWE] \((\d+)\)", z)
    # Neustart auch ohne ROM-Zeile erkennen (Guition: USB-Serial-JTAG):
    # Bootloader-Zeile, erste Zeile des Programms oder Zeitstempel springt
    # zurück (Review X4)
    if re.search(r"boot: ESP-IDF .* 2nd stage bootloader|ESP32-OS startet …", z) or (zeit and int(zeit.group(1)) < letzte_zeit):
        foto, foto_ende, wechsel = False, -10**9, False
    if zeit:
        letzte_zeit = int(zeit.group(1))
    if re.search(r"\[debug\] Spiel starten: |liegt in .* – Neustar|Wechsel \w+ -> \w+ \(Neustart\)|Spieldaten nicht ladbar – zurück in den Desktop", z):
        wechsel = True
    if re.search(r"foto: BILD \d+ \d+ \d+", z):
        foto = True
    elif re.search(r"foto: BILD \d+ gesendet", z):
        foto = False
        foto_ende = int(zeit.group(1)) if zeit else foto_ende
    elif re.match(r"rst:0x", z):
        foto, foto_ende, wechsel = False, -10**9, False
    m = re.search(r"\((\d+)\) pudding_p4: HÄNGT bei Bild", z)
    if m and not foto and not wechsel and int(m.group(1)) - foto_ende > 2000 and int(m.group(1)) >= 8000 and "HÄNGT bei Bild 0:" not in z:
        haenger.append(z)
bericht.append(f"Hänger (Bild stand > 1 s, ohne Foto und Startphase): {len(haenger)}")
for t in haenger[:10]:
    fehler.append(f"Hänger: {t.strip()[:200]}")
getrennt = sum(1 for z in zeilen if z.startswith("SERIELL GETRENNT"))
bericht.append(f"Serielle Trennungen (Neustarts): {getrennt}")

# 6) Speicherverlauf
ram = []
for z in zeilen:
    m = re.search(r"SPEICHER (\d+) s Bild \d+: intern (\d+) KB \(min (\d+), Block (\d+)\), PSRAM (\d+) KB \(min (\d+)\)", z)
    if m:
        ram.append(tuple(int(x) for x in m.groups()))
if ram:
    intern = [r[1] for r in ram]
    psram = [r[4] for r in ram]
    bericht.append(f"RAM ({len(ram)} Messungen alle 30 s): intern Anfang {intern[0]} KB, min {min(intern)} KB, Ende {intern[-1]} KB, "
                   f"kleinster Block {min(r[3] for r in ram)} KB; PSRAM Anfang {psram[0]} KB, min {min(psram)} KB, Ende {psram[-1]} KB")
    v = len(ram) // 4 or 1
    for k in range(0, len(ram), v):
        teil = ram[k:k + v]
        bericht.append(f"  ab Messung {k + 1:>4}: intern min {min(r[1] for r in teil)} KB, PSRAM min {min(r[4] for r in teil)} KB")
else:
    fehler.append("keine SPEICHER-Zeilen im Log")

bericht.append("")
if fehler:
    bericht.append(f"FEHLER ({len(fehler)}):")
    bericht += [f"  - {f}" for f in fehler]
else:
    bericht.append("ERGEBNIS: alles richtig – 0 Abstürze, 0 ungeplante Neustarts, 0 Hänger, alle Prüfpunkte, Muster und Listen stimmen")
text = "\n".join(bericht)
print(text)
if aus_pfad:
    open(aus_pfad, "w", encoding="utf-8").write(text + "\n")
sys.exit(1 if fehler else 0)
