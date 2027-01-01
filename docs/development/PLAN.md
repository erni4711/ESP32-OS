# PLAN – ESP32-OS

Repo: dieser Ordner (Repo-Wurzel), Branch `esp32-os`.
Reihenfolge nach Auftrag Abschnitt 8. Jeder Punkt: **fertig, wenn …** /
**Nachweis**. Abhaken nur mit Nachweis-Zeile. Sim = PC-Simulator `esp32/sim`,
Foto = `bildschirmfoto.py` (Board) bzw. PNG aus Sim, Autopilot = eingespeiste
Touch-Ereignisse.

## 0. Vorgezogen (Auftrag 13, Reihenfolge)

Zuerst V1 und V2, dann Block E (Browser, Auftrag 13.9), danach der Rest in
Planreihenfolge. V3/V4 laufen nebenher (klein).

- [x] **V1 Touch oben links** (Auftrag 13.4) – Rohdaten des GT911 auslesen
  (Statusregister, Punktzahl, Koordinaten, Konfiguration), Ursache der
  dauerhaften Berührung bei Panel (82, 1231) finden und beheben (nicht nur
  ausblenden). Nachweis: Rohdaten-Log + Ursache in STATUS; 10 Minuten ohne
  Berührung am Board: keine einzige gemeldete Berührung (Log).
  Nachweis 22.11.: Rohdaten-Diagnose (`ESP32OS_TOUCH_ROH`) –
  `docs/nachweise/v1_gt911_konfig.txt` (GT911 Firmware 1060, 720×1280,
  Konfig v70, Schwellen 90/60, Bildrate 10 ms: unauffällig). Ursache (Code):
  Treiber esp_lcd_touch_gt911 1.2.1 schreibt 0 ins Statusregister 0x814E
  auch ohne „bereit“ – meldet der GT911 dazwischen, geht die Meldung
  verloren; war es das Loslassen, hielt der Treiber den letzten Punkt für
  immer. Behoben: eigene Abfrage in `firmware/src/touch.rs` (nur Gelesenes
  quittieren; ohne Meldung 250 ms bei gesetztem Punkt = losgelassen),
  das Ausblenden nach 60 s ist entfernt (nur noch Log-Hinweis).
  `docs/nachweise/v1_touch_10min_log.txt`: 630 s ohne Berührung, Status
  durchgehend 00, keine gemeldete Berührung, Bildschirm aus nach 120 s,
  Ruhezustand nach 420 s ohne Aufwecken. Einschränkung: In den drei
  Diagnose-Starts trat der Fehler nicht auf; die Ursache ist darum am Code
  belegt, nicht im Mitschnitt. Gegenprobe 22.11. (Auftraggeber am Board):
  2 s Finger auf die Uhr → Bildschirmfoto wurde ausgelöst, ein langer Druck
  wird also weiter erkannt (der GT911 meldet bei liegendem Finger laufend).
- [x] **V2 Einstellungen sicher speichern** (Auftrag 13.7) – Ursache des
  Verlusts in der Nacht genau belegen, beheben; Speichern über temporäre
  Datei + Umbenennen, Sicherungskopie behalten, beim Laden Rückfall auf
  Sicherung bzw. temporäre Datei. Nachweis: Stromausfall während des
  Speicherns simuliert (PC-Test an jeder Stelle des Ablaufs; Board: Reset
  mitten im Speichern), Einstellungen danach vollständig.
  Stand 22.11.: Ursachen belegt (Moduldoku `kolibri/src/libini.rs`):
  (1) Schreiben nicht atomar, (2) zwei Schreiber (Einstellungen + Uhr-
  Sicherung der Firmware) ohne Sperre auf derselben Datei/Zwischendatei,
  (3) unlesbare Datei wurde wie leer behandelt → nur der neue Schlüssel
  blieb. Behoben: Sperre über Lesen–Ändern–Schreiben, Prüfsummen-Zeile,
  `.neu` → Umbenennen, Sicherungskopie `.bak`, Laden aus der ersten gültigen
  Fassung, bei nur beschädigten Fassungen kein Überschreiben. PC-Test
  `kolibri/tests/libini.rs::absturzsicher_speichern`: Abbruch nach jedem
  der 6 Schritte, beschädigte Datei → `.bak`, 4 Schreiber gleichzeitig.
  Board-Test (`ESP32OS_STROMAUSFALL`, `firmware/src/stromtest.rs`): Neustart
  mitten im Speichern an jedem Schritt, Prüfung nach jedem Start.
  Nachweis 22.11.: `docs/nachweise/v2_board_log.txt` – Abbruch nach Schritt
  1–6: jedes Mal „Einstellungen unverändert“ (9 Einträge wie die Referenz),
  Testwert bis Schritt 4 nicht da, ab 5 vollständig („wie erwartet“). Ein
  echter Stromausfall mitten in einem Sektor-Schreibvorgang lässt sich per
  Software nicht nachstellen; dafür sorgen FATFS + Verschleissausgleich von
  ESP-IDF, und die Prüfsumme fängt einen beschädigten Inhalt ab (PC-Test).
- [x] **V3 Aufräumen** (Auftrag 13.6) – SD-Testreste (`z`, `autoboot
  (Kopie).txt`, drei Bilder in `/Screenshots`) und `C:\ns\src` löschen.
  Nachweis: Verzeichnisliste vorher/nachher.
  Nachweis 22.11.: `C:\ns\src` gelöscht (36 MB Probe-Entpackordner; danach in
  `C:\ns`: 3.11, dl, zlib-1.4, zwei Werkzeuge). SD: Test-Build
  `ESP32OS_SD_AUFRAEUMEN` – `docs/nachweise/v3_sd_log.txt`: `z`,
  `autoboot (Kopie).txt` und die Bilder in `/Screenshots` sind weg, sonst
  alles unverändert. Abweichung: Die Vorher-Liste fehlt im Log (das Board
  startete nach dem Aufspielen unbeobachtet und löschte dort schon); seither
  gibt es `bauen_flashen.ps1 -Anhalten` (Board startet erst beim Mitschnitt).
- [x] **V4 Anleitungen** (Auftrag 13.1, 13.2) in STATUS: Akkuteiler und
  Strommessung (GPIO, Widerstände, Messung); C6-Firmware-Update Schritt für
  Schritt mit Rückweg. Nachweis: Abschnitte in STATUS.
  Nachweis 22.11.: STATUS „Anleitung: Akkuanzeige und Strommessung“ (GPIO21,
  200 kΩ/100 kΩ + 100 nF, Messung in Reihe, drei Zustände) und „Anleitung:
  C6-Firmware aktualisieren“ (Sicherung per `esptool read_flash`, Rückweg
  `write_flash`; Lage der C6-Anschlüsse vorher am Schaltplan prüfen).

## A. Kernschicht

- [x] **K0 Altlasten übernehmen** – fertig, wenn Quake-Fix `4af4f06` und die
  Firmware-Änderungen aus Übergabe 4.1 auf `esp32-os` committet sind und das
  alte Repo (`konsole`) unverändert weiter baut. Nachweis:
  `cargo test --profile sim -q` + Quake-32-Bit-Langlauf grün, Firmware-Build ok.
  ✔ 21.11.: Workspace-Tests alle ok; Quake i686 alle ok, Langlauf 31 072
  Bilder, Warp bei viewsize 100/110/120 ok; `bauen_flashen.ps1 -NurBauen`
  EXIT 0 (factory 1 248 432 B, doomapp 1 633 824 B, quakeapp 1 648 528 B).
  Altes Repo unberührt. Board-Test der 4.1-Änderungen folgt mit D1 (erstes
  Flashen).
- [x] **K1 Prozess-/Speichermodell** – Programme als FreeRTOS-Tasks, eigener
  PSRAM-Heap je Programm, statisch eingelinkte Programmtabelle; Start/Ende/
  Absturz eines Programms reisst das System nicht mit. Nachweis: Sim-Test
  (Programm starten, beenden, Heap wieder frei) + Board-Log.
  ✔ 21.11.: `cargo test --profile sim -p kern` 4 + 7 ok, 30 Wiederholungen
  ohne Fehler (normal, Absturz, beenden, Speicher voll, sysfunc −1, 2. Faden,
  40 Starts ohne Leck). Board (`KERN_SELBSTTEST=1`): „K1-SELBSTTEST OK: 40
  Starts … Verlust ab Runde 2 0 B, Regionen 0, Notbelegungen 0“.
- [x] **K2 sysfuncs-Kern** – Fenster (0), Pixel/Linie/Rechteck/Text/Bild
  (1, 4, 7, 13, 38, 65, 73), Ereignisse (10, 11, 23, 40), Knöpfe (8, 17),
  Maus/Touch (37), Zeit (3, 26, 29), Prozesse (9, 18, 51), Systemfarben/Skin
  (48), Speicher (68), Datei (70/80), Exit (-1) nach `sysfuncs.txt`.
  Nachweis: Testprogramm je Gruppe im Sim, Foto mit Erwartungsbild verglichen.
  ✔ 21.11.: `kern/tests/sysfunc.rs` 4 Gruppen grün (Zeichnen/Text/Bilder mit
  Erwartungsbild `tests/erwartet/k2_zeichnen.png` + Knopf/Taste/Schliessen;
  Maus/Knopf/Maske/Minimieren; Zeit/Warten/BCD; Info 9, Speicher 68, Stil 48,
  Faden 51 mit 2. Fenster `k2_zwei_fenster.png`, 18.2/3/7/21). 10 Läufe 64 Bit
  ohne Fehler, i686 grün. Umgesetzt zusätzlich: 2, 5, 12, 14, 35, 47, 63.1,
  66, 67, 71.1. Datei 70/80 → K6 (siehe Abweichungen).
  Firmware-Build (RISC-V) EXIT 0, factory 1 301 232 B.
- [x] **K3 ksys.h-Fassung** – nativer Header ruft die Rust/C-Funktionen statt
  `int 0x40`; ein Original-KolibriOS-C-Beispiel kompiliert für RISC-V
  unverändert und läuft. Nachweis: Build-Ausgabe + Foto.
  ✔ 21.11.: `kolibri/werkzeuge/ksys_nativ.py` → „118 Systemaufrufe ersetzt“
  (ktcc-ksys.h); `kern::abi::kos_syscall`. `basic_gui.c` unverändert:
  riscv32-esp-elf-gcc 14.2 `-c` exit 0 (4504 B, offen nur kos_syscall +
  libc); i686-Test `kolibri/tests/basic_gui.rs` grün: Foto
  `k3_basic_gui.png`, Tipp auf BUTTON1 → `k3_basic_gui_pop.png`
  („POP pressed....“), Schliessen → Ende Normal. Firmware-Build EXIT 0.
- [x] **K4 Original-Look** – `.skn`-Parser (Rahmen, Knöpfe, Farben),
  Systemschriften (CHAR.MT/CHAR2.MT), Taskleisten-Grafik aus Originaldaten,
  Touch-Skalierung. Nachweis: Foto eines Fensters mit Default-Skin.
  ✔ 21.11.: Default-Skin wie KolibriOS (`data/Tupfile.lua`: DEFAULT.SKN =
  Leency/Shkvorka), `.skn` aus Original-Quellen (`kern/werkzeuge/skn_bauen.py`,
  Layout `skins/skin.inc`), Parser `kern/src/skin.rs` (Kopf links/basis/oper,
  Rahmen 1/3/1, Knöpfe, dtp-Systemfarben, Titel nach
  `draw_window_caption`). Faktor 2: Kopf 48 px, Schliessen 54×36 (= 9,3 mm).
  Tests 15+1 grün, Foto `kern/tests/erwartet/k4_shkvorka.png`; Schriften
  `char.mt`/`charUni.mt` seit K2. Firmware-Build EXIT 0.
- [x] **K5 Dirty-Rects + Compositor** – nur geänderte Bereiche neu, über die
  bestehende PPA-/Zwei-Kern-Pipeline; Vollbildspiele direkt. Nachweis:
  Messwert (Bildzeit leerer Desktop / Fenster verschieben) in STATUS.
  ✔ 21.11.: `kern/tests/schirm.rs` (Teilbild = Vollbild, Pixel 1 px²,
  Verschieben 60 000 statt 230 400 px²); Board (`ESP32OS_DESKTOP=1`):
  leer 0 Bilder gezeichnet (Compositor 0,01 ms), Fenster verschieben 55 FPS,
  Compositor 7,3 ms/Bild bei ~95 000 px, p99 14,5 ms; Foto
  `docs/nachweise/k5_board_desktop.png`. Spiele laufen weiter direkt
  (eigene `Spiel`-Implementierungen, unverändert).
- [x] **K3b basic_gui.c am Board** (Vorgabe Nutzer 21.11.: „sobald es geht“)
  – das unveränderte C-Programm ist in die Firmware eingelinkt, startet im
  Desktop am Board und reagiert auf Touch. Nachweis: Board-Foto
  (`bildschirmfoto.py`) vor/nach Tipp auf BUTTON1 + Log.
  ✔ 21.11.: ESP-IDF-Komponente `kolibri/kolibri_c`; Build
  `ESP32OS_DESKTOP=1 ESP32OS_START=basic_gui ESP32OS_AUTOPILOT=…`; Fotos
  `docs/nachweise/k3b_board_basic_gui.png` → `…_pop.png` („POP pressed....“),
  Log „[debug] mouse ev (40,40)…“ aus dem C-Programm.
- [x] **K6 Dateisystem** – SD (FAT, SDIO) + interne Partition auf
  KolibriOS-Pfade (`/sd0/…`, `/sys/…`) abgebildet, sysfunc 70 vollständig
  (lesen, schreiben, Ordner, löschen, umbenennen, Info). Nachweis: Sim-Test +
  Board-Log mit SD.
  ✔ 21.11.: `kern/src/datei.rs` (70.0–70.12, 80, 30.1/2/4/5, virtuelle
  Ordner, cp866/UTF-16/UTF-8), `kern/tests/datei.rs` grün (alle
  Unterfunktionen inkl. Start mit Parametern). Board (`KERN_DATEITEST=1`):
  „SD-Karte eingehängt: 241724 MB als /sd0/1“, „K6-SELBSTTEST OK: 0 Fehler“
  (je /sys und /sd0/1: Ordner, 20 KB schreiben/lesen gleich, umbenennen,
  Ordner lesen, löschen). Firmware alle drei Images EXIT 0.
- [x] **K7 Systembibliotheken nativ** – box_lib, libimg, proc_lib, libini
  (gleiche Schnittstelle, Umfang nach Bedarf der Programme). Nachweis: Tests je
  Bibliothek + ein Programm, das sie nutzt.
  ✔ 21.11.: Crate `kolibri`: `boxlib.rs` (edit_box, check_box, scrollbar v/h,
  progressbar, option_box, frame), `libimg.rs` + `dekoder.rs` (BMP inkl.
  RLE, PNG inkl. Adam7/16 Bit/tRNS, GIF inkl. Animation, JPEG Baseline),
  `dialog.rs` (Datei-/Farbdialog), `libini.rs`; C-Exporte mit Original-
  Namen, clayer-Header unverändert; libc-Aufsatz (fopen… → Funktion 70,
  malloc → 68). Tests: `dekoder` (17 Bilder gleich Pillow, JPEG Ø<3),
  `libini`, `boxlib_umlaute`, i686 `bibliotheken`: Original-Beispiele
  `boxlib.c` (Eingabe per Touch + Tasten, Checkbox, Schieberegler) und
  `libimg.c` (logo.png aus /sys, Alpha, Skalierung) unverändert, plus
  `test_dialog.c` (Datei „/sys/a.txt“ und Farbe #3F0000 per Touch gewählt);
  Fotos `kolibri/tests/erwartet/k7_*.png`. Firmware alle Images EXIT 0.
- [x] **K-Review** – Review-Subagent: Diff gegen PLAN + Abschnitt 9.
  ✔ 21.11.: 7 Fehler + 1 Risiko gefunden, alle behoben: Heap-Überlauf bei
  riesigen Anfragen (+ calloc), 68.20 mit fremdem Zeiger, Skin/Einhängen im
  Programm-Heap angelegt, Board-Taskende ohne Idle-Abhängigkeit (anhalten →
  Aufräumer löscht), beendete Nebenfäden sofort abgeräumt (Stapel/TCB frei),
  Bereich erst beim nächsten Durchlauf frei, kein Aufräumen mitten im Start,
  Bedingungsvariable im System-Heap. Nachweis: Tests 64/32 Bit (5×) grün inkl.
  neuem `nebenfaeden_werden_einzeln_abgeraeumt`; Board „K1-SELBSTTEST OK: 50
  Starts (davon 10 mit je 20 Nebenfäden) … Verlust ab Runde 2 0 B“.

## B. Desktop, Taskleiste, Touch, Bildschirmtastatur (Auftrag 4)

- [x] **D1 Boot in den Desktop** – Board startet direkt in den
  ESP32-OS-Desktop (Startbild „ESP32-OS“, Hintergrund, Symbole, Taskleiste,
  Info-Dialog „ESP32-OS“). Nachweis: Foto nach Kaltstart.
  ✔ 21.11.: Shell `desktop/src/shell.rs` (@start, @icon, @taskbar, @menu,
  info; Original-Symbole icons32.png), Kern: 18.22, 18.25 (Ebenen), 15/39
  (Hintergrund), Fensterliste. Standardstart = Desktop (Spiel-Startziele und
  Merker „Spiele“ ausgenommen). Board: Fotos nach Kaltstart
  `docs/nachweise/d1_board_desktop.png`, Startmenü per Touch-Autopilot
  `d1_board_menue.png`; Log „ESP32-OS-Desktop startet (@start)“, Leerlauf
  0 Bilder/s neu; „Spiele“ → Neustart in den Launcher (Log), danach wieder
  Desktop. PC: `desktop/tests/shell.rs` (Startbild, Desktop, Menü, Info,
  OK) mit Fotos `desktop/tests/erwartet/d1_*.png`.
- [x] **D2 Logische Auflösung/Skalierung** – Wahl dokumentiert (Ziel ≥ 7–8 mm
  Ziele bei ≈ 294 ppi, quer), PPA-Skalierung. Nachweis: Foto + Masse in
  STATUS.
  ✔ 21.11.: 640×360 logisch, PPA ×2 scharf; Skin-Faktor 2. Masse in STATUS
  („Bedienmasse“), Fotos `docs/nachweise/d1_board_*.png`.
- [ ] **LCD-X: native 1280×800** – Anzeige- und Touch-Geometrie sowie die
  Fenstergrössen mehrerer Desktop-Programme sowie native Render- und
  Touch-Raster für Pudding-Panik und Würfelwelt am PC vorbereitet; vorhandene
  Hintergrundbilder bleiben beim Auflösungswechsel nutzbar. Bildschirmfotos
  in nativer Grösse mit stromweiser PNG-Kodierung und Pixelvergleich am PC
  getestet. Compositor-Bildpuffer behandeln Speichermangel und setzen nach
  erfolgreicher Wiederholung ausstehende Änderungen zusammen (PC-Test).
  Experimenteller Desktop-Build auf `esp32os_a` geflasht und per Rücklesen
  geprüft: Board-Log bestätigt Start aus `0x20000` und 1280×800; nach 20 s
  meldet die Speicherwacht rund 2864 KB freien PSRAM (grösster Block 2016 KB,
  Tiefststand 857 KB). Nutzer bestätigt korrekte Darstellung und Touch sowie
  den anschliessend selbst gestarteten Spielmodus. Normale Builds bleiben bei
  640×360, die Spiele sind im Test-Build nicht auf native Auflösung umgestellt.
  Offen: Stabilität, Speicherbudget, echte Spiel-Renderer
  einschliesslich Doom/Quake und Board-Messungen von Screenshot-Stapel und
  -Geschwindigkeit.
- [x] **D3 Tippen = Klick** – Nachweis: Autopilot-Tipp öffnet Programm, Foto.
  ✔ 21.11.: Gestenerkennung `desktop/src/gesten.rs`; PC `desktop/tests/gesten.rs` (Tippen → Knopf 7 links); Board: Tipp auf Symbol öffnet Info (`docs/nachweise/d7_board_verschoben.png`).
- [x] **D4 Lang drücken = Rechtsklick/Kontextmenü** – Nachweis: Autopilot,
  Foto mit Kontextmenü.
  ✔ 21.11.: Halten ≥ 600 ms → Rechtsklick (PC: Knopf 7 mit al = 2); Kontextmenü der Shell (`shell::kontextmenue`, wiederverwendbar) am Desktop-Symbol, „Öffnen“ startet Info; Fotos `desktop/tests/erwartet/d4_kontextmenue.png`, Board `docs/nachweise/d4_board_kontextmenue.png`.
- [x] **D5 Wischen = Scrollen** – Nachweis: Autopilot in Liste, Foto vorher/
  nachher.
  ✔ 21.11.: Wischen in den ersten 300 ms → 37.7 (120 px → +10 Schritte); Dateidialog-Liste geblättert, Fotos `d5_liste_vorher.png` / `d5_liste_nachher.png`.
- [x] **D6 Zwei-Finger-Zoom** (Ereignis an Programme, Browser/Bildbetrachter)
  – Nachweis: Autopilot-Pinch, Foto.
  ✔ 21.11.: zwei Finger 100 → 200 px → Zoom ×2 beim aktiven Fenster (`sys::zoom_holen`, ESP32-OS-Erweiterung); Anwendung in B5/P2.
- [x] **D7 Titelleiste ziehen = verschieben, Doppeltipp = maximieren** –
  Nachweis: Autopilot, zwei Fotos.
  ✔ 21.11.: PC: Ziehen (+120, +40) exakt, Doppeltipp → Arbeitsfläche 640 breit, nochmal → alte Lage; Fotos `d7_verschoben.png`, `d7_maximiert.png`; Board: Titelleiste per Autopilot gezogen (`docs/nachweise/d7_board_verschoben.png`).
- [x] **D8 Bildschirmtastatur als Systemdienst** – öffnet automatisch bei
  Fokus in box_lib-Editbox (und später Browser), zusätzlich per
  Taskleistenknopf; CH-Deutsch mit ä ö ü, Sonderzeichen-Ebene. Nachweis:
  Autopilot tippt „Grüezi äöü @#“ in Editbox, Foto.
  ✔ 21.11.: `desktop/src/tastatur.rs` (@tastatur, CH-QWERTZ, Shift è é à,
  Ebene 123 mit @ # € [ ] { } \ |), Auto-Einblenden über box_lib-Fokus +
  Feldlage, Taskleistenknopf. PC `desktop/tests/tastatur.rs`: „Grüezi äöü
  @#“ per Touch getippt (`d8_tastatur.png`), Aus/Ein über Taskleiste. Board:
  Original `boxlib.c` per Menü gestartet, Tastatur erscheint von selbst,
  „hallo“ per Autopilot getippt (`docs/nachweise/d8_board_tastatur.png`).
  Browser-Hook folgt mit B6.
- [x] **D9 Kopieren/Einfügen per Kontextmenü** (Zwischenablage, sysfunc 54)
  – Nachweis: Autopilot kopiert Text von Feld A nach B, Foto.
  ✔ 21.11.: Funktion 54 im Kern (Slots, 54.1 Kopie in den Programm-Heap,
  Text-Kopf Grösse/Typ/Kodierung UTF-8), box_lib: langer Druck im Feld →
  Kontextmenü „Ausschneiden / Kopieren / Einfügen / Alles markieren“
  (`kolibri::dialog::kontextmenue`). PC `desktop/tests/ablage.rs`: „Grüezi
  Wält“ von Feld A nach B kopiert; Fotos `d9_kontextmenue.png`,
  `d9_eingefuegt.png`. Firmware-Build EXIT 0.
- [x] **D10 Touchpad-Modus** (zuschaltbar, relativer Zeiger) – Nachweis:
  Autopilot, Foto mit Zeiger an Zielposition.
  ✔ 21.11.: Gesten im Touchpad-Modus (relativ ×1,5, Tippen = Klick am Zeiger,
  Halten = Rechtsklick, Tippen + Aufsetzen = Ziehen, zwei Finger = Scrollen);
  Zeiger im Compositor (Original `arrow.cur`), 37.4/37.5/37.6/37.8
  (`kern/src/zeiger.rs`, .cur 1–32 bpp, ARGB). Schalter vorerst im Startmenü
  (Einstellungen: P3). PC `desktop/tests/touchpad.rs`: Zeiger auf 20×20-Ziel
  geführt, Klick und Rechtsklick dort, Foto `d10_touchpad.png`;
  `kern/tests/sysfunc.rs` eigener Zeiger über dem Fenster.
- [x] **D12 Absturzmeldung** (Vorgabe Nutzer 21.11.) – stürzt ein Programm
  (auch C-Code mit CPU-Ausnahme) ab, startet das Board automatisch wieder in
  den Desktop und zeigt per Touch-Dialog, welches Programm abgestürzt ist
  (Name aus RTC-/NVS-Merker, Neustartgrund Panik). Nachweis: absichtlicher
  Absturz eines C-Testprogramms am Board → Log + Foto des Dialogs.
  ✔ 21.11.: CPU-Ausnahme: `--wrap=esp_panic_handler` (`komponenten/esp32os/
  absturz.c`) legt Taskname (= Programm) + Grund im RTC-Speicher ab; nach
  dem Neustart zeigt der Desktop `@meldung`. Board: C-Test `absturz_test`
  (Schreiben auf Adresse 0) → „Store access fault“, Neustart, Log „Letzter
  Neustart nach Absturz von „absturz_test““, Foto
  `docs/nachweise/d12_board_absturz.png`. Rust-Panik/Speicher voll ohne
  Neustart: `kern::neue_abstuerze` → Meldung (PC `desktop/tests/absturz.rs`,
  `d12_meldung.png`).
- [x] **D11 Keine Taste nötig** – alle Dialoge mit Touch-Knöpfen; grep nach
  Tastenabfragen in eingebundenen Programmen ohne Touch-Ersatz = leer.
  Nachweis: grep-Ausgabe + Liste.
  ✔ 21.11.: `docs/nachweise/d11_tasten.txt` (grep + Bewertung): alle
  Tastenabfragen der eingebundenen Programme haben Touch-Ersatz
  (Bildschirmtastatur, Fensterknöpfe, Kontextmenü). Quakes y-Abfrage ist
  Pflicht in S4 (Quake kommt dort in den Desktop), Ersteinrichtung in P4.
- [x] **D-Review** – Review-Subagent.
  ✔ 21.11.: Review-Subagent (Diff gegen PLAN + Auftrag Abschn. 9), 9 Befunde
  behoben: (1) Zwischenablage Kodierung 0 = UTF-8 wie ksys.h, cp1251 lesbar;
  (2) Touchpad-Halten: früher Loslass-Klick nur bei neu aufsetzendem Finger;
  (3) Titelleiste berühren aktiviert das Fenster; (4) box_lib Ausschneiden
  ohne Markierung tut nichts; (5) Grenzen 54.2 (1 MB), 15.1 (4096², 16 MB),
  15.5 Versatz; (6) neue_abstuerze liest Zähler unter der Sperre;
  (7) Wächter im Desktop (nicht in @taskbar): meldet auch Abstürze von
  @-Diensten und startet @icon/@taskbar/@tastatur neu; (8) Zeiger-Rechtecke
  beim Wechsel/Löschen neu gezeichnet; (9) Mindestmasse ≥ 7 mm (Taskleiste
  48 px, Tasten 42 px, Kontextmenü 44 px, Tabelle in STATUS). Dabei gefunden:
  Panik-Text lag im Programm-Heap → Zugriffsfehler nach Freigabe (~50 % im
  Absturztest), jetzt im System-Heap (0/60). Tests 64 Bit + i686 grün,
  Bilder angesehen, Firmware gebaut.

## C. Dateimanager, Bildbetrachter, Einstellungen (Auftrag 5)

- [x] **P1 Dateimanager** – SD + interne Partition; kopieren, verschieben,
  löschen, umbenennen, Ordner anlegen, alles per Touch (Kontextmenü).
  Nachweis: Autopilot-Ablauf je Funktion, Fotos + Dateiliste im Log.
  ✔ 21.11.: PC `desktop/tests/dateimanager.rs` (Gesten: Ordner öffnen/Hoch,
  Kopieren SD→intern + freier Name, Verschieben SD→intern (100 KB, Inhalt
  geprüft) und innerhalb SD, Umbenennen + Neuer Ordner über die
  Bildschirmtastatur, Löschen Datei/Ordner mit Inhalt mit Rückfrage; Teilbild
  = Vollbild bei jedem Foto), Fotos `tests/erwartet/p1_*.png`. Board:
  Autopilot auf der SD (anlegen, kopieren, umbenennen, verschieben, Ordner
  mit Inhalt löschen), Dateiliste je Schritt `docs/nachweise/p1_board_log.txt`,
  Fotos `p1_board_*.png`. Dabei behoben: FatFs ohne lange Namen (LFN an,
  UTF-8), Endlosschleife bei der Namenssuche (begrenzt), Fensterebene ≥ 1
  nach Wiederherstellen nicht neu gezeichnet (Tastatur unsichtbar beim
  zweiten Einblenden, Fotos vorher/nachher).
- [x] **P1b Sprache Englisch/Deutsch** (Auftrag 12.1) – Oberfläche Englisch
  als Standard, Deutsch umschaltbar (Schalter in P3); Bestehendes nachziehen:
  Desktop, Taskleiste, Startmenü, Info, Meldungen, Dialoge (proc_lib,
  Kontextmenüs), Dateimanager. Bildschirmtastatur zusätzlich US-Layout,
  umschaltbar. Nachweis: Tests/Fotos je Sprache, Autopilot Layoutwechsel,
  Sprache nach Neustart erhalten.
  ✔ 21.11.: `kern::sprache` (`t(en, de)`), Einstellungen in
  `/sys/settings/esp32os.ini` (`desktop::konfig`, beim Start geladen, auch
  vor einer Absturzmeldung). Englisch: alle PC-Bilder neu (`d1_*`, `d4`,
  `d5`, `d8`, `d12`, `p1_*`, `k7_dialog_*`). Deutsch + US aus der ini:
  `desktop/tests/sprache.rs` (Menü/Dateimanager deutsch, „yz“ über die
  US-Belegung getippt, Layout-Taste schaltet und speichert), Fotos `p1b_*`.
  Board: Tastatur CH → Layout-Taste → US, nach Neustart US
  (`docs/nachweise/p1b_board_*.png`). Sprachwahl in der Oberfläche folgt
  mit P3 (gleiche ini, gleicher Lademechanismus).
- [x] **P2 Bildbetrachter** – JPG über Hardware-JPEG, PNG, GIF, BMP; wischen =
  nächstes Bild, Pinch-Zoom. Nachweis: Foto je Format, Autopilot wischen/
  zoomen, JPEG-Dekodierzeit (HW) in STATUS. Dazu (Auftrag 12.4): prüfen, ob
  die HW-JPEG-Einheit progressive JPEGs kann – Ergebnis in STATUS; falls
  nicht, Software-Decoder (spätestens vor B1, siehe B0b).
  ✔ 21.11.: PC `desktop/tests/bildbetrachter.rs` (Gesten: Wischen links/
  rechts, Zwei-Finger-Zoom, Verschieben im Zoom, Fit/„>“-Knöpfe, GIF
  animiert, Farbfelder geprüft), Fotos `p2_*.png`. Board (Autopilot):
  BMP/JPEG/Zoom/PNG/GIF je Foto `docs/nachweise/p2_board_*.png`, Log
  `p2_board_log.txt`: JPEG 640×480 Hardware 55,8 ms (inkl. Farbumrechnung)
  gegen Software 810 ms, Abweichung HW/SW im Mittel 0,36; progressives
  JPEG: Hardware lehnt ab (nur Baseline, Code 0x105) → B0b nötig.
  ✔ 23.11. Nachtrag (Auftrag: grosse Handyfotos nicht ablehnen): JPEG und
  PNG werden stückweise gelesen und beim Dekodieren verkleinert (JPEG 1/2,
  1/4, 1/8 in der IDCT, PNG zeilenweise gemittelt), JPEG nach EXIF gedreht;
  Faktor nach freiem Speicher. PC `kolibri/tests/verkleinert.rs` (gegen
  volles Bild und libjpeg), `desktop/tests/bildbetrachter_gross.rs`. Board
  mit echtem 12-MP-Foto (iPhone 14, CC0) per Touch: 4032×3024 → 1008×756
  in 5,9 s, progressiv 7,3 s, 48 MP 11,4 s, davon 39–45 % Lesen der SD-Karte
  (`docs/nachweise/p2_gross/`, Messwerte `p2g_messung.txt`).
  Review (Subagent, nur Diff): 5 Befunde, behoben – IHDR-Länge geprüft,
  DC-Klasse > 16 = Formatfehler (Tests in `verkleinert.rs`), kleiner Weg
  nur wenn Datei + Bild passen, Speicherrahmen auch nach grösstem freiem
  Block, Drehung im Titel aus EXIF statt geraten; danach Board-Lauf 5.
- [x] **P3 Einstellungen** – Helligkeit, Lautstärke, Akku, Datum/Uhrzeit
  (manuell + NTP), Touch (inkl. Touchpad-Modus), Hintergrundbild,
  Speicherplatz; WLAN-Seite folgt in W. Nachweis: Autopilot je Seite, Foto,
  Wert nach Neustart erhalten (NVS).
  ✔ 21.11.: Programm „einstellungen“ (Kacheln: Anzeige, Ton, Akku, Datum &
  Zeit, Touch, Hintergrund, Speicher, Sprache), Werte in
  `/sys/settings/esp32os.ini`. PC `desktop/tests/einstellungen.rs`: jede
  Seite per Gesten bedient, ini geprüft, Hintergrundbild über den
  Dateidialog, Neustart nachgestellt (`konfig::laden`) → alle Werte wieder
  da; Fotos `p3_*.png`. Board: Autopilot + Neustart, Werte im Boot-Log
  erhalten (`docs/nachweise/p3_board_log.txt`, Fotos `p3_board_*.png`),
  Speicherplatz echt (SD 504 MB = Pi-Bootpartition, intern < 1 MB).
  Dabei behoben: Uhr stellen am Board über `settimeofday` (vorher nur RAM-
  Korrektur, nach Neustart weg); Tipps gingen verloren, solange nach einem
  „alles neu zeichnen“ `@icon` rund 0,8 s zeichnete (Symbole jetzt
  zwischengespeichert, Verlauf in Bändern; Uhr stellen zeichnet nicht mehr
  alles neu); Autopilot übernimmt je Bild höchstens einen Eintrag.
- [x] **P4 Ersteinrichtung per Touch** – beim ersten Start WLAN + Uhrzeit
  einrichten. Nachweis: Autopilot nach NVS-Löschen, Fotos.
  WLAN-Schritt folgt mit W3 (Abweichung), bis dahin Sprache, Tastatur, Uhr.
  ✔ 21.11.: Programm „ersteinrichtung“ (Sprache → Tastatur → Datum & Uhrzeit
  → Fertig), von `@start` gestartet, solange `setup=1` fehlt. PC
  `desktop/tests/ersteinrichtung.rs` (frisches /sys, per Gesten Deutsch, US,
  Jahr + 1, Fertig → ini geprüft, danach kein Assistent), Fotos `p4_*.png`.
  Board: Einstellungen gelöscht (`ESP32OS_ERSTEINRICHTUNG=1`) → Assistent
  startet, Autopilot bis „Fertig“, Fotos `docs/nachweise/p4_board_*.png`;
  normale Firmware nach Neustart: „schon erledigt“ (`p4_board_log.txt`).
- [x] **P6 Screenshot** (Auftrag 12.3) – per Taskleiste oder Geste ein
  Bildschirmfoto als PNG auf die SD-Karte. Nachweis: Autopilot, PNG von der
  SD als Nachweis, Dateiliste im Log.
  ✔ 22.11.: PNG-Kodierer nativ (`kolibri::kodierer`: Deflate mit LZ77 +
  festen Huffman-Codes, Rundreise-Test, Pillow liest es, 640×360-Oberfläche
  ≈ 9–25 KB). `@screenshot` über Startmenü oder langen Druck auf die Uhr der
  Taskleiste; Datei `/sd0/1/Screenshots/ESP32-OS_<Datum>_<Zeit>.png`,
  zurückgelesen und dekodiert. PC `desktop/tests/bildschirmfoto.rs` (beide
  Wege, Pixelvergleich, Menü nicht im Bild), Foto `p6_screenshot.png`.
  Board: Screenshot per Autopilot, Dateiliste im Log, im Bildbetrachter
  geöffnet (`docs/nachweise/p6_board_*`). Dabei behoben: statischer Mutex
  im Programm-Heap (Absturz, s. STATUS), klemmender Touch.

## D. WLAN Wi-Fi 6 (Auftrag 6)

- [x] **W0 Geheimnisse** (Auftrag 12.6) – WLAN-Testpasswort nur in einer
  lokalen Datei (in `.gitignore`), keine Passwörter/Schlüssel im Repo oder in
  Commits, HTTPS-Zertifikatsprüfung nie abgeschaltet. Nachweis:
  `.gitignore`-Eintrag, grep über Repo und `git log -p` ohne Treffer (vor
  jedem Commit in D/E und vor O8 wiederholen).
  Nachweis: `docs/nachweise/w0_geheimnisse.txt` – `wlan.local` ignoriert,
  `werkzeuge/geheimnis_pruefen.py` 0 Treffer (878 Dateien, 68 Commits),
  Board-Logs vor dem Lesen per `werkzeuge/log_schwaerzen.py` geprüft; die
  SSID-Ausgabe von esp_hosted (eh_wifi, Info) abgeschaltet.
- [x] **W1 esp_hosted + esp_wifi_remote** auf dem P4, SDIO zum C6. Nachweis:
  Boot-Log „Transport up“.
  Nachweis: `docs/nachweise/w1_board_log.txt` – SDIO 4 Bit 40 MHz, C6
  erkannt, „Transport zum C6 bereit, WLAN gestartet in 2066 ms“, verbunden
  in 4,7 s mit IP (esp_hosted 3.1.0, esp_wifi_remote 1.6.5).
- [x] **W3 Netze suchen + verbinden per Touch** (dazu der WLAN-Schritt der
  Ersteinrichtung aus P4) (WPA2/WPA3, 802.11ax
  2,4 GHz). Nachweis: Autopilot in Einstellungen, Foto, Log mit PHY-Modus HE.
  Nachweis: PC `desktop/tests/wlan.rs` (Suchen, WEP abgelehnt, falsches
  Passwort, Bildschirmtastatur, verbunden + gemerkt, Blättern, Trennen,
  Vergessen) und `ersteinrichtung.rs` (WLAN-Schritt); Board-Autopilot:
  `w3_board_liste.png`, `w3_board_passwort.png`, `w3_board_verbunden.png`,
  Log „verbunden … PHY 802.11ax (HE)“ (siehe Abweichung „W3 PHY-Modus“).
- [x] **W3b Uhrzeit per NTP** (aus P3 verschoben, braucht WLAN) – in
  Einstellungen „Datum & Zeit“ automatisch stellen. Nachweis: Log NTP-
  Abgleich, Foto.
  Nachweis: Board-Log „NTP: Uhr gestellt – 22.11.2026 02:29:35 Ortszeit“
  (`w1_board_log.txt`, `w4_board_log.txt`), Taskleiste 02:33 auf
  `w6_board_taskleiste.png`; PC `w3b_zeit.png` (Schalter „Internetzeit“,
  ini `ntp=0/1`).
- [x] **W4 Bekannte Netze speichern + automatisch wiederverbinden** (auch nach
  Neustart). Nachweis: Neustart-Log „verbunden“ ohne Eingabe.
  Nachweis: `docs/nachweise/w4_board_log.txt` – normaler Build, Neustart:
  „1 bekannte Netze“ → „automatischer Versuch“ → „verbunden in 4537 ms“;
  PC `kern/tests/wlan.rs` (Abbruch → Wiederverbinden, Trennen von Hand hält an).
- [x] **W6 Signalstärke in der Taskleiste**. Nachweis: Foto.
  Nachweis: `docs/nachweise/w6_board_taskleiste.png` (4 Balken, verbunden);
  Antippen öffnet Einstellungen → WLAN.
- [x] **W7 Transportpuffer im PSRAM** (`ESP_HOSTED_MEMPOOL_PREFER_SPIRAM`).
  Nachweis: sdkconfig + freier interner RAM vorher/nachher in STATUS.
  Nachweis: `docs/nachweise/w7_speicher.txt` – vorher 5 KB intern frei,
  „mempool OOM“, C6-Antworten verloren; nachher 17–20 KB frei im Betrieb,
  Bildpuffer unverändert (siehe Abweichung „W7 vor W1“).
- [x] **W8 iperf-Durchsatz** gemessen. Nachweis: Werte TCP/UDP in STATUS.
  Nachweis: `docs/nachweise/w8_durchsatz.txt` – TCP 11,6 (PC→Board) /
  9,8 Mbit/s (Board→PC), UDP 24,6 / 24,3 Mbit/s (eigenes Werkzeug statt
  iperf, siehe Abweichung).
- [x] **W9 KolibriOS-Netzwerk auf lwIP** (sysfunc 75 Sockets, 76/77,
  network-/http-Bibliothek nativ). Nachweis: KolibriOS-Netzwerk-C-Programm
  (z. B. Downloader) lädt Datei.
  Nachweis: `docs/nachweise/w9_board_log.txt` – `http_tcp_demo.c`
  (libc.obj-Beispiel, unverändert) löst kolibrios.org auf, verbindet, holt
  den Anfang der Antwort („HTTP/1.1 200 OK“, ein `recv` mit 512 Byte),
  endet sauber; `netz_laden.c` (eigenes Programm gegen dieselbe
  KolibriOS-API) lädt die Seite vollständig (6 Empfänge, 5247 Byte =
  Content-Length) und speichert sie unter `/rd/1/laden.html`. Funktionen 74
  (Geräte), 75 (Sockets, `kern::netz` auf `std::net`/lwIP), 76 (IPv4:
  Adresse, Maske, Gateway, DNS); network.obj nativ (`kolibri::netzwerk`);
  PC-Tests `kern/tests/netz.rs` + `netzwerk::tests` (64 Bit und i686).
  Siehe Abweichung „W9 http.obj, Funktion 77“.
- [x] **W-Review** – Review-Subagent.
  Nachweis: Review-Subagent 22.11. (Diff W0–W9 gegen PLAN und Auftrag 9);
  Befunde behoben in Commit `95fe94e` (Wettlauf Wiederverbinden/Verbinden
  von Hand, Socket-Leck beim Zwangsbeenden, Details Funktion 74/75/76),
  Rest als Abweichungen „W9 Funktion 74/76 teilweise“, „W3 WPA3“.
- [x] **U1 Updates über WLAN** (Auftrag 12.7, nach Block D; 13.3: Nachweis
  mit lokalem HTTPS-Testserver am PC, Test-Zertifikat nur im Test-Build,
  normaler Build prüft weiter gegen GitHub; kein Release, kein Push – der
  echte Release erst in O8 mit OK) – Einstellungen
  „Nach Updates suchen“: neueste Version vom GitHub-Release über HTTPS
  (Zertifikatsprüfung an), Prüfsumme prüfen, in den OTA-Platz schreiben,
  Neustart; Versionsnummer unter „Info“. Nachweis: Log Update a→b, Foto
  Info, Rückfall bei absichtlich defektem Abbild (Rollback aus B0).
  Stand 22.11.: Code fertig, Abschluss wartet auf O8 (Release, nur mit
  deinem OK). Belegt (`docs/nachweise/u1_board_log.txt`): HTTPS zu
  api.github.com mit Zertifikatsprüfung (404, noch kein Release),
  abgelaufenes und selbst signiertes Zertifikat abgelehnt, fremde Datei als
  Abbild abgelehnt (Kopfprüfung), Startplatz unverändert; PC: Einstellungen
  → System (Suchen, Installieren, Fortschritt), Versionsvergleich,
  Release-JSON nur mit HTTPS-Adressen. Offen bis O8: Update a→b am Board
  und Rückfall mit absichtlich defektem Release-Abbild.
  ✔ 23.11.: Board mit Version „0.9 (U1-Test)“ per Touch (Einstellungen →
  System → Nach Updates suchen → Installieren): GitHub-Release v1.0 über
  HTTPS gefunden (HTTP 200), nach esp32os_b geladen und geprüft, Neustart,
  „esp32os_b als gültig markiert (war in Prüfung)“, WLAN wieder verbunden;
  esp32os_b danach ausgelesen: SHA-256 gleich esp32os.bin des Releases
  (`docs/nachweise/u1/`, `u1_update.txt`). Rückfall mit defektem
  Release-Abbild: Abweichung „U1, Rückfall ohne defektes Release“.

## E. Browser (Auftrag 5)

- [x] **B0 Flash neu aufteilen** (Auftrag 12.5, vor B1) – vorher alle Daten
  auf dem Board sichern (Würfelwelt-Welt, NVS-Spielstände, Einstellungen),
  danach zurückspielen; Platz für OTA (zwei App-Plätze) mit automatischem
  Zurückspringen, wenn die neue Version nicht startet (Rollback). Nachweis:
  Prüfsummen der Sicherung vorher/nachher gleich, Partitionstabelle, Log
  Rollback-Test.
  ✔ 22.11. (vorgezogen vor D: die App-Partition war zu 96 % voll, das WLAN
  passte nicht): Sicherung des ganzen Flashs zweimal, gleich (SHA-256),
  WAD/PAK im Abzug byte-gleich mit den PC-Dateien, NVS gültig
  (`docs/nachweise/b0_sicherung_pruefung.txt`). Neue Tabelle
  (`firmware/partitions.csv`): esp32os_a/esp32os_b (OTA, je 5,9 MB),
  doomapp/quakeapp (je 2 MB, Desktop-Code nicht mehr hineingelinkt: 1,7 MB),
  daten 16 MB; nvs unverändert. Alte Daten-FAT ausgepackt + DOOM1.WAD in
  ein neues Abbild (Gegenprobe SHA-256, `b0_daten_abbild.txt`); PAK vom
  Board roh auf die SD gerettet (CRC32 = PC-Datei). Nachher: Einstellungen,
  Würfelwelt, Uhr da; Doom (WAD aus /daten) 54,9 FPS; Quake (PAK von der
  SD) läuft; Rollback-Test: defektes Abbild in esp32os_b → Bootloader
  startet wieder esp32os_a („Rollback: esp32os_b ungültig“,
  `b0_board_log.txt`).
- [x] **B0b Progressive JPEGs** (Auftrag 12.4) – falls die HW-JPEG-Einheit
  sie nicht kann (Ergebnis P2): Software-Decoder. Nachweis: progressives
  Testbild dekodiert, Foto.
  ✔ 22.11.: eigener Decoder (`kolibri::dekoder`) kann SOF2 (Spektralauswahl,
  schrittweise Näherung, EOB-Läufe, Restart). PC: 4 progressive Testbilder
  wie Pillow/libjpeg (Mittel 0,02–0,09, wie Baseline); Board
  `docs/nachweise/b0b_board_progressiv.png`, Log `b0b_board_log.txt`:
  640×480 in 888 ms, pixelgleich mit dem Baseline-Foto.

- [x] **B1 NetSurf portiert** (Framebuffer-Frontend oder KolibriOS-Port, Wahl
  in STATUS) und rendert lokale HTML-Seite. Nachweis: Foto.
  Wahl: Upstream-NetSurf 3.11 mit Framebuffer-Frontend (STATUS „Nacht
  22.11.“; im KolibriOS-Repo gibt es nur einen Lader für ein fertiges
  x86-Programm, keine Quellen). Erst A6 vorgezogen (Abweichung „B1
  zurückgestellt“), am Morgen des 22.11. begonnen:
  Teil 1 ✔ Quellen per `esp32/netsurf/werkzeuge/quellen_holen.py`
  (`netsurf-all-3.11.tar.gz`, SHA-256 geprüft, generierte Dateien ohne
  make/gperf); Crate `esp32/netsurf` übersetzt libwapcaplet,
  libparserutils, libhubbub, libcss, libdom (Quelllisten aus den
  Upstream-Makefiles); `cargo test -p netsurf` (64 Bit und i686): HTML →
  DOM (auch fehlerhaftes HTML repariert), CSS geparst.
  Teil 2 ✔ NetSurf-Kern für den PC übersetzt (content, Fetcher data/
  resource/about/file, Handler HTML/CSS/Text/BMP/ICO/GIF, utils, desktop;
  ohne curl/JavaScript), dazu libnsutils, libutf8proc, libnsbmp, libnsgif,
  zlib 1.4 (zlib.net, SHA-256 wie veröffentlicht); iconv-Ersatz auf den
  Codecs von libparserutils (`netsurf/c/iconv.c`), POSIX-Header für die
  MSVC-Laufzeit (`netsurf/compat`). Tests (64 Bit und i686): URLs wie im
  Browser (auflösen, IDNA/Punycode), Zeichensätze (ISO-8859-1/-5,
  Windows-1252, nicht Darstellbares als `&#x…;`).
  Teil 3 (begonnen) ✔ libnsfb (Kern, Plotter, RAM-Fläche; Test: Rechteck
  und Linie in den Speicher gezeichnet, 64 Bit und i686) ✔ Framebuffer-
  Frontend übersetzt (gui, fbtk, interne Schrift); Schrift aus
  `glyph_data` mit dem Upstream-Werkzeug, 30 Symbole wie
  `tools/convert_image.c` (Python statt libpng), symbolische Links des
  Archivs als Kopie, getopt_long-Ersatz (`netsurf/c/getopt.c`).
  ✔ Messages (en, de) aus FatMessages (perl, wie upstream) ✔ Prüflauf ohne
  Bildschirm: das unveränderte Frontend lädt eine Seite in die Prüf-Fläche
  „probe“ (`netsurf/c/probe_lauf.c`), 64 Bit und i686 –
  `esp32/netsurf/tests/erwartet/b1_pc_seite.png`: Werkzeugleiste,
  Adresszeile, roter 200×100-Block, blaue Überschrift, Text, deutsche
  Statuszeile „Fertiggestellt“.
  Teil 4 (PC, 22.11. abends) ✔ Programm-Modus auf 32 Bit
  (`netsurf/compat/ns_programm.h`): malloc & Co. und strdup aus dem Heap
  des Programms, exit() beendet nur das Programm; QuickJS holt seinen
  Speicher über JS_NewRuntime2 ✔ Neustart: alle beschreibbaren statischen
  Daten der NetSurf-Bibliotheken liegen in einem Abschnitt (PC: .nsd/.nsb
  per Pragma; je Übersetzungseinheit zuerst eine beschreibbare Marke, sonst
  legt LLVM nie beschriebene Variablen schreibgeschützt in denselben
  Abschnitt), `netsurf/c/programm_daten.c` sichert ihn beim ersten Start
  (Daten und BSS – Konstruktoren vor main haben dort schon eingetragen)
  und spielt ihn bei jedem weiteren zurück ✔ Fläche „esp32os“
  (`netsurf/c/flaeche_esp32os.c`): Kern-Fenster über die Arbeitsfläche,
  RGB565 über Funktion 65 (Teilrechtecke mit Zeilenversatz), Maus/Touch,
  Rad, Tasten (ASCII + Pfeile usw.), Schliessen-Knopf ✔ Programm
  `netsurf::programm` („browser“, eine Instanz, Startparameter = Adresse).
  Nachweis (i686, alle Tests in einem Prozess als Kern-Programme):
  `neustart_gleiches_bild` (zwei Starts, gleiches Bild),
  `browser_im_kern_fenster` (Programm im Kern-Fenster, JS ändert die
  Überschrift, zweite Instanz abgelehnt, Schliessen per Tipp, zweiter
  Start) – Bild `netsurf/tests/erwartet/b1_pc_browser_2.png`.
  Teil 5 (Board, 22.11. abends) ✔ `netsurf/build.rs` beschreibt die
  Quellgruppen einmal und schreibt sie für ESP-IDF als
  `<Quellen>/erzeugt/netsurf_quellen.cmake` (gleiche 659 Dateien wie die
  PC-Tests; Stand-Datei im Komponentenordner, damit der Board-Bau
  Änderungen bemerkt) ✔ Komponente `firmware/komponenten/netsurf` mit
  Linker-Fragment: Daten in iram0_data, BSS (230 KB) im PSRAM, beide
  umrahmt für den Neustart; nie beschriebene Tabellen (IDNA, Zeichensätze,
  Codepages, libcss-Tabelle …) in die Flash-Daten statt in den internen
  RAM; Bilder des Frontends `const` (Generator) – NetSurf belegt intern
  noch 11,5 KB (vorher 87 KB) ✔ `utils/config.h` fürs Board als geprüfte
  Kopie (ESP_PLATFORM bei mmap, dirfd/fstatat/unlinkat, SIGPIPE: NetSurfs
  eigene Ausweichwege), `compat/board/sys/utsname.h` ✔ Ressourcen als
  schreibgeschütztes Dateisystem /nsres direkt aus dem Firmware-Abbild
  (`firmware/komponenten/esp32os/eingebettet.c`) ✔ Programm „browser“
  im Desktop (Symbol Globus, Heap 10 MB, JS-Grenze 4 MB).
  Nachweis Board (Firmware 5,36 MB = 86 % des Platzes):
  `docs/nachweise/b1/b1_board_*.png` (lokale Seite file:///nsres/de/
  welcome.html, 1,1 s, erster Start nach dem Aufspielen ohne Neustart)
  und `docs/nachweise/b1/neustart/b1_neustart_0..2.png` (per Autopilot:
  Symbol antippen → Seite in 0,7 s, ✕ → Desktop, Symbol erneut → zweiter
  Start mit zurückgespielten Daten, gleiche Seite); Log ohne Reset/Panik,
  PSRAM frei 13,5 MB ohne / 2,1 MB mit Browser.
  Umlaute über die Bildschirmtastatur kommen mit B6 (die nsfb-Tastencodes
  kennen nur ASCII).
Auftrag 13.9 (22.11.): eigener, guter Browser direkt am Board (ohne Pi,
ohne Fernmodus), möglichst viele echte Webseiten inklusive JavaScript. Weg:
NetSurf für HTML/CSS/Layout (B1 begonnen), moderne JavaScript-Engine statt
Duktape (QuickJS-ng, ES2020+) mit eigener DOM-/Web-API-Anbindung;
Entscheidung und Begründung: STATUS „Browser-Architektur“ (22.11.).

- [x] **B2 HTTPS** über mbedTLS + Zertifikatsbündel, Netz über
  esp_http_client/lwIP, Cookies. Nachweis: https://de.wikipedia.org lädt,
  Foto; Zertifikatsfehler wird abgelehnt.
  Dazu (Nutzer 22.11.): Standard-Suchmaschine DuckDuckGo HTML
  (html.duckduckgo.com/html/); Wörter statt Adresse in der Adressleiste →
  Suche; Startseite mit grossem Suchfeld. Nachweis am Board: per Touch
  suchen, ein Ergebnis antippen, die Seite lädt.
  Stand 22.11. nachts (PC): eigener Abrufer `netsurf/c/abruf.c` (ersetzt
  NetSurfs curl-Abrufer, http+https) über die Transport-Schicht
  `c/transport.h` – Board `transport_esp.c` (esp_http_client mit
  Zertifikatsbündel, je Abruf ein Task, höchstens 2 gleichzeitig), PC
  `transport_pc.c` (nur http, für Tests); Cookies über NetSurfs urldb.
  Adressleiste `c/eingabe.c` (Regel: Schema → wie eingegeben; ein Wort mit
  Punkt, IPv4, localhost → https://; sonst Suche über SearchEngines,
  DuckDuckGo HTML zuerst). Startseite `netsurf/res/{de,en}/welcome.html`.
  PC-Tests `eingabe_adresse_oder_suche`, `abruf_ueber_http` (302 mit
  Set-Cookie → Cookie kommt bei der nächsten Anfrage mit, grüne Seite),
  `startseite_mit_suchfeld` – 64 Bit 13/13, i686 15/15 grün.
  Stand 22.11. abends (Board, `docs/nachweise/b2/`): HTTPS geht – alle
  Abrufe von de.wikipedia.org/wikimedia/duckduckgo 200, Zertifikate geprüft;
  expired.badssl.com wird abgelehnt (Fehlerseite, Foto + Log). Touch-Suche
  per Autopilot: Startseite → Suchfeld → Tastatur (Taskleiste) → „esp32“ →
  Enter → DuckDuckGo-Ergebnisse (Fotos) → blättern → „More at Wikipedia“
  antippen → Abruf von de.wikipedia.org/wiki/ESP32 startet.
  Dafür behoben: interner RAM (CONFIG_SPIRAM_MALLOC_ALWAYSINTERNAL 16 KB →
  1 KB: beim Desktop-Start 104 statt 32 KB frei, vorher Abstürze in
  pthread/newlib/lwIP), Abrufer mit 2 festen Arbeitern statt Task je
  Abruf, Funktion 37.3 je Fenster (Kern-Test `maus_ereignisse_je_fenster`;
  kurzes Tippen geht im Browser nicht mehr verloren).
  Stand 22.11. nachts – Wikipedia lesbar: Ursachen gemessen und behoben:
  (1) Programm-Heap: eine nach Adresse sortierte Freiliste, 240 Mio.
  Listenschritte für eine Wikipedia-Seite (734 je malloc/free) → kleine
  Blöcke je Grössenklasse ohne Suche (2 Schritte je Aufruf; Kern-Tests
  `kleine_bloecke_ohne_suche`, `gross_nach_vielen_kleinen`); (2) jede
  Systemfunktion – auch jedes malloc/free – nahm in `pruefe_ende` die
  Kernsperre, die der Compositor lange hält → Merker je Faden ohne Sperre;
  (3) Rückfallebene ohne JavaScript (Nutzer 22.11., `c/ohne_js.c`): wird eine
  Seite nach 12 s nicht angezeigt oder sprengt ein Skript die JS-Grenze,
  wird JavaScript für die Seite abgeschaltet; Knopf „Ohne JS“/„Mit JS“ in
  der Werkzeugleiste lädt neu (PC-Tests `ohne_js_rueckfall_speicher`,
  `ohne_js_rueckfall_zeit`, `ohne_js_liste`); (4) Neu-Layout erst nach
  500 ms ohne DOM-Änderung; (5) Zwischenspeicher am Board 2 MB statt 12 MB,
  JS-Grenze 2 MB statt 4 MB. Werkzeug: `netsurf/werkzeuge/proxy.py` +
  Test `seite_ueber_proxy` (echte Seiten am PC nachstellen).
  Nachweis (Board, `docs/nachweise/b2/`): Zertifikatsfehler abgelehnt
  (`b2_board_zertifikat_abgelehnt.png`, Log); Wikipedia direkt geladen und
  angezeigt (`b2_board_wikipedia_direkt.png`, „Fertiggestellt 25.8 s“);
  Touch per Autopilot: Startseite → Suchfeld → Tastatur → „esp32“ → Enter →
  DuckDuckGo-Ergebnisse → blättern → „More at Wikipedia“ antippen → Artikel
  angezeigt (`b2_board_wikipedia_nach_touch.png`, Log
  `b2_board_log_touchsuche.txt`). PC: 64 Bit 16/16, i686 18/18 grün.
  Bekannt langsam (B10): jeder Abruf baut TLS neu auf (1,5–2 s), Box-Aufbau
  und Layout einer Wikipedia-Seite dauern am Board ~20 s.
- [x] **B3 Cache im PSRAM begrenzt**. Nachweis: Konfigwert + Speicherlog.
  Konfigwert: `NS_SPEICHER_CACHE` = 2 MB am Board (build.rs, gui.c-Kopie
  setzt `memory_cache_size` vor netsurf_init; NetSurfs Untergrenze) –
  NetSurf teilt 75 % Quelldaten (1536 KB) / 25 % Bilder (512 KB); vorher
  12 MB bei 10 MB Heap. Messung: llcache.c als geprüfte Kopie hält nach
  jedem Aufräumen Grösse, Grenze und freigebbaren Teil fest; Board-Log
  „ns_takt“ alle 5 s mit Heap und Zwischenspeicher.
  Nachweis: PC-Test `zwischenspeicher_grenze` (6 zwischenspeicherbare Seiten
  à 700 KB über einen Prüfserver: freigebbarer Teil ≤ Grenze, danach 0,7 MB
  statt 4,2 MB im Speicher; mit der alten Grenze schlüge er fehl) – 64 Bit
  17/17, i686 19/19 grün. Board (`docs/nachweise/b3/`): Touch-Suche →
  Wikipedia, Verlauf `b3_board_cache_verlauf.txt`: Grenze 1536 KB,
  freigebbar höchstens 111 KB, gesamt höchstens 1583 KB (alles von der
  offenen Seite belegt), Browser-Heap Spitze 9,4 MB < 10 MB, Seite
  angezeigt (`b3_board_wikipedia.png`).
- [x] **B4 Adressleiste, Lesezeichen, Verlauf** per Touch. Nachweis: Autopilot,
  Fotos.
  Nachweis (Board, `docs/nachweise/b4/`, Autopilot mit Testordner
  `/daten/netsurf_test`): Runde 29 Adressleiste antippen → Tastatur →
  example.com → „Merken“ → Log „Lesezeichen gemerkt“; Runde 30 nach Neustart
  ist es noch da („Merken“ entfernt es wieder); Runde 31: „Liste“ zeigt
  1 Lesezeichen + Verlauf (`b4_board_liste.png`), Antippen öffnet
  example.com, Knopf zeigt „Gemerkt“ (`b4_board_lesezeichen_geoeffnet.png`,
  Log `b4_board_log.txt`). PC 64 Bit 22/22, i686 24/24 grün.
  Umsetzung 22./23.11. (`netsurf/c/lesezeichen.c`, gui.c-Kopie): Knöpfe
  „Merken“/„Gemerkt“ (NetSurfs Hotlist, Datei `Lesezeichen`) und „Liste“
  (schreibt eine antippbare Seite: Lesezeichen + Verlauf, neueste zuerst,
  höchstens 100; Verlauf aus NetSurfs Adress-Datenbank, Datei `Adressen`);
  Cookies in `Cookies`. Datenordner am Board `/daten/netsurf`, für Tests
  `browser --daten=<ordner>`. Adressleiste: erstes Antippen leert sie
  (Bildschirmtastatur ohne Ende-Taste), nach jeder neuen Adresse gibt sie
  die Schreibmarke ab. Unterwegs behoben: libnsfbs RAM-Fläche war am Board
  nicht angemeldet → kein Bitmap, keine Bilder in Seiten, keine Baumansicht.
  PC-Test `lesezeichen_verlauf_adressleiste` (+ `lesezeichen_zweiter_start`):
  Eingabe-Skript der Prüf-Fläche tippt Merken, Link, Adressleiste (zweimal),
  Liste; zweiter Start liest die Dateien und öffnet das Lesezeichen.
- [x] **B5 Touch-Scrollen und Pinch-Zoom**. Nachweis: Autopilot, Fotos.
  Nutzer 23.11.: flüssig, mindestens 30 Bilder/s – **nicht erreicht,
  ~12 Bilder/s, siehe Abweichungen**.
  Nachweis (Board, `docs/nachweise/b5/`, Runde 43): Wischen im
  Wikipedia-Artikel scrollt (`b5_board_gescrollt.png`), Pinch-Zoom ×2
  (`b5_board_zoom.png`, Bild mitvergrössert), Messung je Wischbewegung
  `b5_board_wischen_log.txt` (vorher 2,5–3,6, jetzt 11–12 Bilder/s).
  PC 64 Bit / i686 grün.
  Umsetzung: Wischen scrollt um den Fingerweg (`netsurf/c/touch.c`,
  Pixel gesammelt, ein Mausrad-Ereignis), Pinch-Zoom 0,5- bis 3-fach
  (PC-Tests `touch_scrollen`, `touch_zoomen`; Board-Foto
  `docs/nachweise/b5/b5_board_zoom.png`). Messung je Wischbewegung am Board
  (Zeile „Wischen“ im Log, Bilder vom ersten Schritt bis zum letzten Bild,
  Zeiten je Teil). Gefunden und behoben: (1) Funktion 65 rechnete jeden
  Bildpunkt über 24 Bit um und prüfte ihn einzeln → 16 bpp zeilenweise
  (Kern-Test `bild_16bpp_zeilen_beschnitten`), 71 → 31 ms; (2) der
  Compositor setzte bei jedem Bild Hintergrund, Hintergrundbild und alle
  Fenster unter der Sperre neu zusammen → ab dem obersten Fenster, das das
  Rechteck ganz bedeckt; (3) drei Zeichenaufrufe je Bild, jeder wartete
  ~7 ms auf die Sperre → Rechtecke gesammelt, ein Aufruf je Durchlauf
  (Warten jetzt ~0); (4) jeder Scrollschritt suchte im ganzen Box-Baum
  nach einem scrollbaren Bereich (~40 ms) → nur am Anfang einer
  Wischbewegung; (5) das Verschieben mit memcpy je Zeile statt memmove
  (Vorwärts-memmove am Board langsam). Stand Runde 43: 11–12 Bilder/s
  (vorher 2,5–3,6).
- [x] **B6 Texteingabe in Formularen** über Bildschirmtastatur (Hook).
  Nachweis: Autopilot sucht in Wikipedia-Suchfeld, Foto Ergebnis.
  Umsetzung: fbtk.c als geprüfte Kopie (build.rs `fbtk_kopie`) – jede
  Schreibmarke (Formularfeld oder Adressleiste) meldet über
  `ns_tastatur_fokus` Fokus und Lage an den Kern (`textfeld_fokus`,
  `textfeld_lage`): die Tastatur geht von selbst auf, liegt nicht über dem
  Feld und geht beim Verlassen wieder zu. PC-Test `formular_tastatur`
  (Fokus an samt Lage, Formular abgeschickt, Fokus wieder ab).
  Nachweis (Board, `docs/nachweise/b6/`, Runde 33): Wikipedia
  Spezial:Suche, Suchfeld antippen → Tastatur oben (Feld liegt unten,
  `b6_board_tastatur_von_selbst.png`), „esp32“ tippen
  (`b6_board_tippen.png`), Enter → Suchergebnisse zu „Esp32“, Tastatur
  wieder zu (`b6_board_ergebnis.png`); Ablauf `b6_board_ablauf.txt`.
- [x] **B7 JavaScript** (Auftrag 13.9) – moderne Engine (ES2020+), Web-
  Funktionen DOM, Ereignisse, Timer, fetch/XHR, localStorage; Speicher pro
  Seite begrenzt (Seite bricht ab, Browser und System laufen weiter).
  Nachweis: PC-Tests (Skripte ändern DOM, Timer, fetch, localStorage,
  Speichergrenze), Board-Foto einer JS-Seite.
  Stand 22.11.: QuickJS-ng 0.18.0 eingebunden (Holskript, SHA-256 von
  GitHub), PC-Tests `javascript_modern` (ES2022/2023, async/await) und
  `javascript_grenzen` (Speichergrenze → „out of memory“, Zeitgrenze →
  unterbrochen, danach normal weiter), 64 Bit und i686.
  Stand 22.11. nachmittags: DOM- und Web-Anbindung steht am PC –
  `netsurf/c/js_quickjs.c` (NetSurfs js.h mit QuickJS: Laufzeit je
  Fenster mit Speicher- und Zeitgrenze, Kontext je Dokument, Grundfunktionen
  auf libdom, Ereignisse über libdom, Timer über NetSurfs Planer) und
  `netsurf/js/vorspann.js` (Node/Element/Document/Text, EventTarget mit
  Fang-/Sprudelphase, Event/CustomEvent/MouseEvent…, querySelector(All)
  mit eigener Selektor-Auswertung, classList, style, dataset, innerHTML/
  outerHTML/insertAdjacentHTML (Fragment-Parser mit Tabellen-Kontext),
  on…-Attribute, setTimeout/Interval/rAF, Promise-Aufträge, console, URL/
  URLSearchParams, location, navigator, atob/btoa). Nachweis: PC-Test
  `javascript_aendert_seite` (64 Bit und i686): Skript ersetzt ein rotes
  Rechteck durch ein grünes und hängt ein blaues an (Bild
  `netsurf/tests/erwartet/b7_pc_js_seite.png`), 22 Konsolen-Prüfungen
  (Ereignisse je genau einmal, stopPropagation, preventDefault, Timer,
  Fehler in einem Skript stoppt die folgenden nicht).
  Neu-Layout nach DOM-Änderungen nach dem Laden (`netsurf/c/neu_layout.c`):
  Änderungen werden 100 ms gebündelt, dann baut NetSurf den Box-Baum aus
  dem DOM neu (der alte bleibt bis dahin sichtbar), Stilauswahl neu (auch
  später eingefügte Stylesheets), Formularfelder behalten ihr Textfeld
  (getippter Text), iframes werden umgehängt (bei geänderter Menge neu
  angelegt), Fokus/Auswahl umgehängt; bei Fehler oder Schliessen kommt der
  alte Baum zurück. Nachweis: PC-Test `javascript_neu_layout` (Timer nach
  dem Laden färbt um, fügt einen Block ein, ein später eingefügtes
  `<style>` verbreitert ihn; Formularfeld, freies Feld und iframe bleiben;
  ≥ 2 Neu-Layouts), Bild `netsurf/tests/erwartet/b7_pc_neu_layout.png`.
  Stand 23.11.: Rest von B7 umgesetzt (`netsurf/c/js_quickjs.c`,
  `netsurf/js/vorspann.js`, `netsurf/c/formular.c`, geprüfte Kopien in
  `netsurf/build.rs`):
  - fetch/XMLHttpRequest über NetSurfs Abruf: GET/HEAD/POST, JSON, Status
    aus dem HTTP-Kopf (auch 404), fremde Herkunft nur mit
    Access-Control-Allow-Origin, AbortController, overrideMimeType;
  - document.cookie über NetSurfs Cookie-Ablage (B2), Cookie-Fix in urldb.c;
  - localStorage dauerhaft je Herkunft (Datei im Datenordner, 512 KB, sonst
    QuotaExceededError), sessionStorage;
  - Masse aus dem Layout: getBoundingClientRect, offset*/client*/scroll*,
    getComputedStyle, innerWidth/innerHeight, scrollX/scrollY, scrollTo/By,
    scrollIntoView (vorgemerktes Rollen des Framebuffers zählt mit),
    matchMedia (Grösse, Ausrichtung, Touch), normalize();
  - DOMContentLoaded gleich nach dem Parsen (vor Bildern und späten
    Stilen), am PC jede Anfrage in einem eigenen Faden wie am Board;
  - Formulare: „input“ je Zeichen, „submit“ vor dem Abschicken (abbrechbar),
    „change“ bei Kästchen/Optionsfeld/Auswahlliste, abgebrochener Klick folgt
    keinem Link; value, checked, selected, selectedIndex, defaultValue,
    defaultChecked, focus()/blur()/select()/activeElement über NetSurfs
    Felder, form.submit()/requestSubmit()/reset(); libdom-Textfeld: value
    getrennt vom Inhalt (Kopie von html_text_area_element.c);
  - history.back/forward/go/length über NetSurfs Verlauf, console.group/
    time/count, performance.mark/measure; addEventListener ohne „window.“.
  Grenzen: siehe Abweichungen „B7, Grenzen der Web-Funktionen“.
  Nachweis PC (64 Bit und i686): `javascript_fetch_xhr`,
  `javascript_localstorage`, `javascript_masse`, `javascript_formular` und
  `javascript_auswahl` (per Tippen/Antippen), `javascript_fenster_hilfen`.
  Nachweis Board (`docs/nachweise/b7/`): JS-Seite läuft (Block grün, „JS“,
  `b7_board_js_seite.png`), zweimal „Klick“ angetippt → „JS++“, Neu-Layout
  nach Klick (`b7_board_nach_klick.png`), Feld angetippt und über die
  Bildschirmtastatur getippt → oninput schreibt das Zeichen in den Block
  (`b7_board_nach_eingabe.png`); Ablauf `b7_board_ablauf.txt`.
  Review (nur Diff, 23.11.): 10 Befunde – behoben: keine Boxen während
  eines Neu-Layouts, CORS bei mitgeschickten Cookies nur mit genauer
  Herkunft und Allow-Credentials, document.cookie nur mit bekannten
  Merkmalen und ohne Überschreiben verborgener Cookies, AbortController
  stoppt den Abruf, defaultValue, keine Ereignisse ohne Änderung, mehrere
  selected → das letzte, Zoom bei Massen und Rollen, Abbruch im
  PC-Abruf wartet nicht, localStorage-Grenze in Byte (geprüft in
  `javascript_fenster_hilfen`); als Abweichung: Anfrageköpfe, iframes.
  Alle Tests grün (64 Bit: kern 44, kolibri 9, desktop 27, netsurf; i686:
  kern 44, kolibri 11, netsurf).
- [x] **B8 Bedienung** (Auftrag 13.9) – Tabs, Adressleiste mit Suche,
  Downloads, Zoom, Text markieren und kopieren (Zwischenablage), progressive
  JPEGs (B0b). Nachweis: Autopilot + Fotos je Funktion.
  Umsetzung 23.11.: Bilder – NetSurf war ohne JPEG/PNG gebaut (Bilder in
  Webseiten fehlten ganz) → `netsurf/c/bild.c`: JPEG (am Board über die
  JPEG-Einheit, progressiv in Software) und PNG über `kolibri::dekoder`,
  dekodiert erst beim Zeichnen (image_cache), Bitmaps über 1 MP (Board:
  256 K Bildpunkte) verkleinert; vorher Prüfung des freien Heaps des
  Browsers (B-Review: am Board passen so nur Bilder bis etwa 0,5 MP, grössere
  bleiben ein leerer Kasten – der Dekoder braucht das ganze Bild im Speicher)
  (PC-Test `bilder_jpeg_png`:
  progressives JPEG halb so gross, PNG mit Transparenz). Tabs –
  `netsurf/c/tabs.c`: Knopf „Tabs n“ (statt NetSurfs „Fenster
  schliessen“) mit Liste (wechseln, schliessen, „+ Neuer Tab“, höchstens 5),
  Links mit target="_blank" öffnen einen Tab (PC-Test `tabs_wechseln`).
  Downloads – `netsurf/c/download.c`: in `/daten/Downloads` (Tests:
  `<Datenordner>/Downloads`), Fortschritt in der Statuszeile, vorhandene
  Dateien bleiben („name (2).ext“), halbe Dateien werden gelöscht (PC-Test
  `download_speichern`, 200 KB unverändert). Markieren und kopieren –
  Halten, dann Ziehen markiert; am Ende kopiert der Browser gleich in die
  Zwischenablage des Systems (`netsurf/c/ablage.c`, Funktion 54),
  Statuszeile „Text kopiert“ (PC-Test `text_kopieren`). Adressleiste mit
  Suche: seit B2 (`c/eingabe.c`). Zoom: B5. Unterwegs behoben:
  Grossbuchstaben, Umlaute, „%“, „{|}~“ der Bildschirmtastatur kamen falsch
  an (nsfb kennt keine Codes dafür, Adressleiste schrieb 0xFF) → Zeichen als
  Unicode (fbtk/event.c- und fbtk/text.c-Kopien, UTF-8 im Textfeld, PC-Test
  `tastatur_sonderzeichen`); Markieren begann am Board dort, wo der Finger
  beim Abfragen schon war → der Kern merkt sich die Lage des Drückens
  (`sys::druck_lage_holen`, Kern-Test `druck_lage_beim_ziehen`).
  Nachweis (Board, `docs/nachweise/b8/`, Runden 35–44): JPEG-Foto im
  Wikipedia-Artikel (`b8_board_jpeg_im_artikel.png`); Tabs: Liste mit einem
  Tab, „+ Neuer Tab“, Liste mit zwei Tabs, zurück zum Wikipedia-Tab
  (`b8_board_tabs_liste_1.png`, `b8_board_download_gespeichert_tabs_2.png`,
  `b8_board_tab_gewechselt.png`); Download: Adresse
  proof.ovh.net/files/1Mb.dat über die Bildschirmtastatur (Shift, „/“ aus
  der Symbolebene) → „Download: 108 / 1024 KB“ → „Gespeichert:
  /daten/netsurf_test/Downloads/1Mb.dat“ (`b8_board_download_laeuft.png`);
  Markieren: Halten, dann Ziehen → Statuszeile „Text kopiert“, Log „browser:
  kopiert (209 Zeichen)“ (`b8_board_markiert_kopiert.png`). Offen: der
  markierte Bereich am Board (siehe Abweichungen). PC 64 Bit / i686 grün.
- [x] **B9 20-Seiten-Test** (Auftrag 13.9) – Liste mit 20 echten Webseiten
  (einfach bis JavaScript-lastig: Wikipedia, Suchmaschine, Nachrichten,
  GitHub, Formulare, Menüs …), alle am Board getestet; Tabelle in STATUS
  (geht / teilweise / geht nicht, Grund). Nachweis: Tabelle + Fotos.
  Fest auf der Liste (Nutzer 22.11.): Google (www.google.com) und
  DuckDuckGo HTML (Standardsuche).
  Nachweis: Tabelle in STATUS.md („B9: 20 echte Webseiten“), Fotos je Seite
  und Log-Auszüge in `docs/nachweise/b9/` (drei Autopilot-Runden, jede
  Adresse über die Bildschirmtastatur getippt). Ergebnis vor B10: 7 geht,
  2 teilweise, 11 geht nicht.
- [x] **B10 Verbessern** – was in B9 am meisten bringt, beheben, Tabelle
  aktualisieren. Nachweis: Tabelle vorher/nachher.
  Umsetzung 23.11.: (1) eigene QuickJS-Laufzeit je Dokument statt je
  Fenster – am Board war die Laufzeit von vorigen Seiten voll, die
  Grundumgebung der nächsten liess sich nicht anlegen („Fehler: null“,
  danach „window is not defined“); (2) Rückfallebene lädt die Seite ohne
  JavaScript neu statt sie halb aufgebaut stehen zu lassen (leere Seiten);
  eine Ausnahme `null` (kein Speicher mehr für das Fehlerobjekt) zählt als
  Speichergrenze (PC-Test `ohne_js_rueckfall_zeit` angepasst: Seite neu
  geholt, `<noscript>` sichtbar); (3) Reserve im Programm-Heap: malloc
  (68.12) liefert null, bevor Rust-Code im Faden den Heap voll findet und
  der Kern das Programm beendet (Kern-Test `heap_reserve_fuer_rust`);
  Bilddekoder prüft den Heap des Browsers statt des System-PSRAM; (4)
  HTML-Dokumente am Board nach 512 KB abgeschnitten (tagesschau.de: 780 KB
  HTML → Heap voll → Absturz; PC-Test `html_abgeschnitten`).
  Nachweis: Tabelle vorher/nachher in STATUS.md („B9: 20 echte Webseiten“),
  Fotos und Logs `docs/nachweise/b10/` (Runden D, E): vorher 7 geht /
  2 teilweise / 11 geht nicht, nachher 9 / 4 / 7; kein Absturz oder Hänger
  mehr bei den 20 Seiten (vorher MDN, tagesschau.de). PC 64 Bit 28/28,
  i686 30/30, Kern 44 grün. Offen (in der Tabelle): „Zu wenig Speicher“
  beim Verbinden direkt nach schweren Seiten.
- [x] **B-Review** – Review-Subagent.
  23.11.: Diff des Browser-Blocks (b5b3da6^..bb14b7d) gegen PLAN E und
  Auftrag 9/13.9, 12 Befunde, alle bearbeitet: (1) Throbber eines ladenden
  Tabs lief nach dem Schliessen weiter → Planer-Eintrag gestrichen; (2) die
  fbtk-Wurzel zeigte nach dem Schliessen eines Tabs auf zerstörte Widgets
  (Eingabefokus, Griff, Schreibmarke) → fbtk_destroy_widget löscht die
  Verweise; (3) Download schrieb in die Statuszeile eines geschlossenen
  Tabs → prüft, ob der Tab noch offen ist; (4) Rückfallebene ohne JS hielt
  Fenster geschlossener Tabs → `ns_ohne_js_fenster_weg`; (5) abgeschnittene
  Downloads hiessen „Gespeichert“ → kürzer als angekündigt = abgebrochen,
  Datei gelöscht; (6) QuickJS ohne NDEBUG (assert hätte bei verlorener
  JS-Hülle abgebrochen) → NDEBUG; (7) Bilder > ~0,5 MP am Board nie
  dekodiert → in B8 richtig beschrieben; (8) Markieren am Board offen → in
  der Abweichung richtiggestellt; (9) Schliessen nie getestet, Knöpfe für
  höchstens 8 Tabs → PC-Test `tab_schliessen_beim_laden` (Tab schliessen,
  während er lädt, danach Seite antippen und tippen; zeigte auch, dass der
  verbleibende Tab nicht neu gezeichnet wurde → behoben), Tabelle 16; (10)
  Verlauf konnte die neuesten Besuche verlieren (> 400 Adressen) → neuere
  ersetzen die ältesten; (11) kein Test für halbe Downloads →
  `download_speichern` prüft eine abbrechende Übertragung; (12) 100.
  gleichnamiger Download überschrieb eine Datei → abgelehnt.

## F. Übrige Alltagsprogramme (Auftrag 5)

- [x] **A1 Texteditor/Notizen** (öffnen, bearbeiten, speichern). Nachweis:
  Autopilot, Datei auf SD geprüft.
  Umsetzung: `desktop/src/notizen.rs` (Programm „notizen“, Startmenü und
  Desktop; Dateimanager öffnet .txt/.ini/.log/.md/.cfg damit): Liste der
  Notizen, Text mit Schreibmarke (Zeichen inkl. Umlaute, Rücktaste,
  Eingabe, Pfeile), „Neu“, „Speichern“ (Name aus der ersten Zeile,
  vorhandene Dateien bleiben). Antippen des Textes öffnet die
  Bildschirmtastatur direkt unter der Zeile der Schreibmarke, die dann
  oben steht. Ordner: `/sd0/1/ESP32-OS/Notizen` (ohne SD `/daten/Notizen`)
  oder Argument. PC-Test `desktop/tests/notizen.rs` (Notiz öffnen, neue
  Notiz über die Tasten der Bildschirmtastatur samt Eingabetaste,
  speichern, Dateiinhalt geprüft).
  Nachweis (Board, `docs/nachweise/a1/`, Runde 48, Testordner
  `/sd0/1/ESP32-OS/Notizen_Test`): Text antippen → Tastatur, „test esp32“,
  Eingabe, „zeile 2“ getippt, „Speichern“ → Log „gespeichert …/test
  esp32.txt (18 Byte)“, „Neu“, Notiz in der Liste antippen → Inhalt von der
  SD-Karte wieder da (`a1_board_wieder_geoeffnet.png`).
- [x] **A2 Rechner**. Nachweis: Autopilot „12×3,5=“ → 42, Foto.
  Umsetzung: `desktop/src/rechner.rs` (Startmenü, Desktop-Symbol), grosse
  Tasten C ← % ÷ / 7–9 × / 4–6 − / 1–3 + / 0 , ± =, Rechnung von links nach
  rechts wie ein Taschenrechner, Komma als Dezimalzeichen, Division durch 0
  → „Fehler“, Tastatur geht auch. PC: Unit-Test `grundrechenarten`
  (12 Fälle) und Touch-Test `desktop/tests/rechner.rs` (Bild
  `a2_rechner.png`). Nachweis (Board, Runde 49, `docs/nachweise/a2/`):
  Autopilot tippt 1 2 × 3 , 5 = → Log „Rechner: = → 42“, Foto zeigt 42
  (`a2_board_42.png`, `a2_board_log.txt`).
- [x] **A3 Uhr mit Wecker und Timer** (Ton bei Ablauf). Nachweis: Autopilot,
  Foto + Ton-Log.
  Umsetzung: `desktop/src/uhr.rs`, Reiter Uhr (Zeit gross, Datum, Wecker-
  Stand), Wecker (Stunde/Minute mit +/−, an/aus, gespeichert in
  `esp32os.ini` als `alarm`/`alarm_on`) und Timer (±1 min, ±10 s,
  Start/Pause, Zurück). Beim Ablauf: grosser „Stopp“, Signalton jede
  Sekunde (`konfig::SIGNAL` → Desktop → Synth, Sfx „Checkpoint“), nach 60 s
  von selbst still. Den Wecker prüft die Taskleiste alle 0,5 s – er klingelt
  auch bei geschlossener Uhr (sie wird gestartet). Neu dafür:
  `Spiel::wach_halten` – solange es klingelt, weckt die Firmware Bildschirm
  und Panel (auch aus dem Ruhezustand, dort lief bisher kein Ton), ohne die
  Eingabe zu sperren. Unterwegs gefunden und behoben: `static Mutex<String>`
  im Programm (Rechner, Uhr) zeigte nach dem Ende in den freigegebenen Heap
  des Programms → Heap kaputt beim Neustart (jetzt fester Puffer
  `Textmerker`). PC: `desktop/tests/uhr.rs` (Wecker stellen und speichern,
  Timer 10 s (9,5–11,5 s), Signaltöne, Stopp, Wecker bei geschlossener Uhr,
  `wach_halten`), Unit-Test `timer_stellen_und_anzeigen`.
  Nachweis Board (`docs/nachweise/a3/`): Runde 50 – Timer per Autopilot
  gestartet, „Timer abgelaufen“ 112,8 s, danach 60 Signaltöne im Log
  („Ton: Signal der Uhr an den Synth“, je ~1,0 s), Foto
  `a3_board_timer_abgelaufen.png`; Wecker 05:08 klingelt (Foto
  `a3_board_wecker_klingelt.png`). Runde 51 – Board im Ruhezustand
  (426,4 s), Wecker 05:23 bei geschlossener Uhr: „Wecker klingelt“ 460,0 s →
  „Ruhezustand: vom Programm geweckt“ 460,1 s, Foto
  `a3_board_wecker_aus_ruhezustand.png`, nach 60 s still, danach per
  Autopilot ausgeschaltet („Wecker 05:23 aus“).
- [x] **A4 Kalender**. Nachweis: Foto, Monatswechsel per Wischen.
  Umsetzung: `desktop/src/kalender.rs`, Monatsansicht ab Montag, heute
  blau, Wochenende grau; links/oben wischen = nächster Monat, rechts/unten
  = voriger (genau einer je Wischbewegung), Knöpfe „<“ „>“, Monatsname →
  heute, Pfeiltasten. PC: `desktop/tests/kalender.rs` (Wischen in alle
  Richtungen, Knöpfe, heute), Unit-Test `monate_und_wochentage`.
  Nachweis Board (Runde 51, `docs/nachweise/a4/`): rechts gewischt →
  „Kalender: Oktober 2026“, „September 2026“, nach oben gewischt →
  „Oktober 2026“, „>“ „>“ → Dezember, Monatsname → „November 2026“
  (Fotos `a4_board_september_gewischt.png`, `a4_board_november_heute.png`
  mit dem 23. markiert). Startmenü dafür auf drei Spalten ab 11 Einträgen
  (sonst passt es nicht mehr über die Taskleiste).
- [x] **A5 Musikplayer (MP3 von SD)** über ES8311. Nachweis: Log Wiedergabe,
  Autopilot Pause/Weiter/Nächster.
  Umsetzung: `desktop/src/musik.rs` (Startmenü, Desktop, Dateimanager
  öffnet .mp3): Titelliste links, rechts Titel, Zeit, grosse Knöpfe
  zurück/Pause-Weiter/nächster; nach dem Ende der nächste Titel. MP3-Decoder
  `nanomp3` 0.2 (reiner Rust-Port von minimp3, MIT/Apache-2.0, ohne SIMD),
  liest die Datei in Stücken über Funktion 70; Umrechnung auf 22 050 Hz
  (Rate des Synthesizers, mit Mittelung gegen Aliasing), Lautstärke aus den
  Einstellungen. Neu im Kern `kern::ton`: PCM-Ring (Stereo, 0,74 s,
  ein Programm hält ihn); die Firmware mischt ihn im Audio-Faden zum
  Synthesizer (`audio::MitProgrammen`) → I²S → ES8311. Pause nimmt die
  noch nicht gespielten Frames aus dem Ring zurück (sofort still, Weiter
  genau an der Stelle, ohne Sprung in der Datei). Testdaten: eigene Töne,
  ohne Encoder erzeugt (`werkzeuge/test_mp3.py`: gültige MPEG-1-Layer-III-
  Frames mit je einer Spektrallinie; mit ffmpeg gegengeprüft).
  PC: `desktop/tests/musik.rs` (ein Test-Faden holt den Strom wie der
  Audio-Faden ab: Titel 1 ~382 Hz, Titel 2 ~1916 Hz, Pause still, Weiter
  an derselben Stelle, automatisch nächster, zurück/nächster, Ende),
  Unit-Test `testtoene_dekodieren`.
  Nachweis Board (Runde 54, `docs/nachweise/a5/`, Testordner
  `/sd0/1/ESP32-OS/Musik_Test`, Test-Build legt die Töne dort ab): Log
  „spielt Testton 1.mp3 (44100 Hz …)“, „Pause bei 0:01“, „weiter bei
  0:01“, „nächster → Testton 2.mp3“, „zurück → Testton 1.mp3“, „Ende von
  Testton 1.mp3“ → „spielt Testton 2.mp3“; „ausgegeben … Frames“ steigt um
  ~22 050 je Sekunde (der Audio-Faden holt den Strom wirklich ab). Fotos
  `a5_board_pause.png`, `a5_board_titel2_spielt.png`. Unterwegs: am Board
  Stack-Überlauf (`a5_board_vorher_stapel.txt`) – der Leser (23 KB) wurde
  mehrfach auf dem Stapel verschoben; jetzt im Heap, Stapel 256 KB (PSRAM).
  Gesamtlänge: aus dem VBR-Kopf, sonst aus Dateigrösse und Bitrate des
  ersten Frames (ID3v2 übersprungen; Unit-Test `laenge_schaetzen`) – ohne
  Vorab-Durchlauf der ganzen Datei.
- [x] **A6 Taskmanager** (Prozesse, Speicher, beenden). Nachweis: Autopilot
  beendet Programm, Foto.
  **Pflicht (Vorgabe Nutzer 21.11.):** Hängende Programme (keine
  Systemaufrufe mehr, z. B. Endlosschleife) lassen sich zwangsweise beenden
  (Board: Task löschen, Heap/Fenster frei). Nachweis: Testprogramm mit
  Endlosschleife ohne Systemaufruf per Taskmanager beendet, System läuft weiter.
  Nachweis 22.11.: Board-Autopilot (`docs/nachweise/a6_board_liste.png`,
  `…_ausgewaehlt.png`, `…_beendet.png`, `…_menue_danach.png`,
  `a6_board_log.txt`): Taskmanager zeigt Programme mit PID, Fäden,
  Heap belegt/Grösse, Summe und freien RAM/PSRAM; `endlostest` (Schleife
  ohne Systemaufruf, belegt und gibt ständig Heap frei) antippen,
  „Beenden“ → nach 2 s kooperativ erfolglos zwangsweise angehalten (Log
  „beende“ 29,0 s → „Ergebnis 1“ 31,5 s), Fenster und Taskleisten-Knopf weg,
  PSRAM frei 15,1 → 15,3 MB, Meldung „hing - zwangsweise beendet“; danach
  öffnet das Startmenü normal, keine Fehler im Log. PC:
  `kern/tests/zwang.rs` (kooperativ; im Kern- und im geschützten Abschnitt
  nie angehalten; `pruefe_ende` erst nach dem geschützten Abschnitt;
  Endlosschleife angehalten, Region frei, Protokoll, zweiter Aufruf findet
  nichts, neues Programm läuft; 64 Bit und i686),
  `desktop/tests/taskmanager.rs` (Startmenü → Taskmanager per Touch,
  Hinweis ohne Auswahl, Systemdienst nicht beendbar, Hänger beendet; PC
  kann Threads nicht anhalten → „liess sich nicht anhalten“, siehe
  Abweichung). Review-Subagent vorgezogen, Befunde behoben (Abweichung
  „A6 Zwangsbeenden nur ausserhalb von Kern und Treibern“).
- [x] **A-Review** – Review-Subagent.
  Nachweis 23.11.: Review des Diffs bb14b7d..be475b9 (Block F) gegen PLAN
  und Auftrag 5/9: Funktionen wie beschrieben, keine Platzhalter; fünf
  Befunde, behoben:
  1. `Textmerker` sperrte sein `std::Mutex` ausserhalb des Kern-Abschnitts –
     am Board legt das pthread-Objekt beim ersten Sperren im Heap des
     Programms an (nach Programmende weg). Jetzt nur im Kern-Abschnitt.
     Board-Nachweis (Runde 56, `docs/nachweise/a_review/`): Rechner
     schliessen und zweimal über das Startmenü neu öffnen, jedes Mal
     „7 × 6 = 42“ (Log `rechner_neustart_log.txt`) – ohne Absturz.
  2. Klingeln ohne laufende Uhr (Start fehlgeschlagen, zwangsweise beendet)
     hielt den Bildschirm für immer an: Die Taskleiste setzt es nach 3 s
     zurück; zum Wecken zählt nur eine nicht endende Uhr. PC: Fall in
     `desktop/tests/uhr.rs`.
  3. Notizen schrieben grosse Dateien gekürzt zurück und verwarfen
     Ungespeichertes ohne Rückfrage: Dateien über 64 KB nur lesen (Text als
     `Vec<char>` im Programm-Heap, Tippen endet auch bei 64 K Zeichen),
     „Neu“/andere Notiz verwirft erst beim zweiten Antippen; Liste blättert
     per Wischen. PC: Fälle in `desktop/tests/notizen.rs` (300-KB-Datei
     bleibt 300 000 Byte, Wischen → „Z3“).
  4. Bedienelemente unter 7 mm: Notizen-Knöpfe 40 px und Liste 42 px,
     Musik-Liste 42 px, Rechner-Tasten 67×40 px (6,9 mm; 1 px = 0,173 mm).
  5. Ton-Ring: Beim Pausieren genau während der Audio-Faden einen Block
     mischt, kann dieser Block (256 Frames ≈ 12 ms) nach „Weiter“ noch
     einmal kommen – siehe Abweichungen.
  Dabei am Board gefunden (Runde 55): Mit Browser und „Mehr Programme“
  (nur 32 Bit) hatte das Startmenü 16 Einträge = 6 Zeilen, die nicht über
  die Taskleiste passen – die letzte Zeile fehlte, Einträge verschoben
  (Tippen auf „Rechner“ öffnete die Uhr, `vorher_menue_abgeschnitten_…png`).
  Jetzt Ordner „System...“ (Task-Manager, Bildschirmfoto, Touchpad-Modus):
  Hauptmenü 14 Einträge, 3 × 5; Tests über `menue_eintrag_mitte(_in)`.

## G. Spiele (Auftrag 5, 9)

Auftrag 13.8: Jedes Spiel ist ein eigenes Programm im Startmenü (Ordner
„Spiele“) und ein Symbol auf dem Desktop; Start im Vollbild, mit der
Home-Taste zurück in den Desktop. Der alte Launcher fällt in ESP32-OS weg;
der Knopf „Spiele“ öffnet ihn nicht mehr.

- [x] **S0 Spiele im Desktop** (Auftrag 13.8) – Ordner „Spiele“ im
  Startmenü, vier Desktop-Symbole, kein Launcher mehr erreichbar. Nachweis:
  Fotos Menü und Desktop, Autopilot startet jedes Spiel.
  Umsetzung: Programme `@spiel_pudding`, `@spiel_wuerfelwelt`,
  `@spiel_doom`, `@spiel_quake` (Desktop-Symbole), im Startmenü nur im
  Ordner „Spiele...“; Antippen → Haken `spiel` der Firmware: Startziel ins
  NVS, Neustart (Doom/Quake: Umschalten in ihre Partition). Der Merker und
  der Build-Schalter des alten Launchers sind weg (ein alter Merker wird nur
  gelöscht). PC: `desktop/tests/spiele.rs` (vier Symbole, kein „@konsole“,
  Spiele nicht im Hauptmenü, Ordner → Doom, Symbole → die anderen drei;
  Bilder `s0_desktop`, `s0_menue`, `s0_ordner_spiele`).
  Board (`docs/nachweise/s/`): Foto `s0_board_ordner_spiele.png` (Desktop mit
  den vier Spielsymbolen, Ordner „Spiele...“ offen); Autopilot startet
  Pudding-Panik über den Ordner (Runde 58), Würfelwelt (Runde 59), Doom und
  Quake über ihre Symbole (S3, S4).
- [x] **S1 Pudding-Panik** startet aus dem Desktop im Vollbild, ≥ 55 FPS,
  Home-Taste zurück. Nachweis: Bildbilanz-Log, Autopilot.
  Nachweis Board (Runde 57/58, `s1_board_pudding_log.txt`): „Spiel starten:
  Pudding“ → Neustart → „Startziel Pudding“, 55,0 FPS je 2 s (Bilanz
  30 s ohne Foto 63,2 FPS; mit 6,9-s-Foto 51,6); zurück über den Eintrag
  „ZUM DESKTOP“ im eigenen Hauptmenü von Pudding-Panik (das Spiel hat seine
  eigene Home-Steuerung; früher „ZUR KONSOLE“) per Autopilot
  (Entwicklungs-Schalter `ESP32OS_SPIEL_TIPPEN`, tippt im Raster des
  Spiels) → „Wechsel Pudding -> Konsole“ → Neustart in den Desktop.
- [x] **S2 Würfelwelt** startet aus dem Desktop im Vollbild, ≥ 27,5 FPS,
  Home-Taste zurück. Nachweis: Log, Autopilot.
  Nachweis Board (Runde 59, `s2_board_wuerfelwelt_log.txt`, Foto
  `s2_board_wuerfelwelt.png`): Desktop-Symbol → „Startziel Wuerfelwelt“,
  gleichmässig 27,5 FPS je 2 s, Home-Taste des Rahmens angetippt →
  „Wechsel Wuerfelwelt -> Konsole“ → Desktop.
- [x] **S3 Doom** (eigener Port) startet aus dem Desktop (ggf. Neustart in
  eigene Partition), ≥ 55 FPS; Home-Taste bzw. Beenden kehrt direkt in den
  ESP32-OS-Desktop zurück, nie in den Launcher. Nachweis: Log.
  Nachweis Board (Runde 60, `s3_board_doom_log.txt`): Desktop-Symbol →
  „Spiel starten: Doom“ → „Doom liegt in doomapp – Neustart dorthin“ →
  WAD 4097 KB in 471 ms, 54,8–55,0 FPS je 2 s (Bilanz 30 s 66,3 FPS) →
  Home-Taste des Rahmens (Autopilot im Spiel) → „Wechsel Doom -> Konsole“
  → Neustart in esp32os_a, Startziel Konsole = Desktop (den Launcher gibt
  es nicht mehr, S0). „Beenden“ im Doom-Menü nimmt denselben Weg
  (`beendet` → `Wechsel::Starte(Konsole)`).
- [x] **S4 Quake** (eigener Port, Warp-Fix) startet aus dem Desktop, ≥ 27,5
  FPS, „y“-Abfrage per Touch-Knopf; Rückkehr direkt in den ESP32-OS-
  Desktop. Nachweis: Log + Foto Dialog.
  „y“-Abfrage: Quake nahm dort nur die Taste „y“, die Touch-Steuerung hat
  keine – jetzt beantwortet der grüne OK-Knopf (Enter) die Abfrage mit Ja
  (`quakegeneric/menu.c`, `M_Quit_Key`).
  Nachweis Board: Runde 61 (`s4_board_quake_home_log.txt`) – Desktop-
  Symbol → Partition quakeapp, PAK 17 847 KB von der SD, 27,5 FPS je 2 s
  (in der Vorführung kurz 24–27), Home-Taste → „Wechsel Quake -> Konsole“
  → Desktop. Runde 62 (`s4_board_quake_beenden_log.txt`, Foto
  `s4_board_quake_abfrage.png`) – per Touch Menü → 4× runter → OK →
  Abfrage „… Is this true?“ mit OK-Knopf, OK → Quake endet (Neustart) →
  esp32os_a, Startziel Konsole = Desktop.
  Ein PC-Test der Abfrage geht nicht im Testprozess: „Quit“ beendet Quake
  über einen Haken, der am Board neu startet; am PC blockiert der
  wartende Quake-Faden die Bildschleife (Prüfung daher am Board).
- [x] **S5 Spieldaten nicht im Release** (Auftrag 12.8) – `DOOM1.WAD` und
  `pak0.pak` weder im Release noch in der Firmware; beim ersten Start von der
  SD laden oder per WLAN herunterladen, mit Hinweis auf die
  Shareware-Lizenz. Nachweis: Release-/Firmware-Inhalt ohne die Dateien,
  Autopilot Erststart (SD und Download), Foto Hinweis.
  Umsetzung: Vor dem Start von Doom/Quake prüft der Desktop die Spieldaten
  (`shell::spieldaten_fehlen`: Doom `/sys/doom/DOOM1.WAD` oder
  `/sd0/1/ESP32-OS/doom/DOOM1.WAD`, Quake `/sd0/1/ESP32-OS/quake/pak0.pak`);
  fehlen sie, kommt statt des Neustarts ein Hinweis: Datei, Shareware von id
  Software, nicht in ESP32-OS enthalten, Weitergabe nur unverändert und
  kostenlos, Ablageort auf der SD-Karte. Doom übernimmt die WAD beim ersten
  Start von der SD auf die interne Partition (`doom_board::wad_laden`, seit
  B0), Quake liest die PAK von der SD.
  Nachweis: `esp32/werkzeuge/spieldaten_pruefen.py` (sucht WAD-Kopf,
  Lump- und PAK-Verzeichnis; Gegenprobe mit eingebetteten Strukturen
  schlägt an) – alle drei Abbilder und ELF sauber
  (`docs/nachweise/s/s5_firmware_ohne_spieldaten.txt`; Doom-Abbild 1,7 MB
  < WAD 4 MB). Läuft jetzt auch in der Release-Prüfung von
  `bauen_flashen.ps1 -Release` (verwirft das Abbild sonst). PC:
  `desktop/tests/spiele.rs` (ohne Daten Hinweis statt Start, Text mit Datei,
  „id Software“ und Ordner; mit Daten auf der SD startet Doom; Bild
  `s5_hinweis`). Board (Runde 63, Entwicklungs-Schalter
  `ESP32OS_SPIELDATEN_TEST` sucht in einem leeren Testordner, die
  vorhandenen Daten bleiben unberührt): Doom-Symbol → „Spieldaten fehlen –
  Hinweis“, Foto `s5_board_hinweis.png`; Quake von der SD: S4.
  Abweichungen: kein Herunterladen per WLAN, Doom-Erststart am Board nicht
  erneut ausgelöst (siehe Abweichungen).
- [x] **S-Review** – Review-Subagent.
  Nachweis 23.11.: Review des Diffs 8641d23..42645ad (Block G) gegen PLAN und
  Auftrag 9/12.8/13.8: Start- und Rückweg, Ordner, Symbole, Quake-Abfrage,
  S5-Hinweis und -Prüfung stimmen; drei Befunde, behoben:
  1. Liessen sich Doom/Quake-Daten im Spiel-Programm nicht laden (Datei da,
     aber beschädigt/abgeschnitten – die Prüfung im Desktop sieht nur, ob
     sie da ist), fiel die Firmware in den alten Launcher zurück. Der
     Launcher ist jetzt ganz aus der Firmware; stattdessen Merker im NVS,
     Neustart in den Desktop, dort Hinweis „Spieldaten unbrauchbar“
     (Selbsttest-Builds bleiben nach dem Test stehen).
     Board (Runde 64, `docs/nachweise/s_review/`; Quake-Programm mit
     `ESP32OS_SPIELDATEN_TEST` sucht die PAK in einem leeren Testordner):
     Quake-Symbol → quakeapp → „Spieldaten nicht ladbar – zurück in den
     Desktop“ → Neustart → „Spieldaten unbrauchbar – Hinweis im Desktop“,
     Foto mit dem Hinweis.
  2. Pudding-Panik ohne Home-Taste des Rahmens – als Abweichung
     eingetragen (Ersatz „ZUM DESKTOP“).
  3. Die Release-Prüfung von `bauen_flashen.ps1 -Release` lehnte nur
     WLAN-Variablen ab – jetzt alle Entwicklungs-Schalter (`ESP32OS_*`,
     `KERN_*TEST`, `KONSOLE_AUTOPILOT/BILDER/RUNDGANG/START/WEICH`);
     am PC geprüft: mit `ESP32OS_SPIELDATEN_TEST` bricht `-Release` ab.

## H. Optimierung und Abnahme (Auftrag 9)

- [x] **O1 Optimierung** (Dirty-Rects, IRAM-Hotpaths, PSRAM-Heaps) – Messwerte
  vorher/nachher in STATUS. Nutzer 23.11.: dazu der Umbau für 30 Bilder/s
  beim Scrollen im Browser (Weg aus der Abweichung „B5, Scrollen mit 30
  Bildern/s“: NetSurf direkt in den Fensterpuffer, Verschieben per PPA).
  Nachweis 23.11. (`docs/nachweise/o1/`, Board):
  - Scrollen im Browser (B5-Ablauf, Wikipedia „ESP32“): **12,1 → 32,2
    Bilder/s** je Wischbewegung (`o1_scroll_log.txt`, Foto
    `o1_scroll_nachher.png` ohne Reste). Ursachen und Umbau: (1) die
    Anzeige wartete mit `yield_now` auf den PPA – unter FreeRTOS laufen
    dabei nur gleich hohe Prioritäten, der Browser stand auf beiden Kernen
    bis zu 20 ms je Bild still; jetzt weckt der PPA-Interrupt
    (`firmware/src/pipeline.rs`) → Verschieben 27 → 4 ms, 19 Bilder/s;
    (2) der Doppelpuffer des Bildschirms zählte dasselbe Feld aus beiden
    Bildern doppelt und setzte dann den ganzen Schirm zusammen
    (`kern::sys::rechtecke_zusammenfassen`) → Zusammensetzen 21 → 6 ms,
    23,5 Bilder/s; (3) ausgegeben werden nur Streifen, die sich in den
    letzten drei Bildern geändert haben (3 Bildspeicher,
    `Spiel::geaenderte_zeilen`) → Ausgabe 27 → 17 ms, 32,2 Bilder/s.
    Verworfen: Verschieben per PPA (37–41 ms statt 27 – der PPA ist durch
    die Anzeige ausgelastet) und NetSurf direkt in den Fensterpuffer
    (nicht mehr nötig).
  - Desktop-Symbole beim Start: `@icon` 923 → 162 ms, Desktop fertig 4,30
    → 3,36 s nach dem Einschalten (`o1_icon_log.txt`,
    `o1_desktop_nachher.png`): Symbole beim Bauen einzeln gepackt
    (`desktop/build.rs`, 50 KB), Desktop im eigenen Puffer gezeichnet und
    in einem Aufruf übergeben; Bild gleich (Prüfsummen der PC-Tests).
  - Gefunden beim Messen: der Browser wurde auf der Wikipedia-Seite beendet
    („Speicher des Programms voll“) – ein progressives JPEG passte bei
    zerstückeltem Heap nicht am Stück; die Bildprüfung fragt jetzt den
    grössten freien Block (`kern::heap::groesster_freier_block`, Test).
  PC: `kern` (schirm, heap), `desktop` (symbole_wie_streifen) grün.
- [x] **O2 ELF-Lader von SD prüfen** (`espressif/elf_loader` auf P4) –
  Ergebnis in STATUS, umsetzen falls tragfähig.
  Ergebnis 23.11. (Komponentenseite und README/CHANGELOG von
  `espressif/elf_loader`, aktuell 2.1.0): ESP32-P4 seit 1.0.0 unterstützt,
  Ausführung aus dem PSRAM (`ELF_LOADER_LOAD_PSRAM`), ESP-IDF ≥ 4.4.3.
  Geladener Code ruft nur ausdrücklich exportierte Funktionen auf
  (`ESP_ELFSYM_EXPORT`-Tabellen, libc-Tabelle); ELF-Programme entstehen in
  einem eigenen ESP-IDF-CMake-Projekt (`project_elf`, `-nostdlib`). Für
  ESP32-OS hiesse das: die KolibriOS-Systemfunktionen (`ksys`/`clayer`) als
  C-Tabelle exportieren und C-Programme mit `project_elf` bauen – technisch
  tragfähig. Nicht umgesetzt: alle Programme aus Auftrag 5 laufen statisch
  eingelinkt (Auftrag 7: „zuerst statisch eingelinkt“); der Bau von
  ELF-Programmen braucht eine zweite Bau-Kette neben Cargo/esp-idf-sys und
  das Verwalten von Speicher für geladenen Code. Siehe Abweichungen.
- [x] **O3 Lizenz** – GPL-2.0-Vermerk für übernommenen KolibriOS-/NetSurf-Code
  und -Daten im Repo. Nachweis: Datei `LICENSES/…` + README-Abschnitt.
  Nachweis 23.11.: `LICENSE` (GPL-2.0, gilt für ESP32-OS als Ganzes),
  neuer Ordner `LICENSES/` mit den Lizenztexten aller fremden Teile, aus den
  heruntergeladenen Quellen unverändert übernommen (GPL-2.0, NetSurf-
  COPYING, MIT je NetSurf-Bibliothek mit ihrer Copyright-Zeile, utf8proc,
  QuickJS-ng aus dem Kopf von `quickjs.h`, zlib, nanomp3 MIT/Apache-2.0,
  minimp3 CC0, Apache-2.0 für ESP-IDF/esp_hosted) und `LICENSES/README.md`
  (welche Datei für welchen Teil); README-Abschnitt „License“ verweist
  darauf, `THIRD_PARTY_NOTICES.md` listet Copyright und Herkunft.
- [x] **O4 Abnahme-Durchlauf 9** – jeder Punkt aus 9 einmal per Autopilot am
  Board. Nachweis: Fotos/Logs.
  Nachweis 23.11. (`docs/nachweise/o4/`, Zuordnung je Punkt in
  `o4_abnahme.txt`): Lauf 1 Desktop nach 3,5 s und alle Pflicht-Programme
  per Touch (Fotos `o4_1_*`), Bildbetrachter aus dem Dateimanager mit
  Wischen und Zoom (`o4_1c_*`), WLAN nach Neustart ohne Eingabe verbunden
  (10,1 s); Lauf 2 Browser: Wikipedia-Suche über HTTPS, Suchbegriff über die
  Bildschirmtastatur, Ergebnisse, Zoom (`o4_2_*`); Läufe 3–6 Spiele vom
  Desktop: Pudding-Panik 55,0, Würfelwelt 27,6, Doom 55,0, Quake 27,5 FPS.
  Unterwegs behoben: Bildbetrachter startete neben dem Dateimanager nicht
  (zu wenig Speicher, als „fehlt“ gemeldet), Doom-Zähler zeigte 29 statt
  35 Bilder/s (misst jetzt über Doom-Tics). Punkte 6/7: O5, O6.
- [x] **O5 1 h Langtest am Board** (inkl. Browser + WLAN) ohne Absturz.
  Nachweis: Log 60 min, keine Panics/Resets.
  Nachweis 23.11. (`docs/nachweise/o5/`): 3700 s über WLAN, NetSurf lädt
  per Autopilot einen Wikipedia-Artikel 36-mal neu (Abrufe gleichmässig
  über die Stunde, alle 200/301/302/304); ein einziger Start, kein Reset,
  keine Panic; Browser-Heap Spitze 7,4 MB von 10 MB, am Ende 4,4 MB;
  Fotos nach 600/1800/3500 s zeigen die fertige Seite
  (`o5_auswertung.txt`, `o5_board_log.txt`, `o5_board_*.png`).
- [x] **O6 STATUS.md aktuell** (was läuft, Messwerte, offen). Nachweis: Datei.
  Nachweis 23.11.: `STATUS.md` mit „Was läuft“ (Stand v1.0 je Bereich),
  „Messwerte“ (O1, O4-Spiele, O7, W1/W4/W7/W8, B0b, P2, K1/K5, Z1),
  „Offen“ (O8 wartet auf OK, Später v1.1, Wenn Zeit bleibt, Grenzen) und
  „Fragen an dich“ (Lizenz der Abbilder, Spieltempo); README auf Englisch
  nachgezogen.
- [x] **O7 Startzeit** (Auftrag 12.9) – Zeit bis zum Desktop messen,
  optimieren, vorher/nachher in STATUS. Nachweis: Boot-Log mit Zeitstempeln.
  Nachweis 23.11. (`docs/nachweise/o7/`, Zeitstempel ab Einschalten):
  vorher Desktop fertig (Symbole gezeichnet) nach 5,57 s, nachher 4,16 s
  (−1,4 s). Ursache: das Startbild wartete fest 1,2 s, bevor es den
  Desktop startete, danach zeichnete `@icon` ~1 s ohne Startbild. Jetzt
  startet `@start` Symbole und Tastaturdienst sofort und hält das
  Startbild, bis die Symbole fertig sind (mindestens 0,5 s, höchstens 3 s,
  Log „Startbild: Desktop bereit nach … ms“), dann die Taskleiste; dabei
  zeigt die Taskleiste keine Dienst-Fenster mehr, die noch den
  Programmnamen tragen (kurz „@icon“). Rest: ~2,0 s Bootloader, Laden und
  PSRAM-Einrichtung bis „ESP32-OS startet“ (ESP-IDF), ~0,8 s Symbole
  zeichnen. PC: `desktop/tests/shell.rs` (Startbild-Bild unverändert).
- [x] **O8 GitHub-Veröffentlichung** (Auftrag 12.10, letzter Punkt) –
  `LICENSE` (GPL-2.0), README auf Englisch mit Fotos und Flash-Anleitung,
  Release v1.0 mit fertiger Firmware, Web-Flasher. Releases nur mit OK des
  Nutzers (Push-Regeln in CLAUDE.md).
  README nennt als bekannte Einschränkung: WLAN-Passwort unverschlüsselt im
  NVS (Auftrag 13.5, keine eFuses).
  **Release-Firmware nie mit `-Wlan` bauen.** Dafür baut man mit
  `bauen_flashen.ps1 -Release`; das Skript bricht ab bei `-Wlan`, bei jeder
  gesetzten Umgebungsvariable `ESP32OS_WLAN_*` (Sitzung/Benutzer/System) und
  wenn SSID oder Passwort aus `wlan.local` im fertigen `.elf`/`.bin` stehen
  (Abbilder werden dann gelöscht). Vorbereitet 22.11.: Prüfung im Skript,
  am PC getestet (Parser ok; Wächter-Block: -Wlan und Variable abgelehnt;
  Byte-Suche mit erfundenen Werten: Treffer abgelehnt, sauberes Abbild
  durch). Offen vor O8: GPL-2.0 (NetSurf/KolibriOS) gegen Apache-2.0
  (ESP-IDF/esp_hosted) für das Binär-Release klären.
  Nachweis: Dateien im Repo, Release-Entwurf; Push erst nach Freigabe.
  Nutzer 23.11.: lokal vorbereiten – Release-Firmware mit `-Release`
  bauen, Web-Flasher-Seite im Repo, Release-Text auf Englisch; kein
  Release veröffentlichen, bis der Nutzer OK sagt.
  → Begründet offen: Abweichung „O8 wartet auf dein OK“ (alles lokal
  vorbereitet und geprüft; Veröffentlichen ist laut Nutzer-Vorgabe und
  Push-Regel 6 erst mit seinem OK erlaubt).
  Stand 23.11. abends (OK des Nutzers): Release „ESP32-OS 1.0“ mit Tag v1.0
  veröffentlicht (9 Dateien, Autor TheUnkn0wnC0DE), Abbilder ohne WLAN-Daten
  und ohne lokale Pfade (`o8_release_paket.txt`). Manuelle Installation mit
  `espflash write-bin` aus den Release-Dateien am Board geprüft
  (`o8_manuell_board_log.txt`). Web-Flasher auf GitHub Pages
  (https://theunkn0wnc0de.github.io/ESP32-OS/), Firmware holt der Workflow
  aus dem Release. Offen: Flashen über den Web-Flasher am Board – der
  eingebaute Browser hat keine Auswahl für serielle Ports, das braucht einen
  Klick des Nutzers in Chrome/Edge.
  Bugfix-Release v1.0.1 (OK des Nutzers, 23.11.): Einstellungen mit 6 MB,
  Paket geprüft (`o8_release_paket_v1.0.1.txt`), Release mit Tag v1.0.1
  veröffentlicht, Web-Flasher liefert 1.0.1 aus. Am Board esp32os.bin von
  v1.0.1 mit espflash nach esp32os_a geschrieben: startet, Statistik-Zeile
  mit grösstem PSRAM-Block (neu in 1.0.1), WLAN verbunden; Nutzer
  bestätigt: Einstellungen öffnen per Touch. Pages
  veröffentlicht nur von main, nicht vom Release-Tag („Deployment failed“):
  nach einem Release `gh workflow run flasher.yml --ref main`.
  ✔ 23.11.: Web-Flasher am Board – Nutzer flasht v1.0.1 in Chrome/Edge
  (ohne „Erase device“), Board startet aus esp32os_a, WLAN-Daten erhalten,
  esp32os_a bitgleich zu esp32os.bin von v1.0.1 (`o8_webflasher.txt`).
  README nennt den Web-Flasher mit URL. Damit O8 erledigt: LICENSE,
  README, Releases v1.0 und v1.0.1, Web-Flasher.
- **Wenn Zeit bleibt** (Auftrag 5): PDF-Betrachter, Kamera-App (OV5647),
  weitere KolibriOS-C-Programme. Reihenfolge (Nutzer 23.11.): zuerst
  PDF-Betrachter, dann Kamera-App; die Kamera-App ist nach „Später (v1.1)“
  verschoben (Nutzer 23.11.: kein Kameramodul am Board), danach weitere
  KolibriOS-C-Programme.
- [x] **Z1 PDF-Betrachter** – PDF-Dateien von SD/intern öffnen (auch aus dem
  Dateimanager), blättern, rollen, zoomen per Touch. Nachweis: PC-Test mit
  echten PDFs (MuPDF, matplotlib), Board-Autopilot, Fotos.
  Nachweis 23.11.: eigener PDF-Leser `desktop/src/pdf.rs` (Querverweis-
  Tabelle und -Strom mit Objektströmen, Suche bei kaputtem xref; Flate,
  LZW, RunLength, ASCIIHex/85, Prädiktoren; Seitenbaum mit Vererbung,
  /Rotate; Pfade, Text mit ToUnicode/Encoding/Breiten, Bilder DCT über die
  JPEG-Einheit und roh in Grau/RGB/CMYK/ICC/Lab/Indexed/Separation/DeviceN,
  Masken /SMask /Mask Schablone, eingebettete Bilder, Strichmuster,
  ExtGState, Deckkraft), 12 Unit-Tests (LZW gegen Pillow-TIFF-LZW,
  Masken-Regeln gegen MuPDF geprüft). PC `desktop/tests/pdfbetrachter.rs`:
  Test-PDFs aus MuPDF (Objektströme, JPEG, PNG mit Transparenz, gedrehte
  Seite) und matplotlib (`desktop/tests/pdf/`), Rollen, Blättern per
  Wischen und Knopf, Zoom per Knopf und zwei Fingern, kaputte und zu grosse
  Datei (Meldung); Fotos `tests/erwartet/z1_*` in gleicher Lage wie die
  MuPDF-Vergleichsbilder. Board (`docs/nachweise/z1/`): Dateimanager im
  Testordner → bericht.pdf antippen → rollen → Seite 2 per Wischen → Seite 3
  per Knopf → zwei Finger 230 % → Diagramm; A4-Seite in 244 ms, Diagramm
  103 ms. Unterwegs behoben: /Rotate 90/270 verschoben, Zwei-Finger-Zoom
  zeichnete je Schritt die ganze Seite (jetzt Vorschau, gezeichnet nach dem
  Loslassen), f64 rechnet der P4 in Software (heisse Schleifen jetzt f32:
  2474 → 244 ms, `z1_board_vorher_log.txt`), Objektströme wurden je
  Objekt neu entpackt (Zwischenspeicher). Grenzen: Abweichung „Z1
  PDF-Betrachter, Grenzen“.
- [x] **Z3 Weitere KolibriOS-C-Programme** – nützliche Programme aus dem
  KolibriOS-Baum, unverändert und wie die übrigen C-Programme statisch
  eingelinkt (`kolibri/build.rs`, `werkzeuge/praefix.py`; ELF-Lader siehe
  O2), im Startmenü unter „Mehr Programme...“. Nachweis: je Programm Foto
  + Bedienung per Touch.
  Nachweis 23.11.: PasswordGen (`programs/other/PasswordGen`) und
  TinyHashView (`programs/other/TinyHashView`, dazu libcryptal MD5/SHA-1/
  SHA-256 unverändert), dazu `@notify` (Meldungen wie notify3, eigener
  Code, `desktop/src/notify.rs`). PC (32 Bit wie das Board):
  `desktop/tests/c_programme.rs` (Passwort erzeugen, kopieren → Meldung,
  schliesst sich nach 4 s; Zeichensätze abwählen → Fehlermeldung, schliesst
  per Antippen; nur Sonderzeichen), `desktop/tests/thashview.rs` (MD5,
  SHA-1, SHA-256 gleich Python hashlib, Kopieren, Einfügen, Vergleichen
  → „matches“), `desktop/tests/menue_start.rs` (beide über Startmenü →
  Mehr Programme). Board (`docs/nachweise/z3/`): Startmenü → Mehr →
  Passwort-Generator → Passwort, Kopieren mit Meldung, Fehlermeldung;
  Startmenü → Prüfsummen → Dateidialog → /sys/bilder/animation.gif →
  Tastatur „Weg“ → MD5 und SHA-256 gleich hashlib (`z3_board2_3_summen`),
  Kopieren mit Meldung. Unterwegs behoben (Kern/Laufzeit): Mausposition
  37.1 und Funktion 9 bei Fenstern ohne Flag „relativ“ wie KolibriOS
  (Checkboxen trafen nicht), Zwischenablage trägt die Grösse ein wie der
  KolibriOS-Kern (Einfügen ging nicht; Lesen stürzte bei leerer Grösse ab),
  C-Programme bekommen argc/argv wie crt0 (TinyHashView stürzte mit Datei
  ab). Auswahl und Grenzen: Abweichung „Z3 …“.

## Offen nach v1.0

- [wartet] **N1 Cookie-Fix in urldb.c veröffentlichen** (eingetragen 23.11.2026)
  – die Release-Firmware v1.0 enthält den lokalen Fix, der öffentliche
  Quellcode noch nicht. Der Patch wird veröffentlicht, sobald NetSurf
  geantwortet hat, spätestens am 23.12.2026 (30 Tage). Bis dahin steht im
  Release-Text das schriftliche Angebot „The complete corresponding source
  code, including all patches, is available on request.“ (GPL). Keine
  Details zur Lücke im Repo, in PLAN/STATUS oder Commit-Nachrichten.
  Nachweis: Commit mit dem Patch auf `main`, Release-Text angepasst.
  25.12.: wartet auf den Nutzer. Die Meldung an NetSurf schickt er selbst; die
  Frist vom 23.12. ist vorbei, darum im Schlussbericht daran erinnern.

## M. VORRANG: Stabilität und Speicher (Nutzer 24.11. abends)

Vor allen anderen Punkten; Teil C und D pausieren (C2-OTA und D4 wurden
noch sauber abgeschlossen). Grund: das System stürzt am Board ständig ab.
Erst M1–M5, dann M6, dann weiter mit C/D.

- [x] **M1 Messen statt raten** – laufend loggen: freier interner RAM,
  freies PSRAM, grösster zusammenhängender Block in beiden, Verbrauch je
  Programm; jeden Absturz mit Grund und Speicherstand festhalten (Meldung
  nach dem Neustart). Zuerst eine Tabelle: was verbraucht wie viel internen
  RAM (WLAN, lwIP, TLS, Tasks/Stapel, Treiber, Kern, Programme).
  Nachweis: Log-Auszug, Tabelle in PLAN.
  Gebaut (24.11., ohne Board): Speicherwacht (`firmware/src/
  speicherwacht.rs`) – jede Sekunde Stand in den Absturzmerker, alle 30 s
  eine Logzeile `SPEICHER t=… intern frei … (Block, Min) PSRAM frei … |
  Programm belegt/Heap (Spitze)`; nach einem Absturz nennt die Meldung den
  Speicherstand der letzten Sekunde (`absturz.c`, `absturz.rs`).
  Mess-Build für die Tabelle (`werkzeuge/board/m1_lauf.ps1`, schaltet
  CONFIG_HEAP_TASK_TRACKING und CONFIG_FREERTOS_USE_TRACE_FACILITY nur
  vorübergehend ein, stellt sdkconfig.defaults byte-genau wieder her):
  Tasks mit Lage des Stapels (intern/PSRAM) und Rest, Heap je Task,
  interne Heap-Bereiche – nach 40 s (Ruhe) und unter Last (`speicherbericht.c`).
  Am PC gebaut (normal und Mess-Build). Tabelle folgt am Board.
  Statisch (ELF, PC): IRAM-Code 116 KB, IRAM-Daten 12 KB, DRAM-Daten 22 KB,
  BSS 17 + 33 KB = 199 KB; die 33 KB waren Variablen der C-Programme
  (Shell-Befehlsgeschichte 22,5 KB u. a.) → per Linker-Fragment
  (`kolibri/kolibri_c/linker.lf`) in den PSRAM: 166 KB statisch.
  Board, Messlauf 1 (24.11., Stabilitäts-Autopilot): Start 331 KB intern
  frei (Block 183); nach dem WLAN-Start 84 KB (Anzeige-Pipeline startet
  gleichzeitig); unter Last 86 KB frei, grösster Block nur 29 KB, Minimum
  59 KB; PSRAM 10,4–12,5 MB frei, Minimum 3–4 MB. 15 von 26 Tasks mit
  internem Stapel (render1 12,7 KB ungenutzt, pthread 11,4, sichern 7,3,
  touch 5, main 5, esp_timer 3,8, wachhund 3,5, audio 3,3). Interner Bereich
  256 KB zu 99 % belegt in 382 Blöcken. render1 hält 125 KB (Bildstreifen).
  Dabei gefunden: (a) Autopilot-Umgebungsvariable zu lang (Windows-Grenze
  32767 Zeichen) → Autopilot jetzt als Datei (`ESP32OS_AUTOPILOT_DATEI`);
  (b) der „freie“ Tipp zum Schliessen des Menüs traf am Board ein
  Desktop-Symbol (Quake, Neustart ins Spiel – kein Absturz) → der
  Startknopf schliesst das offene Menü jetzt (Umschalten), der Autopilot
  tippt nicht mehr auf den Desktop; (c) die Ersteinrichtung startet am Board
  bei jedem Start (Merker „setup“ fehlt). Messlauf 2 (Heap je Task intern/
  PSRAM): der neue Berichtsteil stürzte im Mess-Build ab (Namen beendeter
  Tasks gelesen) – dabei am Board bewiesen, dass die Absturzmeldung jetzt
  den Speicherstand nennt („Absturz von „speicherwacht“: Load access fault
  – Speicher: intern 84 KB frei (Block 29 KB), PSRAM 11501 KB …“). Behoben
  (nur lebende Tasks benannt), Messlauf 3 läuft. Nächster Schritt (M2):
  Bildstreifen der Anzeige im Desktop-Modus in den PSRAM (render1 hält
  125 KB intern; Spiele starten ohnehin neu in ihren eigenen Modus).
  Nachweis: Log-Zeilen `SPEICHER t=…` in jedem Board-Lauf (z. B. m4e:
  „SPEICHER t=20s intern frei 220 KB (Block 84, Min 144) PSRAM frei 3412 KB
  (Block 2816, Min 2887) Pool 11106/14848 KB …“), Absturzmeldung mit
  Speicherstand am Board (Messlauf 2, oben), Tabelle des internen RAM je
  Task bei M2 (Messlauf 3).
- [x] **M2 Interner RAM so leer wie möglich** – alles ins PSRAM, was nicht
  zwingend intern sein muss (WLAN- und lwIP-Puffer, mbedTLS, Stapel wo
  sicher, Kern-Strukturen, Puffer der Programme); grosse Puffer
  (Bildpuffer, Fenster, Schriften) einmal beim Start reservieren. Ziel:
  auch unter Last (Browser + mehrere Programme) dauerhaft ≥ 100 KB intern
  frei. Nachweis: ehrlicher Messwert in PLAN.
  Tabelle (M1, Messlauf 3, 40 s nach Start, intern belegt je Task):
  main 223 KB (Anzeige-Pipeline Kern 0, Stapel der von main gestarteten
  Tasks, Treiber), render1 63 KB (Bildstreifen Kern 1), ipc0 45 KB
  (Start), pthread 22 KB (WLAN/lwIP, 154 kleine Blöcke), sonst < 5 KB je
  Task; statisch 166 KB (IRAM-Code 116, Daten/BSS 50).
  Schritt 1 (24.11.): Bildstreifen der Anzeige im Desktop-Modus in den
  PSRAM (`hw::PIXEL_INTERN`; Spiele starten neu in ihren Modus und behalten
  die internen). Board-Messlauf m2a (Stabilitäts-Autopilot, Browser,
  Programme): **intern frei unter Last 206–208 KB (vorher 86), grösster
  Block 71 KB (vorher 29), Minimum seit Start 131 KB (vorher 59)**, 0
  Abstürze, Desktop 32,8 FPS (vorher ~32). PSRAM-Minimum 2,9 MB (Browser) –
  Thema für M6. Ziel ≥ 100 KB erreicht; Bestätigung im Dauertest M4.
  Nachweis (Dauertests 25.11., je 75 min, Browser, alle Programme):
  intern frei nie unter 210 KB (Lauf 5) bzw. 211 KB (Lauf 6), grösster
  Block 84 KB, Minimum seit Start 144 KB – Ziel ≥ 100 KB erfüllt.
- [x] **M3 Feste Speichergrenzen** – jedes Programm ein festes Budget,
  aufgebraucht → nur dieses Programm endet („Speicher voll“); neue
  Netzverbindungen nur mit genug internem RAM; kein Programm lässt das
  System wegen vollem Speicher abstürzen. Nachweis: PC-Tests, Board-Lauf.
  Gebaut (24.11.): Budgets je Programm gibt es (feste Heaps); neu: ist der
  Heap voll, bedient das System am Board nur noch kleine Notbelegungen
  (≤ 64 KB, höchstens 64, nur bei ≥ 512 KB freiem System-Heap) – sonst
  endet das Programm sofort mit „Speicher voll“ (vorher jede Grösse aus dem
  System → konnte den System-Heap leeren). Puffer, die Programme anfordern,
  nur noch mit Reserve und ohne Abbruch: Fenster (neu, Maximieren, Grösse
  ändern), Bildpunkt-Abfrage, Hintergrundbild (bis 16 MB), Zeigerdatei.
  Netz: neue TCP-Verbindung eines Programms nur mit ≥ 48 KB internem RAM
  (sonst ENOMEM; Kern-Test `kern/tests/netz.rs`), der Browser hatte schon
  32 KB Reserve und begrenzt seine Puffer (Fehlerbericht).
  Nachweis Board: Dauertest Lauf 3 (System-PSRAM bis 0,4 KB knapp) und
  Läufe 5/6 (Pool voll: Browser-Start 2× bzw. 8× mit „Fehler 30“
  abgelehnt) – jeweils 0 Abstürze, 0 Neustarts, 0 „Speicher voll“ des
  Systems; Kern-Test `kern/tests/netz.rs` (Verbindung nur mit 48 KB
  intern), PC-Tests der Notbelegungen. Seit 25.11. dazu: Rückfall am Pool
  vorbei nur mit 2 MB Reserve.
- [x] **M4 Dauertest** – Autopilot ≥ 60 min: alle Programme öffnen und
  schliessen, Menü oft auf/zu, Browser mit vielen Seiten nacheinander,
  Startknopf („Home“) aus dem Browser. Freier interner RAM am Ende = am
  Anfang (sonst Leck), 0 Abstürze. Nachweis: Log, Auswertung.
  Vorbereitet (24.11.): PC-Test `stabil.rs` mit Startknopf aus dem Browser
  (Menü auf, zu) erzeugt `dauertest_autopilot.txt` (10 Runden à 430 s =
  71 min); `werkzeuge/board/m4_lauf.ps1` zählt Abstürze und vergleicht den
  freien internen RAM bei t=20 s mit der letzten Speicherzeile (Leck).
  Lauf 1 (24.11. abends): nach 12 min abgebrochen, kein Absturz – der
  PDF-Betrachter (8 MB Bereich) startete nicht („Fehler 30“, kein Speicher),
  weil der eben geschlossene Musikplayer seinen Bereich erst beim
  Aufräumen freigibt; die folgenden Tipps trafen das Pudding-Symbol →
  Neustart ins Spiel. Intern bis dahin 218 KB frei (Min 144). Behoben: ein
  Start ohne Speicher räumt erst auf und versucht es bis 1 s erneut
  (`kern::starte_mit`); in Autopilot-Builds startet kein Spiel. Lauf 2 läuft.
  S4: Merker setup=1 am Board gesetzt (Log „Ersteinrichtung: schon
  erledigt“), Schliessen mit X gilt jetzt als erledigt (PC-Test).
  **Lauf 2 (24.11., 75 min, `m4b`): 0 Abstürze, 0 Neustarts** (kein Guru,
  abort, Panik, Speicher voll). Interner RAM: Anfang 221 KB, Ende 213 KB
  (−8 KB, gleichmässig ~1 KB je 10 min über alle Programme, grösster Block
  stabil 84 KB, Minimum 145 KB) → Leck-Kriterium **nicht erfüllt**. Dazu 13
  Startfehler „kein Speicher“ bei grossen Programmen (PDF-Betrachter 8 MB,
  Browser 10 MB): PSRAM fragmentiert (grösster Block 11,5 → 6,2 MB bei
  ~10 MB frei). Kern-Tabellen geprüft (Protokoll auf 256 begrenzt, Ordner
  je Faden wird entfernt). Nächste Schritte: (a) Leck mit der Heap-Spur
  (`ESP32OS_HEAP_TRACE`, Werkzeug aus BR1) über mehrere Runden suchen;
  (b) Fragmentierung: Programmbereiche aus einem beim Start reservierten
  Pool statt aus dem System-Heap; Heap des Desktop-Programms @icon 4 MB
  (Spitze 948 KB) verkleinern (Übergang zu M6).
  Lauf 3 (Pool, 4 MB Systemreserve) und Lauf 4 abgebrochen: System hatte
  nur 0,4–1,3 MB PSRAM bzw. der Browser (10,6 MB) fand kein Stück im Pool →
  Reserve 6 MB, @icon 2,5 MB, Dienste 256/256/384 KB.
  **Lauf 5 (25.11., 75 min, m4f): 0 Abstürze, 0 Neustarts**, Browser
  läuft (Heap-Spitze 2,9 MB); 2 Startfehler des Browsers, als die
  Einstellungen (6 MB) bzw. die Musik noch offen waren (Pool voll – Meldung
  statt Absturz, M3). Interner RAM: Anfang 220 KB, Ende 212 KB, tiefster
  Wert 210 KB → wieder −8 KB → Leck-Kriterium nicht erfüllt; Lecksuche mit
  Heap-Spur (`leck_lauf.ps1`) läuft.
  Lecksuche Lauf 1 (25.11.): nach 629 s Neustart – Absturz des Browsers
  (Load access fault in `pthread_mutex_lock` aus `ns_tastatur_fokus`,
  netsurf/src/lib.rs; per addr2line mit der ELF des Mess-Builds). Ursache:
  die statische Sperre `TASTATUR` legte ihren pthread-Mutex beim ersten
  Sperren im Heap des Browsers an; nach dem Ende des Browsers zeigte sie in
  freigegebenen Speicher (dort stand schon „Done“), der nächste Browser
  stürzte ab. D5 fing es nicht ab (Fehler im Sperrcode). Behoben: die Liste
  dient nur den Tests – am Board nicht mehr geführt, am PC im
  Kern-Abschnitt (System-Heap). Alle anderen Statics in Kern, Desktop,
  Kolibri und NetSurf geprüft: sperren schon im Kern-Abschnitt.
  Lecksuche Lauf 3 (25.11., korrigierte Firmware, 0 Abstürze): nach zwei
  Runden (60–885 s) noch 3589 Byte intern belegt in 149 Einträgen (60
  Gruppen) – passt zu −8 KB in 72 min. Grösste Gruppen: 428/384/3×356 B
  (Task-Strukturen noch laufender Programme), 4×84 B, 12×8 B und ~17
  Knoten à 16 B gleicher Bauart (zwei PSRAM- und zwei interne Zeiger),
  Einzelwerte (Umgebung „LANGUAGE=en“ einmalig, Teile einer WLAN-SSID).
  Ohne Aufrufstapel (Heap-Spur ohne Rücksprungadressen) noch nicht
  zugeordnet. Nächster Schritt: Heap-Spur mit Aufrufstapel
  (CONFIG_HEAP_TRACING_STACK_DEPTH) über mehr Runden, die 16-B-Knoten
  zuordnen. M4 bleibt offen.
  **Lauf 6 (25.11., 75 min, m4g, mit Browser-Korrektur): 0 Abstürze, 0
  Neustarts**; intern 220 → 213 KB (−7 KB). 8 Startfehler des Browsers:
  das Startmenü (436 KB) ist beim Start noch belegt, am Board des Nutzers
  war dazu die Uhr offen (der Autopilot trifft dort andere Menüeinträge) –
  grösstes Pool-Stück 10 618 KB, Browser braucht 10 628 KB. Behoben: @menu
  256 KB (Spitze 56 KB). Zuordnung des Lecks: Mess-Build mit Heap je Task
  (`m1_lauf.ps1 -Berichte 450,880,1310,1740`, Ende der Runden 1–4).
  Ergebnis (25.11., Werte aus den Differenzen – der Bericht addierte
  wegen nicht geleerter Felder, behoben in `speicherbericht.c`): kein Task
  wächst von Runde zu Runde; main konstant 160 812 B, ipc0 45 464 B,
  pthread/lwIP 492 B. Intern frei am Rundenende 196/195/195/192 KB – die
  Unterschiede sind kurzlebige Belegungen (Menü und Tastatur beim letzten
  Bericht offen, Speicherwacht). Die −7/−8 KB in 72 min lassen sich so
  keinem Task zuordnen (Grössenordnung ~100 B je Minute, unter der
  Streuung einzelner Berichte). M4 bleibt offen: Kriterium „intern am
  Ende = am Anfang“ nicht erfüllt; 0 Abstürze in drei 75-min-Läufen erfüllt.
  **Nachweis (27.11.):** Ursache des Lecks gefunden (Startboxen der Fäden im
  System-Heap, siehe Q4) und behoben; Dauertest 7 (75 min, finaler Stand
  1.0.4): 0 Abstürze, 0 Startfehler, interner RAM in Ruhe 218 → 217 KB,
  Kern-System konstant (`docs/nachweise/q4/dauertest7.txt`); `m4_lauf.ps1`
  meldet „FERTIG: 0 Abstürze, interner RAM am Ende wie am Anfang“.
- [x] **M5 v1.0.3 vorbereiten** – OK in STATUS erbitten, erst danach C/D.
  Nachweis (25.11.): Version 1.0.3, CHANGELOG, Release-Text
  `docs/release/v1.0.3.md`, Paket `release_paket.ps1 -Version 1.0.3` (keine
  WLAN-Daten, keine lokalen Pfade; private Suchbegriffe nur falsch-positiv –
  `docs/nachweise/v103/release_paket_v1.0.3.txt`). OK des Nutzers 25.11.
  („Ok veröffentliche“), veröffentlicht als Release v1.0.3 auf GitHub
  (main); Web-Flasher bleibt auf 1.0.1. M4 ist dabei offen (Leck −7 KB/h,
  im Release-Text unter „Known issues“).
- [x] **M6 Speicher für Browser und Programme freimachen** (nach M1–M5; Schritt 1 in 1.0.4; **Nachweis:** Bestandsaufnahme, @icon −450 KB, Browser 10 → 10,5 MB, 30 Seiten ohne vorzeitiges Ende; Schritt 2 gemessen und verworfen; Rest als Abweichung) –
  intern nur, was zwingend ist (Interrupts, DMA, Chip-Vorgaben); PSRAM
  aufräumen (was belegt ausser dem Browser wie viel: Kern, Fenster,
  Schriften, Bildpuffer, Spiele-Reserven, Caches; nur bei Bedarf laden);
  den gewonnenen Speicher dem Browser (> 10 MB, grössere Grenzen für JS und
  Seitengrösse) und den Programmen geben. Vorher/Nachher in PLAN: interner
  RAM frei, PSRAM frei, Speicher des Browsers, wie viele der 30 Testseiten
  laden.
  Bestandsaufnahme (27.11., Board und PC):
  - PSRAM 32 MB: Programmcode (XIP aus dem PSRAM) ~6 MB, drei Bildspeicher
    5,5 MB, Programm-Pool 14,8 MB (in Ruhe belegt: @icon 2,6 MB Reserve,
    @tastatur und @taskbar je 0,3 MB → Browser 10,6 MB am Stück), System-Heap
    in Ruhe 2,6 MB belegt / 3,7 MB frei (Speicherwacht jetzt mit
    „Fenster N KB in M“).
  - System-Heap nach dem Start (PC-Bestand `desktop/tests/m6_inventur.rs`,
    `M6_INVENTUR=1`): Hintergrund 640×360 450 KB, Symbolfenster 640×312
    390 KB, Symbol-Zwischenspeicher 15 × 9 KB, sonst klein; am Board dazu
    der doppelte Bildschirmpuffer des Desktops (2 × 450 KB).
  - Schritt 1 (27.11.): Hintergrundbild direkt in RGB565 statt über RGBA
    (`konfig::hintergrund_lesen`, `Bild565`), altes Bild vor dem neuen
    freigegeben: Spitze von @icon mit Bild 1800 → 1350 KB (PC-Test
    `einstellungen`, Grenze 1500 KB); Reserve von @icon 2560 → 1792 KB,
    Browser 10 → 10,5 MB (gleicher Abstand im Pool wie vorher).
    Board 27.11. (30 Testseiten, `br_lauf.ps1`, `docs/nachweise/m6/
    br_10_5_mb_tabelle.md`): 30/30 ohne vorzeitiges Ende, 0 Neustarts –
    wie vorher; 8 Seiten bei 512 KB HTML abgeschnitten (vorher 8), JS „out of
    memory“ 8 (vorher 6): die Seiten füllen den grösseren Heap einfach mit
    (Spitze 10 884 von 11 140 KB). **Kein messbarer Gewinn bei den Seiten** –
    +0,5 MB reichen nicht; grössere Hebel wären die drei Bildspeicher
    (5,5 MB) oder Programmcode aus dem Flash statt aus dem PSRAM (6 MB),
    beide mit Folgen für Tempo bzw. Flash-Schreiben – offen, nächster
    Schritt. M6 bleibt offen.
  - Schritt 2 (27.11., verworfen): Desktop mit 2 statt 3 Bildspeichern →
    Pool 14 848 → 16 384 KB (+1,5 MB für den Browser), aber jedes Bild wartet
    auf den Bildwechsel: Dateimanager wischen 47,2 → 27,5, Browser 31,2 →
    27,6, Menü 15,1 → 3,8 Bilder/s (`docs/nachweise/m6/
    s3_zwei_bildspeicher.txt`) – widerspricht S3 (≥ 30), zurückgenommen.
  - Abschluss: siehe Abweichung „M6 weiterer Speicher nur mit Nachteilen“.

- [x] **M7 Heap im Browser bei Zerstückelung zu langsam** (1.0.5; Fund Q3, Board
  26.11.) – am Ende grosser Seiten (NZZ) arbeitet der Browser über 30 s fast
  nur in seinem Heap: Freigeben (`gross_einfuegen`) und Belegen
  (`gross_suchen`, `zusammenfuehren`) gehen linear durch die Liste der
  freien Blöcke; bei tausenden Bruchstücken wird das quadratisch, die
  Anzeige steht (Log: keine `ns_takt`-Zeilen, Sperre „von diesem Faden“).
  Ziel: Freiliste nach Grösse/Adresse mit logarithmischer Suche (z. B.
  Grössenklassen für grosse Blöcke oder Baum), Messung mit dem Zähler
  `heap::zaehler` vorher/nachher, Board-Lauf br ohne Stillstand.
  Ursache (27.11., PC-Test `heap::tests::zerstueckelt_ohne_lange_suche`:
  Heap füllen, die Hälfte verstreut freigeben, dann grosse Blöcke und
  gemischt weiter): findet eine grosse Belegung keinen Platz, führt
  `zusammenfuehren` alle kleinen freien Stücke in die grosse Liste – die
  nicht verschmolzenen blieben dort für immer, tausende Einträge, jedes
  weitere Einfügen und Suchen lief durch alle. **152,6 Knoten je Aufruf.**
  Behoben: klein gebliebene Stücke gehen nach dem Verschmelzen zurück in
  ihre Klassen (`groesster_freier_block`/`freie_bloecke` sehen sie dort)
  → **25,8 Knoten je Aufruf** (Grenze im Test 50).
  Board vorher (27.11., gleicher Lauf wie M6 ohne diese Korrektur): auf der
  NZZ (Seite 20) 40,9 s ohne `ns_takt`, dann musste die Seitenliste den
  Browser anhalten („Angehalten“, Heap-Sperre gesetzt, Heap verworfen).
  Board nachher (27.11., `docs/nachweise/m6/br_m7_tabelle.md`): NZZ normal
  beendet, kein Zwangsanhalten (0 statt 1), JS „out of memory“ 6 statt 8 –
  aber die SRF (Seite 5) endete erstmals mit „Speicher voll“. Ursache passt
  zum PC-Test: klein gebliebene Stücke in Klassen genau ihrer Grösse
  bedienen keine kleineren Anfragen mehr (vorher First-Fit nach Adresse in
  der grossen Liste) → mehr Verschnitt: 831 statt 717 Fehlschläge; Versuch
  „nächstgrössere Klasse teilen“ noch schlechter (934). **Ergebnis nicht
  eindeutig ok → M7 nicht in 1.0.4** (Vorgabe des Nutzers 27.11.); der
  Heap bleibt für 1.0.4 auf dem Stand aller Dauertests, die Korrektur liegt
  im Verlauf (Commit 7f7c326). Für 1.0.5: Struktur, die nach Adresse
  verschmilzt (First-Fit-Packung) und trotzdem logarithmisch sucht (z. B.
  Grenzmarken an den Blöcken + Grössenklassen für grosse Blöcke).
  **1.0.5 (27.11. vormittags):** grosse freie Blöcke in einem Treap nach
  Adresse; jeder Knoten kennt die grösste Grösse seines Teilbaums. „Niedrigste
  Adresse, die passt“ (bisherige First-Fit-Regel), Einfügen und Verschmelzen
  in O(log n); die Knoten liegen in den freien Blöcken, Priorität = Hash der
  Adresse. PC-Test `zerstueckelt_ohne_lange_suche`: **717 Fehlschläge und
  6036 lebende Blöcke wie beim alten Heap** (gleiche Verteilung, kein
  zusätzlicher Verschnitt), 2,36 statt 9,27 Mio. besuchte Knoten; alle
  Kern-Tests grün (64 Bit, i686).
  **Nachweis Board (27.11., 30 Testseiten, `docs/nachweise/m7/`):** ohne M7
  NZZ 41 s Stillstand + Zwangsanhalten; erste Fassung SRF „Speicher voll“;
  **Treap: 0 vorzeitig beendet, 0 angehalten, 0 Neustarts**, keine Lücke über
  25 s, JS „out of memory“ 7 (vorher 8 bzw. 6), abgeschnitten 8 wie vorher.
  Alle Tests grün (FEHLER=0 nach dem Ordnen der Zähler-Tests).

- [x] **M8 Leerer System-Heap bricht das System ab** (1.0.5. **Nachweis 27.11.:** Entwicklungs-Build `ESP32OS_SYSTEM_RESTKB=600` füllt den System-Heap 20 s nach dem Start bis auf 600 KB (`stabil_lauf.ps1 -SystemRestKB 600`), dann 40 min Stabilitätsrunde: **0 Abstürze, 0 abort(), 0 Neustarts**; 1178 Ablehnungen statt Absturz (100 Programmstarts unter der Reserve, 1078 Fenster), tiefster Wert 264 KB frei; `docs/nachweise/m8/system_heap_voll.txt`. Abweichung: siehe „M8 Meldung bei leerem System-Heap“. Fund Q4, Dauertest
  26.11.) – im ersten 75-min-Lauf blieben zwei Wetter-Apps offen (Autopilot
  schloss das leere Fenster nach abgebrochener Ortssuche nicht; behoben: die
  App endet dann), der System-PSRAM fiel von ~2 MB auf 38 KB. Danach wies der
  Kern Fenster richtig ab („zu wenig Systemspeicher“), aber das Startmenü
  stürzte ab („Speicher voll“) und eine Belegung von 9216 Bytes im
  System-Heap (vermutlich das 48×48-Symbol der Absturzmeldung) endete in
  `abort()` → Neustart nach 53 min. Ziel: unter einer Reserve keine
  Programme mehr starten und Meldungen ohne neue Belegung im System-Heap
  zeigen; Belegungen des Kerns im System-Heap auf Fehlschlag prüfen statt
  abzubrechen. Nachweis: Dauertest mit absichtlich vollem System-Heap.
  Stand 26.11. nachmittags:
  - Kein Programmstart unter 512 KB System-Heap (Systemdienste „@…“
    ausgenommen), Test `kein_start_bei_knappem_system_heap`.
  - Dauertest 2 (Wetter behoben): wieder abort() nach 66 min. Backtrace mit
    dem gesicherten ELF: `desktop::shell::meldung` → `symbol()` kopiert das
    48×48-Symbol im Kern-Abschnitt (System-Heap). Behoben: unter Reserve
    entpackt das Programm das Symbol selbst (eigener Heap, kein
    Zwischenspeicher); `kern::sys::system_belegung_moeglich`.
  - Ursachen des Absinkens: (a) am Board blieb einmal `basic_gui` offen
    (Autopilot ist zeitgesteuert, ein Tipp ging nach dem Browser daneben) –
    jetzt beendet der Autopilot zu Beginn jeder Runde alle offenen Programme
    und schreibt ihre Namen ins Log (Ereignis `t:0:0:9`, Test
    `autopilot_aufraeumen`); (b) ein langsames Absinken des freien PSRAM um
    etwa 110 KB je Runde, auch in den Läufen von 1.0.3 (m4f/m4g: 3,4 → 0,8
    MB in 72 min). PC-Test `leck_system` (i686, alle Programme 4× öffnen und
    über das Kreuz schliessen, Zähler `kern::system_belegt`): **kein
    Programm lässt im Kern-Allokator etwas zurück** – das Absinken am Board
    liegt ausserhalb (ESP-IDF/Treiber: TLS, HTTP, JPEG, Audio, …). Die
    Speicherwacht schreibt dazu jetzt „Kern-System … KB“; der nächste
    Dauertest zeigt, ob der Kern-Anteil gleich bleibt.
  - Dauertest 3 (26.11. 15:45, 75 min, `m4_lauf.ps1`): **0 Abstürze, 0
    Neustarts**, in keiner der 10 Runden blieb ein Programm offen; interner
    RAM 220 → 211 KB. Aber: freier PSRAM plus „Kern-System“ bleibt konstant
    (~5935 KB) – der Verlust liegt **im Kern-Allokator am Board**, etwa 108
    KB je Runde in Stufen (3495 → 3603 → 3715 → 3823 … → 4827 KB), jeweils
    in Zeitfenstern mit den Notizen. Am PC (auch mit SD-Ordner) lassen die
    Notizen nichts zurück. Nächster Schritt: Board-Lauf mit der Zuordnung je
    Programm (Kern loggt beim Ende eines Programms den Zuwachs des
    System-Heaps seit seinem Start, „System-Heap: X endete, +N KB“).
  - **Ursache gefunden (26.11. abends):** `shell::symbol()` (auch
    `anwendungen()` und `konfig::hintergrund()`) klonte im Kern-Abschnitt –
    die Kopie lag im System-Heap. Am PC läuft beim Ende eines Programms das
    Abwickeln (Destruktoren), am Board wird der Task ohne Abwickeln
    gelöscht: das Startmenü (endet, wenn man darin ein Programm startet)
    liess so je Öffnen 12 Symbole × 9216 Bytes = 108 KB liegen. Jetzt
    entsteht die Kopie im Heap des Programms (geschützter Abschnitt).
    Dabei Fehler gemacht und behoben: die Mutex der Standardbibliothek legt
    ihr Sperrobjekt beim ersten Sperren im Heap des Sperrenden an – zuerst
    im Programm gesperrt, zeigte sie nach dessen Ende ins Leere („failed to
    lock mutex: Invalid argument“, Neustart nach 7 min im Dauertest 4);
    jetzt wird jede gemeinsame Mutex vorher im Kern-Abschnitt gesperrt
    (`shell::sperre_vorbereiten`).

## S. Bedienung (Nutzer 24.11. abends; nach den Speicher-Punkten M, Stabilität hat Vorrang)

- [x] **S1 Taskleiste im selben Bild** – Fenster und Eintrag in der
  Taskleiste erscheinen (und verschwinden) im selben Bild; Taskleiste per
  Ereignis statt per Abfrage. Nachweis: PC-Test (Bild nach Öffnen/
  Schliessen), Board-Foto/Messung.
  Stand 24.11. (PC): Die Taskleiste fragte alle 500 ms ab. Jetzt meldet
  sie sich beim Kern als Beobachter der Fensterliste
  (`sys::fensterliste_beobachten`); neues/geschlossenes/aktiviertes/
  minimiertes Fenster und Titeländerung lösen sofort ein Neuzeichnen aus
  (`Welt::liste_geaendert`). PC-Test `desktop/tests/taskleiste_sofort.rs`:
  Eintrag erscheint und verschwindet < 150 ms nach dem Fenster (3 Runden).
  Offen: Board-Messung.
  Nachweis Board (25.11., Rundgang `s5_lauf.ps1`, 19 Programme öffnen und
  schliessen, Log „Taskleiste: Eintrag N ms nach der Fensteränderung“, 129
  Messungen): Median 26 ms, 75 % unter 35 ms (ein Bild bei ~28 Bildern/s),
  höchstens 82 ms; vorher bis 500 ms (Abfrage). `docs/nachweise/q1/
  s1_taskleiste_zeiten.txt`. Abweichung: nicht immer im selben Bild – in
  einem Viertel der Fälle ein bis zwei Bilder später (Fenster und
  Taskleiste werden in verschiedenen Fäden gezeichnet).
- [x] **S2 Dateimanager flüssig scrollen** – so flüssig wie der Browser
  (32 fps): nur den sichtbaren Teil neu zeichnen, Symbole und Einträge
  zwischenspeichern. Nachweis: fps vorher/nachher am Board.
  Stand 24.11. (PC): Jeder Blätterschritt zeichnete das ganze Fenster neu
  (Rahmen, Geräteleiste, Knopfleiste) und mischte jedes Symbol neu
  (Kopie 4 KB je Zeile). Jetzt: `liste_blaettern` entfernt nur die Knöpfe
  der bisher sichtbaren Zeilen und zeichnet Liste und Bildlaufanzeige neu;
  Symbole fertig auf die Zeilenfarbe gemischt im Zwischenspeicher
  (`sym_auf`). PC-Test `desktop/tests/dateimanager_blaettern.rs`: nach
  4 Blätterschritten gleicht das Bild jeweils dem vollen Neuzeichnen
  (auch das Teilbild aus den Dirty-Rects), die Knöpfe der neuen Zeilen
  stimmen (oberste Zeile öffnet die Datei dort, Zurückblättern öffnet den
  ersten Ordner); mit absichtlich entferntem Leeren der Bildlaufspur
  schlägt er fehl. Offen: fps am Board (mit S3).
  Nachweis (Board, S3-Lauf 24.11., gleicher Autopilot, nur der
  Dateimanager getauscht): Blättern **vorher 17,8 Bilder/s** (Fläche
  185 762 px/Bild, Compositor 9,2 ms) → **nachher 25,2 Bilder/s** (101 221
  px/Bild, 4,4 ms); Browser im selben Lauf 24,9 bzw. 24,7 – so flüssig wie
  der Browser. 0 Abstürze. Grenze ≥ 30: siehe S3.
- [x] **S3 Oberfläche allgemein** – per Autopilot messen, wo die Bildrate
  einbricht (Fenster öffnen/schliessen, Menü, Scrollen in allen
  Programmen, Tastatur); schlimmste Stellen zuerst; Ziel überall ≥ 30 fps
  beim Scrollen, keine sichtbaren Verzögerungen beim Öffnen/Schliessen.
  Nachweis: Vorher/Nachher-fps in PLAN.
  Messung gebaut (24.11.): PC-Test `desktop/tests/fps_lauf.rs` prüft den
  Ablauf und erzeugt den Autopiloten (Ruhe, Menü 6× auf/zu, Rechner 3×
  auf/zu, Dateimanager wischen, Tippen auf der Bildschirmtastatur in den
  Notizen, Browser wischen); `werkzeuge/board/s3_lauf.ps1` mit
  `s3_auswertung.py` mittelt die Log-Zeilen „Desktop: … Bilder/s neu“ je
  Phase. Board 24.11. (neue Bilder je s, Mittel / Fläche je Bild):

  | Phase | vorher | nachher |
  |---|---|---|
  | Dateimanager wischen | 17,8 (185 762 px) | 25,2 (101 221 px) |
  | Browser wischen | 24,9 | 24,7 |
  | Tastatur tippen | 15,3 (128 416 px) | 15,0 (99 905 px) |
  | Menü auf/zu | 3,4 | 3,8 |
  | Fenster auf/zu | 2,5 | 2,2 |

  (Menü, Fenster, Tastatur: so viele Bilder, wie sich etwas ändert – die
  Tipps kommen alle 0,3–0,7 s; wischen: 0,5 s Bewegung, 0,25 s Pause.)
  Ursache der Grenze bei ~25–29: die Anzeige zeigt Bilder im 55-Hz-Takt des
  Panels; braucht ein Bild länger als 18 ms, kommt es erst einen Takt
  später → höchstens 27,5 Bilder/s (Log „28,7 FPS, PPA 25 ms“ beim
  Blättern: der PPA vergrössert die geänderten Zeilen 640×360 → Panel in
  ~25 ms). Siehe Abweichungen „S3“. Offen: Ausgabeweg schneller (≤ 18 ms
  je Bild beim Blättern), dann erneut messen.
  **Ausgabeweg umgebaut (27.11.):** Messung am Board (Entwicklungs-Build
  `ESP32OS_PPA_MESS`, `firmware/src/ppa_mess.rs`,
  `docs/nachweise/s3/ppa_messung_27_11.txt`): der PPA schafft 39–44 MB/s,
  gleich ob Blöcke 1280×16 oder ×128, gedreht oder nicht – grössere Blöcke
  helfen nicht. Die CPU verdoppelt und dreht mit 55–63 MB/s je Kern
  (gecacht; am Cache vorbei nur 24 MB/s). Gemischt CPU+PPA in denselben
  Bildspeicher geht nicht: jeder PPA-Auftrag verwirft vorher den Cache über
  den ganzen Bildspeicher (ESP-IDF `ppa_srm.c`, M2C). Deshalb gibt im
  Desktop-Modus jetzt die CPU aus (`present::drehen_verdoppelt`, beide
  Kerne, gleiche Streifenverteilung), Spiele bleiben beim PPA; den Cache
  schreibt das Anzeigen zurück (`esp_lcd_panel_draw_bitmap`). PC-Test
  `present::tests::drehen_verdoppelt_wie_ppa` (Bild gleich dem PPA-Weg,
  beide Drehrichtungen; `pudding-core` jetzt in `alle_tests.sh`).
  Dabei gefunden: seit der Fotopause im Autopiloten (Dauertest 5) kamen
  die Fotos im Ablauf je Foto ~7 s zu früh – Fotozeiten mit Autopilot jetzt
  auf dessen Uhr, Lauf-Skripte zeichnen je Foto 8 s länger auf.
  Board 27.11. (`s3_lauf.ps1`, gleicher Ablauf, neu erzeugt;
  `docs/nachweise/s3/s3_vorher_27_11.txt`, `s3_nachher_27_11.txt`), neue
  Bilder je s im Mittel:

  | Phase | vorher | nachher |
  |---|---|---|
  | Dateimanager wischen | 25,2 | **47,2** |
  | Browser wischen | 24,6 | **31,2** |
  | Menü auf/zu | 3,5 | 15,1 |
  | Fenster auf/zu | 2,7 | 6,8 |
  | Tastatur tippen / schnell | 10,2 / 13,7 | 10,5 / 15,8 |

  Ausgabe je Bild beim Blättern 34–38 → 21–25 ms, Pipeline 28–31 → 48–50
  Bilder/s (Panel 55 Hz). Tastatur: so viele Bilder, wie Tasten kommen.
  **Nachweis:** Tabelle oben (Board), Rundgang aller 19 Programmfenster mit
  der CPU-Ausgabe ohne Bildfehler (`docs/nachweise/s3/cpu_ausgabe_*.png`),
  0 Abstürze; alle Tests grün (FEHLER=0).
- [x] **S4 Ersteinrichtung** – Schliessen mit dem X gilt als erledigt
  (kommt nicht bei jedem Start wieder); am Board des Nutzers den Merker
  setup=1 setzen. Nachweis: PC-Test, Board-Log „schon erledigt“.
  Nachweis: PC-Test `desktop/tests/ersteinrichtung_kreuz.rs` (X → Merker
  setup=1, nach Neustart keine Ersteinrichtung); Merker am Board einmal
  gesetzt (Build mit `ESP32OS_SETUP_ERLEDIGT`), danach in jedem Lauf mit
  normaler Firmware Log „Ersteinrichtung: schon erledigt“ (M4-Lauf 24.11.,
  I (3583)).

- [x] **S5 Fensterränder einheitlich** (Nutzer 24.11. spät, nach dem
  aktuellen Schritt) – beim Editor-Fenster und beim Passwort-Generator
  wirkt der obere Rand abgehackt. (1) Ursache finden (Titelleiste,
  Rahmen, Position oder Höhe falsch berechnet?); (2) jedes Programm per
  Autopilot öffnen, Bildschirmfoto (bildschirmfoto.py), oberen Rand,
  Titelleiste, alle Ränder und Ecken vergleichen; (3) alle betroffenen
  Programme beheben, alle Fenster einheitlich und sauber; (4) Nachweis:
  Fotos aller Programme vorher und nachher, PC-Test, der für jedes
  Programm prüft, dass die Titelleiste vollständig und gleich gezeichnet
  ist.
  Ursache (24.11.): KolibriOS-Programme ohne Flag „relativ“ (Stil 0x13/
  0x14: PasswordGen, TinyHashView, Beispiel-GUI) zeichnen in
  Fensterkoordinaten und rechnen mit der Titelleiste des KolibriOS-Skins
  (22 px); unsere Touch-Titelleiste ist doppelt so hoch (Skin ×2) – ihr
  Inhalt lag in der unteren Hälfte der Titelleiste. TinyHashView ist dazu
  breiter als der Bildschirm und zeichnete über den rechten Rand.
  Behoben im Kern: solche Fenster sind um die Mehrhöhe (`versatz`) höher,
  Zeichnen, Knöpfe, Maus (37.1) und Clientbox (9) liegen um `versatz`
  tiefer; in Fenstern mit Skin zeichnen sie und ihre Knöpfe nur im
  Arbeitsbereich (Titelleiste und Rahmen bleiben ganz).
  PC-Test `desktop/tests/fenster_raender.rs` (i686, 21 Programme): je
  Programm Foto und Vergleich von Titelleiste, linkem, rechtem und unterem
  Rand mit der Neuzeichnung des Kerns, Fenster ganz auf dem Bildschirm.
  Vorher (alter Kern): basic_gui 2736, passwordgen 1149, thashview 540
  Bildpunkte in der Titelleiste, thashview 330 im rechten Rand; nachher:
  alle 21 sauber. Fotos `desktop/tests/erwartet/s5/vorher|nachher/`.
  Board-Ablauf `desktop/tests/fenster_board.rs` → `s5_lauf.ps1` (18
  Programme über das Startmenü, je ein Foto). Offen: Board-Fotos vorher/
  nachher. Hinweis: Notizen, Dateimanager, Einstellungen und Boxlib liegen
  bei y = 0 (bündig oben) – Titelleiste vollständig; ob „Editor“ eines
  dieser Fenster meint, steht in STATUS (Frage).
  Nachweis Board (25.11., `s5_lauf.ps1`, 18 Programme über das
  Startmenü, je ein Foto mit bildschirmfoto.py, 0 Abstürze): vorher (Kern
  vor S5) überdeckt der Inhalt von PasswordGen und Beispiel-GUI die
  Titelleiste, nachher sind alle 18 Titelleisten und Ränder vollständig –
  `docs/nachweise/s5/board_vorher_*.png`, `board_nachher_*.png`, dazu
  PC-Fotos `pc_vorher_*`/`pc_nachher_*`.

## Q. Qualität (Nutzer 25.11.; vor Teil C und D, die offen bleiben)

Ziel: keine neuen grossen Funktionen (ausser Wetter-App und Browser), alles
von A bis Z polieren, bis es sich wie ein fertiges Produkt anfühlt.

- [x] **Q1 Rundgang durch jedes Programm** (Desktop, Taskleiste, Menü,
  Tastatur, Ersteinrichtung, alle Programme, Spiele-Start) – per Autopilot
  öffnen, bedienen, Bildschirmfotos, kritisch prüfen: Aussehen (Ränder,
  Titelleisten, Abstände, Schriften, Farben, Symbole einheitlich, nichts
  abgeschnitten/verrutscht); Bedienung (Touch-Flächen gross genug,
  sofortige sichtbare Rückmeldung, Zurück und Schliessen überall gleich);
  Texte (Deutsch/Englisch vollständig und korrekt, keine Platzhalter,
  verständliche Meldungen statt Fehlernummern); Randfälle (leere Listen,
  sehr lange Dateinamen, keine SD-Karte, kein WLAN, voller Speicher); Tempo
  (keine sichtbaren Verzögerungen beim Öffnen/Schliessen, Tastatur von 15
  auf ≥ 25 fps). Alle Funde als Liste hier, nach Schwere sortiert, der Reihe
  nach beheben. Nachweis: Fotos vorher/nachher je Programm.
  Funde (Stand 25.11., aus den Board-Fotos aller 18 Programme vom S5-Lauf
  und Durchsicht des Codes; nach Schwere):
  1. hoch – Programm startet aus dem Menü nicht (z. B. Speicher voll): man
     sah nichts, die Meldung stand nur im Log. **Behoben:** Meldung
     „Programm nicht gestartet“ mit Grund in Worten (zu wenig Speicher – andere
     Programme schliessen / fehlt / zu viele Programme); PC-Test in
     `desktop/tests/shell.rs`.
  2. mittel – Konsole: bei jedem Start „File '/sys/settings/.shell' not
     found“. **Behoben:** ohne Startskript keine Meldung (shell.c).
  3. mittel – Musik: leere Liste sagte „No MP3 files“, spielt jetzt auch
     WAV. **Behoben:** „Keine Musikdateien (MP3, WAV) in …“.
  4. niedrig – Taskleiste: zu lange Titel hart abgeschnitten („Notes -
     Einkau“). **Behoben:** mit „..“ am Ende.
  5. mittel – Notizen am Board zeigen drei Test-Notizen
     („qasdfghjkl1234567“) aus früheren Board-Tests im Ordner von ESP32-OS
     auf der SD-Karte. Offen: Frage in STATUS (löschen?).
     **Erledigt (26.11., OK des Nutzers):** Entwicklungs-Build
     `ESP32OS_TESTNOTIZEN_LOESCHEN` löschte die drei Dateien
     `qasdfghjkl1234567890qwer*.txt` (Inhalt nur die getippte Testfolge),
     andere Dateien gab es im Ordner nicht; Log
     `docs/nachweise/q1/testnotizen_geloescht.txt` (vorher 3, nachher 0).
  6. niedrig – Dateimanager: im Papierkorb sind „SD-Karte“ und
     „Papierkorb“ gleichzeitig hervorgehoben. **Behoben:** im Papierkorb
     nur „Papierkorb“ (Foto `d4_papierkorb` im PC-Test).
  7. Tempo – Tastatur „15 fps“: gezählt werden nur geänderte Bilder bei
     2,5 Tipps/s; die Anzeige läuft beim Tippen mit 24–29 Bildern/s (Log
     „FPS“ im S3-Lauf). Offen: Messung mit schnellem Tippen, Ziel ≥ 25 bei
     jedem Tastendruck.
     Board 25.11. 21:30 (S3-Lauf mit neuer Phase „tastatur_schnell“, 58
     Tasten mit 6–7 Tasten/s in den Notizen): **15,9 Bilder/s, Fläche
     174 725 px je Bild (≈ 640 × 273), Compositor 9,9 ms** – ein Tastendruck
     zeichnet fast den ganzen Bildschirm neu, nicht nur Taste und Textzeile.
     Nächster Schritt: am PC je Tastendruck die Dirty-Fläche messen
     (`sys::Schirm::letzte_flaeche`), Ursache finden (Notizen zeichnen das
     ganze Fenster? Tastatur wandert mit der Schreibmarke
     `notizen::feld_melden` → `textfeld_lage`?), beheben, PC-Test mit
     Grenze je Tastendruck, Board erneut messen (Ziel ≥ 25).
     **Behoben (25.11. 22 Uhr):** Ursache – jeder Tastendruck in den
     Notizen zeichnete das ganze Fenster (Rahmen, Knöpfe, Liste, Text);
     jetzt nur der Textbereich (`notizen::text_zeichnen`), das ganze Fenster
     nur, wenn sich Titel/Speichern/Meldung ändern. Board, gleiche Phase:
     Fläche je Bild 174 725 → 74 804 px, Compositor 9,9 → 0,84 ms, Anzeige
     (Pipeline-FPS) **vorher 24–30, nachher 31–33,5 Bilder/s**, Ausgabe je
     Bild 50–57 → 24–41 ms. „Bilder/s neu“ (14,4) zählt nur geänderte
     Bilder und ist durch die Tipprate begrenzt (~2 Bilder je Taste bei 6–7
     Tasten/s).
  8. mittel – Startknopf schloss ein gerade (durch Tipp daneben)
     geschlossenes Menü, das noch in der Prozessliste stand, statt ein neues
     zu öffnen. **Behoben:** umgeschaltet wird nur, wenn das Menü noch ein
     Fenster hat (`shell::starten`).
  9. Hinweis – mit „Wetter“ hat das Hauptmenü 11 Einträge und drei Spalten
     über die ganze Breite (y = 29 bis Taskleiste). Folge: die Board-
     Autopiloten (stabil, dauertest, s3, s5, c1) neu erzeugen, bevor sie am
     Board laufen; Test `browser_menue` tippt zum Schliessen jetzt auf die
     Titelleiste des Browsers.
  10. mittel – Randfälle (PC-Test `desktop/tests/randfaelle.rs`): ohne
     SD-Karte und ohne Netz öffnen Dateimanager (nur „Intern“ und
     Papierkorb), Notizen („keine Notizen“), Musik, Wetter (Ortssuche),
     Einstellungen ein Fenster, kein Absturz; sehr lange Dateinamen werden
     mit „..“ gekürzt; leerer Ordner. Fotos `q1_rand_*.png`. Dabei gefunden:
  11. mittel – sichtbare Texte mit „…“ und „–“ (die Systemschrift kennt sie
     nicht → Kästchen): Musik (gekürzter Pfad), „Lädt…“ (Bild-/PDF-
     Betrachter), Startfehler „zu wenig Speicher – …“, „Installiert –
     Neustart…“. **Behoben:** „..“, „...“ und „-“.
  Board-Fotos nachher (25.11. abends, 19 Programme, 0 Abstürze):
  `docs/nachweise/q1/board_nachher_*.png` – Version 1.0.3, Kachel
  „Wetter-Ort“, Konsole ohne Startfehler, Musiktext, „PasswordGen ..“ in
  der Taskleiste; vorher: `docs/nachweise/s5/board_nachher_*.png`.
  Am Nachmittag nicht geprüft (Board nicht erreichbar): Fotos
  nachher je Programm, Randfälle am Board (keine SD, kein WLAN).
  Abschluss (25.11. 22:30): Ersteinrichtung (Fotos `p4_sprache` … `p4_fertig`,
  DE/EN, 5 Schritte) und Spiele-Start (Ordner „Spiele“ mit Pudding Panic,
  Cube World, Doom, Quake – `s0_ordner_spiele`) per PC-Autopilot geprüft,
  ohne Fund. Nachweis: Board-Fotos `docs/nachweise/q1/board_nachher_*.png`
  (19 Programme, 0 Abstürze), Tastatur 31–33,5 Bilder/s (S3-Lauf q1b),
  Randfälle-Test grün (`randfaelle.rs`, Fotos `q1_rand_*`), alle Tests
  FEHLER=0. Fund 5 (Test-Notizen auf der SD des Nutzers) wartet auf die
  Antwort in STATUS – siehe Abweichungen.
- [x] **Q2 Wetter-App** (ersetzt T2) – Lizenz der ColibriOS-Weather prüfen;
  passt sie nicht: eigene App mit Open-Meteo (frei, kein API-Schlüssel).
  Aktuelles Wetter und Vorschau für mehrere Tage, Standort in den
  Einstellungen (Ortssuche per Touch), Deutsch/Englisch, verständliche
  Meldung ohne WLAN, Symbol auf dem Desktop.
  Lizenz (25.11.): ColibriOS `programs/other/Weather/weather.c` ist GPLv2
  (Kopf „Copyright (C) 2019-2021 Logaev Maxim (turbocat2001), GPLv2“) – die
  Lizenz passt, aber die App nutzt OpenWeatherMap mit API-Schlüssel
  (appid aus der Konfiguration; im Beispiel der Schlüssel des Autors) → passt
  nicht zur Vorgabe „ohne API-Schlüssel“. Deshalb eigene App
  (`desktop/src/wetter.rs`): Open-Meteo (Vorhersage + Geocoding, ohne
  Schlüssel), aktuelles Wetter (Temperatur, Art, Wind, Feuchte, gezeichnetes
  Symbol) und 5 Tage (Wochentag, Symbol, Max/Min); Ortssuche über die
  Bildschirmtastatur, Treffer antippen, Ort in der Konfiguration
  (`konfig::wetter_ort`), in den Einstellungen Kachel „Wetter-Ort“ (startet
  die Suche); Deutsch/Englisch; ohne WLAN „Kein WLAN - in Einstellungen >
  WLAN verbinden“; Symbol auf dem Desktop. Abruf über `kern::abruf`
  (Firmware: HTTPS wie das Update, nur mit WLAN und 48 KB internem RAM).
  PC-Test `desktop/tests/wetter.rs` (Suche „zuerich“ Taste für Taste, Treffer
  antippen, Wetter und Vorschau, Ort gespeichert, Neustart ohne Netz →
  Meldung; Fotos `q2_treffer`, `q2_wetter`, `q2_ohne_wlan`), Unit-Test
  `wetter::tests`.
  Board 25.11. abends (`q2_lauf.ps1`, Wetter über das Startmenü, „zuerich“
  auf der Bildschirmtastatur): erster Lauf „Kein Ort gefunden“ – Open-Meteo
  kennt „zuerich“ nicht, nur „Zürich“. Behoben: ohne Treffer zweite Suche mit
  ue/ae/oe als ü/ä/ö (`wetter::suchvarianten`, Test). Zweiter Lauf: Log
  „Suche 0 "zuerich" ohne Treffer“, dann „Zurich, Canton of Zurich,
  Switzerland – (3.4 °C, Code 61, 5 Tage)“; Foto mit echten Daten
  `docs/nachweise/q2/q2_board_wetter_zuerich.png` (3°, Regen, Wind 4 km/h,
  Feuchte 91 %, Vorschau bis Sonntag); 0 Abstürze. T2 damit erledigt.
- [x] **Q3 Browser: so viel JavaScript und Web wie möglich** – mit den 30
  Testseiten loggen, welche JS-Funktionen, DOM- und Web-APIs fehlen oder
  Fehler werfen und welche CSS-Funktionen nicht unterstützt sind (Liste nach
  Häufigkeit); die häufigsten zuerst nachrüsten, nach jedem Schritt dieselben
  30 Seiten, Vorher/Nachher hier; frei gewordenen Speicher für den Browser
  nutzen (JS-Limit, Heap), soweit stabil; was grundsätzlich nicht geht, unter
  „Abweichungen“. (EFFORT: xhigh empfohlen – NetSurf/QuickJS)
  Messung vorher (BR1-Lauf 25.11., 30 Seiten, Log `ns_js: Fehler`), 61
  JS-Fehler nach Häufigkeit: 34 „SyntaxError: Unexpected token '{'“ (alle bei
  Zeile 1, Spalte 7: `import{…}` in `<script type="module">`), 6
  „unsupported keyword: export“ (ebenfalls Module), 6 „chunk path empty but
  not in a worker“ (Webpack-Chunks), 3 „InternalError: out of memory“, 2
  „invalid assignment left-hand side“, je 1: `Image` fehlt,
  `performance.timing.responseStart`, `document.implementation.hasFeature`,
  `…prototype`/`parentElement`/`document` von undefined, `consent` von null,
  „redeclaration of prefersDark“, „not a function“.
  Schritt 1 (25.11.): NetSurf führte `type="module"` als klassisches Skript
  aus → jetzt übersprungen (auch Import-Maps), `nomodule` läuft – wie ein
  Browser ohne ES-Module (`build.rs` → `script_kopie`). Test
  `module_skripte_uebersprungen` (64 Bit und i686).
  Nachher (Board 25.11. abends, dieselben 30 Seiten): **JS-Fehler 61 → 10**
  (alle Modul-/export-Fehler, Webpack-Worker-Chunks und `Image` weg; übrig 3×
  out of memory, 1× redeclaration, 4× Eigenschaft von undefined/null).
  Seiten 1–20: 13 geladen, 7 abgeschnitten (HTML > 512 KB) – wie vorher.
  **Neuer Fund (Stabilität):** nach Seite 20 (NZZ) liess sich der Browser
  nicht ganz beenden (`zwangsbeenden` → „Verwaist“ nach 5 s: ein Faden
  im Kern, geschützt oder unter der Heap-Sperre); sein Bereich (10 628 KB)
  blieb im Pool, Pool frei nur noch 990 KB – Seiten 21–30 „Browser nicht
  gestartet (-30)“. Nächster Schritt: beim Ergebnis „Verwaist“ je Faden den
  Grund loggen (im_kern, geschützt, Heap-Sperre, Task-Zustand), Lauf
  wiederholen, Ursache beheben; dann Seiten 21–30 erneut messen.
  Lauf 3 (25.11. 20:30, mit Diagnose „Zwangsbeenden … verwaist – Grund je
  Faden“): kein verwaister Browser (27× normal beendet) – tritt nur
  zeitweise auf, Diagnose bleibt drin. Alle 30 Seiten: **21 geladen, 6
  abgeschnitten, 1 Browser beendet (Speicher); JS-Fehler 18 statt 61**
  (übrig: 6× out of memory, je 1× Image, performance.timing,
  implementation.hasFeature, prototype/parentElement/document von
  undefined, redeclaration, invalid assignment, not a function).
  Schritt 2: `new Image()`, `performance.timing`/`navigation`,
  `document.implementation.hasFeature` im JS-Vorspann (`js/vorspann.js`);
  Test `fehlende_apis_schritt2`. Board danach (25.11. 21 Uhr, 30 Seiten):
  **JS-Fehler 18 → 14** (Image, timing, hasFeature weg; übrig 3× out of
  memory, je 1× not a function, prototype/parentElement/document von
  undefined, consent von null, redeclaration, invalid assignment); 22
  geladen, 7 abgeschnitten, 1 Browser beendet; kein verwaister Browser.
  Verlauf JS-Fehler: 61 → 10 (Seiten 1–20) / 18 (alle) → 14.
  Schritt 3 (25.11. nachts): (a) JS-Speicher – statt fester 2 MB bis 6 MB,
  aber nie in die letzten 3 MB des Browser-Heaps (`NS_JS_RESERVE`,
  `js_quickjs.c`, Test `js_reserve_im_heap`); (b) CSS-Lücken zählen
  (Kopie von libcss `language.c` → `c/css_luecken.c`, Zeile `ns_css`,
  Test `css_luecken_gezaehlt`). Board br5 (`docs/nachweise/br/
  q3_schritt3_tabelle.md`): (a) war falsch – gezählt wurde je Fenster,
  vorher galten 2 MB je Laufzeit (je Dokument): **out of memory 3 → 8**
  (Google, SRF, Stack Overflow, heise, Apple neu). Behoben: Zählung je
  Laufzeit, bis 2 MB ohne Reserve (nie weniger als vorher). (b) CSS-Lücken
  nach Häufigkeit (117 Arten, 30 Seiten): `var()` 8677 Deklarationen auf
  18 Seiten, `-webkit-*` 1267, `calc()` 1055, `border-radius` 889,
  `transition` 610, `transform` 547, `box-shadow` 527, `gap` 468, `rgb()`
  468, `fill` 296, `display`-Wert 258, `pointer-events` 250, Grid 232/193,
  logische Eigenschaften (`margin-block-start` 109, `margin-inline-start`
  93, `inline-size` 78 …).
  Schritt 4: CSS-Text vor libcss vorbereiten (`c/css_vorbereitung.c`,
  Kopien von `content/handlers/css/css.c` und `select.c`): eigene
  Eigenschaften sammeln und `var()` ersetzen (Vorrang `:root` auf oberster
  Ebene), `calc()` mit gleichen Einheiten ausrechnen, `rgb()`/`hsl()` in
  Leerzeichen-Schreibweise umschreiben, logische Eigenschaften auf
  links/rechts/oben/unten. Test `css_vorbereitung_wirkt` (Bild
  `q3_css_vorbereitung.png`: Grün über var() mit calc()-Breite und
  margin-inline-start, Blau über var()-Ersatz, Rot über rgb(255 0 0 / 100%)
  im style-Attribut). Nicht nachgerüstet, weil NetSurf sie nicht zeichnet
  (Abweichungen): border-radius, transition, transform, box-shadow,
  animation, filter, mask, Grid/gap.
  Board br7 (26.11., Kern mit verworfenem Heap, CSS vorbereitet): alle 30
  Seiten gestartet (kein verwaister Browser); Fotos
  `docs/nachweise/br/q3_vorher_nachher_br4_br7.png` (links Schritt 2,
  rechts nachher): Google zeigt die Startseite statt der Zustimmungsseite,
  DuckDuckGo lädt die volle Seite statt html.duckduckgo – aber **schwarz**
  (Variablen des dunklen Designs gewannen). Behoben: Vorrang neu (`:root`
  oben 3, in @media 2, andere Regeln 1 – erste gilt, alles mit „dark“ 0 –
  erste gilt, jede andere schlägt sie); Test erweitert.
  Board br8 (`docs/nachweise/br/q3_schritt4_tabelle.md`): 22 geladen, 8
  abgeschnitten (HTML > 512 KB), 0 Browser vorzeitig beendet (Schritt 2:
  1); ohne JS neu geladen 14 (Schritt 2: 18); JS-Fehler 19 (6× chunk path,
  6× out of memory, je 1× Rest); CSS nicht verstanden: `var()` 8677 → 577,
  `calc()` 1055 → 395, `rgb()` 468 → nicht mehr unter den häufigsten,
  logische Eigenschaften → 0; DuckDuckGo hell (weiss/grün), aber nur mit
  „Suche“-Knopf (die App lädt ihre Teile nicht: chunk path).
  Schritt 5: `document.currentScript` (Element des laufenden externen
  Skripts; `js_quickjs.c` setzt `__ns_skript` während `js_exec`) – Bundler
  bestimmen damit ihren Pfad („chunk path empty but not in a worker“, 6×
  DuckDuckGo). Test `current_script` (64 Bit und i686). Dazu: Endgrund des
  Browsers im Log der Seitenliste (`kern::ende_von`).
  Board br9 (`docs/nachweise/br/q3_schritt5_tabelle.md`): **chunk path 6 →
  0**, JS-Fehler 18 (7× out of memory, 2× invalid assignment, 2× OSM is not
  defined, je 1× Rest); 22 geladen, 8 abgeschnitten, 0 vorzeitig beendet.
  Fund: DuckDuckGo leitet wieder auf html.duckduckgo (mit Suchfeld), aber
  ohne Logo. Am PC zeigt dieselbe Seite mit derselben Vorbereitung das Logo
  – am Board hatte vorher die DuckDuckGo-App geladen, und ihre Variablen
  galten weiter (eine Tabelle je Browserstart). Behoben: eine neue Seite im
  Hauptfenster leert die Tabelle (Kopie von `desktop/browser_window.c`);
  Test `css_variablen_je_seite` (schlägt ohne die Korrektur fehl: Seite B
  schwarz statt grün).
  Board br10 (`q3_schritt6_tabelle.md`): 22 geladen, 8 abgeschnitten, 0
  vorzeitig; JS-Fehler 20 (9× out of memory); DuckDuckGo (html) mit Lupe,
  **Logo fehlt weiter** – offen: am PC zeigt dieselbe Seite (keine Skripte)
  mit demselben CSS das Logo (`logo_homepage_mobile…png` als Hintergrund),
  am Board wird das PNG geladen, aber nicht gezeichnet; in Schritt 2 (vor
  der CSS-Vorbereitung) war es am Board zu sehen. Ursache am Board noch nicht
  gefunden; auch i686 (wie das Board 32 Bit) zeigt es am PC – dort kommt das
  PNG als data:-Adresse, am Board später über HTTPS.
  Schritt 6: `ResizeObserver` und `IntersectionObserver` (melden einmal nach
  „load“ mit den Massen aus dem Layout), Test `fehlende_apis_schritt2`.
  Board br11 (26.11. mittags, `q3_schritt7_tabelle.md`): 30 von 30 Seiten
  gestartet, 22 geladen, 8 abgeschnitten (HTML > 512 KB), 0 vorzeitig
  beendet, 0 Neustarts; JS-Fehler 17 (6× out of memory, 2× invalid
  assignment, 2× OSM is not defined, je 1× Rest – ResizeObserver weg). Nach
  Seite 20 stand der Browser wieder mit seiner eigenen Heap-Sperre (Log
  „zuletzt genommen von diesem Faden – Heap verworfen“): Zwangsbeenden griff,
  Seiten 21–30 liefen. Ursache: siehe neuer Fund M7.
  **Abschluss Q3 – Verlauf (alle 30 Seiten):** JS-Fehler 61 → 18 (Module
  übersprungen) → 14 (Image, timing, hasFeature) → 16–20 (mehr Seiten
  behalten JS) → 17 (currentScript, Beobachter); „chunk path“ 6 → 0;
  Neuladen ohne JS 18 → 16; vorzeitig beendete Browser 1 → 0; CSS nicht
  verstanden: `var()` 8677 → 600–800, `calc()` 1055 → ~400, `rgb()` 468
  → 0, logische Eigenschaften → 0. Grundsätzlich nicht möglich (Abweichungen
  „Q3 CSS“ und „Q3 Speicher“): Rundungen/Schatten/Übergänge/Grid,
  JS-lastige Seiten über dem Speicher des Browsers, HTML über 512 KB.
  Offen (Abweichungen „Q3 DuckDuckGo-Logo“): Logo auf html.duckduckgo am
  Board.
- [x] **Q4 Abschluss** – Review-Subagent prüft das ganze Qualitäts-Update
  gegen diesen Auftrag; 60-min-Dauertest per Autopilot, 0 Abstürze, kein
  Speicherleck; nächste Version vorbereiten (README, CHANGELOG,
  Release-Paket, Release-Check, Bildschirmfotos im README aktualisieren), OK
  in STATUS erbitten; Web-Flasher erst nach dem OK aktualisieren.
  **Nachweis (27.11.):** Reviews 25.11. (7 Befunde) und 27.11. (7 Befunde)
  behoben; Dauertest 7 auf dem finalen Stand 9cc2eb8: 75 min, 0 Abstürze,
  0 Startfehler, interner RAM und Kern-System in Ruhe stabil
  (`docs/nachweise/q4/dauertest7.txt`); Paket `release/v1.0.4` neu gebaut
  und geprüft (`docs/nachweise/v104/release_paket_v1.0.4.txt`, 0 Treffer
  private Begriffe), CHANGELOG/Release-Text/README nachgezogen; OK in
  STATUS erbeten, Web-Flasher unverändert.
  Dauertests (26.11., `m4_lauf.ps1`, je 75 min, 10 Runden):
  1. Neustart nach 53 min (offene Wetter-Apps leerten den System-PSRAM) →
     Wetter-App endet nach abgebrochener erster Ortssuche; kein Start unter
     512 KB System-Heap (M8).
  2. Neustart nach 66 min (Symbolkopie im System-Heap bei leerem Heap) →
     Belegung nur mit Reserve; Autopilot räumt je Runde auf.
  3. 0 Abstürze, aber PSRAM-Leck ~1 MB/h im Kern-Allokator → Ursache:
     Symbolkopien des Startmenüs im System-Heap (siehe M8), behoben.
  4. (`docs/nachweise/q4/dauertest4.txt`) **0 Abstürze, 0 Neustarts, kein
     Programm blieb offen, System-Heap stabil** (Kern-System in Ruhe 3387 →
     3392 KB über 75 min, PSRAM frei 2545 KB); interner RAM 220 → 211 KB
     (−9 KB, bekanntes Leck aus M4, ~7 KB/h, nicht zugeordnet) – die
     Bedingung „kein Speicherleck“ ist für den internen RAM noch nicht
     erfüllt, deshalb Q4 noch offen (Abweichung „Q4 interner RAM“).
  5. (27.11., Stand 3cb5043 mit Leck-Fix) 75 min, **0 Abstürze**; interner
     RAM in den Runden 1–6 (bis 47 min) stabil 217–218 KB (Dauertest 4:
     stetig fallend). In Runde 7 traf ein Foto (Übertragung ~7 s hält die
     Oberfläche an) den Musik-Schritt: die aufgestauten Tipps feuerten
     hintereinander, bevor das Fenster da war → Musik zweimal offen, der
     Browser fand danach keinen Speicherblock („zu wenig Speicher“), die
     Meldung blieb mitten im Bild liegen und lenkte weitere Tipps um; bis
     zum Ende 5 Startfehler, 4 offene Meldungen → interner RAM am Ende 213
     KB (−7 KB, je offene Meldung ~1 KB Task-Verwaltung). Kein Leck, aber
     kein gültiger Nachweis. **Behoben (Testaufbau):** Uhr des Autopiloten
     ohne Fotopausen (`foto::pause_us`); Rundenbeginn schliesst auch
     liegengebliebene Meldungen (PC-Test `autopilot_aufraeumen`);
     `m4_lauf.ps1` zählt Startfehler und Runden mit Resten und besteht nur
     ohne beide.
  6. (27.11., Stand 3b0dab6) bestanden: 75 min, 0 Abstürze, 0 Startfehler,
     keine Reste; interner RAM ab Runde 2 konstant 216–218 KB
     (`docs/nachweise/q4/dauertest6.txt`).
  7. (27.11., Stand 9cc2eb8 nach dem Review – **finaler Stand für 1.0.4**)
     bestanden: 75 min, 10 Runden, **0 Abstürze, 0 Startfehler, keine
     Reste**; interner RAM in Ruhe (nur Systemdienste) 218 KB nach Runde 1
     → 217 KB am Ende (55 min; vorher −9 KB je 75 min), Kern-System in Ruhe
     konstant 3390 KB (`docs/nachweise/q4/dauertest7.txt`). Damit „0
     Abstürze, kein Speicherleck“ erfüllt; Abweichung „Q4 interner RAM“
     erledigt.
  8. (27.11., Stand 19da71a – **finaler Stand für 1.0.4**: dazu S3, M6
     Schritt 1; M7 nicht drin) bestanden: 75 min, 0 Abstürze, 0
     Startfehler, keine Reste; interner RAM in Ruhe 218 → 217 KB, Kern-
     System konstant 3390 KB (`docs/nachweise/q4/dauertest8.txt`). Paket neu
     gebaut und geprüft (`docs/nachweise/v104/release_paket_v1.0.4.txt`).
  Release 1.0.4 vorbereitet: Version, CHANGELOG, Release-Text
  `docs/release/v1.0.4.md`, Paket neu gebaut nach allen Korrekturen,
  Release-Check `docs/nachweise/v104/`, README (Desktop- und Wetterfoto).
  OK in STATUS erbeten; Web-Flasher unverändert (1.0.1).
  Review (25.11. nachts, Subagent über `git diff ae665ed` plus Arbeitsbaum,
  gegen Abschnitt Q und Auftrag Abschnitt 9) – 7 Befunde, alle behoben:
  1. hoch – `kern::abruf::text` (Wetter) lief nicht in `geschuetzt`: ein
     Zwangsbeenden während TLS konnte den Faden in esp_http_client/lwIP
     anhalten. **Behoben:** Abruf in `crate::geschuetzt` wie Update/Sockets.
  2. mittel – JS-Reserve (Q3) galt auch fürs Anlegen der Laufzeit: Seiten mit
     wenig freiem Heap hätten weniger als die alten 2 MB bekommen.
     **Behoben:** Bytes je Fenster gezählt (Opaque der Laufzeit), bis 2 MB
     (`NS_JS_GRUND`) ohne Reserve, darüber nur mit 3 MB Rest im Heap.
  3. mittel – noch sichtbare „…“/„–“ (Update-Fortschritt, Update-Meldungen,
     die jetzt auch die Wetter-App zeigt, WLAN-DNS, Taste „…“ der
     Sonderebene). **Behoben** („...“, „-“, Taste „¾“); „€“ siehe
     Abweichungen.
  4. mittel – Kachel „Wetter-Ort“: Startfehler unsichtbar, kein Touch-Test.
     **Behoben:** Meldung mit Grund (`startfehler`), Test in
     `einstellungen.rs` tippt die Kachel (Foto `q2_einstellungen_wetter_ort`).
  5. niedrig – Musik: WAV-Fehler nur deutsch, fmt-Länge aus der Datei
     ungeprüft. **Behoben:** DE/EN, höchstens 40 Byte lesen, Rest überspringen.
  6. niedrig – Startknopf: zweiter Tipp, solange das Menü noch ohne Fenster
     startet, startete ein zweites Menü. **Behoben:** 700 ms nach einem
     Menüstart kein zweiter.
  7. niedrig – Wetter: Trefferliste ohne Zurück. **Behoben:** Knopf
     „Zurück“, PC-Test (Bild danach gleich der Wetteranzeige).
  Politur vor 1.0.4 (Auftrag des Nutzers 26.11. spät: noch kein Release;
  Leck-Fix mitnehmen und am Board bestätigen, Rundgang wie Q1, letzter
  Dauertest auf dem finalen Stand, dann Release-Text/Tag neu und OK):
  - Leck-Fix am Board (Spur `leck_lauf.ps1`, 2 Runden, Stand 516459e): die
    Reste „Open file“ sind weg; dafür stürzte die **Bild-Demo** in beiden
    Runden ab (abgefangen, System lief weiter) – unabhängig vom Leck-Fix:
    `libimg.c:67` (`image->Type`, unveränderte KolibriOS-Quelle prüft
    `img_decode` nicht), weil `img_decode` NULL lieferte: `fread` las von
    `/sys/logo.png` nur 4096 von 49 762 Byte – die Datei im internen
    Flash-Dateisystem war beschädigt (richtige Grösse, Lesen ab dem zweiten
    Cluster „I/O error“). Die Ablage prüfte nur die Grösse.
    **Behoben:** `speicher::sys_dateien_ablegen` vergleicht den ganzen
    Inhalt, löscht und schreibt neu, liest nach; `img_decode` schreibt den
    Grund eines Fehlschlags ins Protokoll. Board: „/sys/logo.png nicht
    lesbar (I/O error) – neu geschrieben“, Bild-Demo zeigt das Bild
    (`docs/nachweise/v104/rundgang/vorher_bilddemo_absturz.png`,
    `nachher_bilddemo_direkt.png`, `logo_png_neu_geschrieben.txt`).
  - Rundgang (27.11., `s5_lauf.ps1`, alle 19 Programmfenster über das
    Startmenü, Board-Fotos, 0 Abstürze), kritisch durchgesehen. Funde:
    1. mittel – PasswordGen und Bild-Demo lagen mit dem unteren Teil hinter
       der Taskleiste, bei PasswordGen waren „Generate!“ und „Copy“
       verdeckt. **Behoben:** neue Programmfenster (Stil 3/4), die über die
       Arbeitsfläche hinausragen, rückt der Kern nach oben (`sys::fenster`);
       Board-Autopiloten (Rundgang, Stabilität, Dauertest) neu erzeugt.
    2. niedrig – Musik: „Keine Musikdateien (MP3, WAV, MIDI..“ – der Ordner
       war abgeschnitten. **Behoben:** zwei Zeilen.
    Geprüft und belassen: Bildschirmtastatur deckt Konsole/Boxlib-Demo beim
    Start (Fokus im Textfeld, gewollt seit B6, siehe Abweichungen);
    Beschriftung „Einstellungen“ des Desktopsymbols ragt links unter
    Fenstern hervor (liegt dahinter, richtig gezeichnet); Ordner
    `netsurf_test` im internen Speicher nur am Entwicklungsboard (Daten der
    Seitenliste `br_lauf`, nicht im Release-Abbild).
    Nachweis: Fotos vorher/nachher `docs/nachweise/v104/rundgang/`
    (Musik, Bild-Demo, PasswordGen); alle Tests grün (FEHLER=0), Firmware
    5 894 976 B (94,7 %).
  - Review vor dem Release (27.11., Subagent über `git diff 56d61cb..HEAD`
    für kern, firmware, desktop, kolibri; nur Korrektheit) – 7 Befunde,
    alle behoben:
    1. mittel – Programm konnte in `geschuetzt` mit gehaltener Shell-Sperre
       (Symbol-/Anwendungs-Zwischenspeicher) wegen „Speicher voll“ enden; am
       Board bliebe die Sperre für immer belegt (System hängt).
       **Behoben:** im geschützten Abschnitt Notbelegung bis 256 KB mit
       128 KB Reserve statt sofortigem Ende (`alloc.rs`), Ende beim nächsten
       Systemaufruf; `shell::symbol` kopiert nur, wenn der eigene Heap die
       Kopie fasst.
    2. mittel – MIDI: zu kurzer Kopf und Spurlängen mit Überlauf liessen
       den Player abstürzen. **Behoben:** geprüftes Lesen, `checked_add`;
       Test `kaputte_midi_dateien` (jede Kürzung, Länge 0xFFFFFFFF).
    3. mittel – MIDI: grosse Dateien sprengten den 2-MB-Heap des Players.
       **Behoben:** höchstens 40 000 Ereignisse, einmal passend angelegt,
       32-Bit-Zeiten, Dateien bis 512 KB.
    4. niedrig – Startfunktion eines vor dem Start angehaltenen Fadens lief
       im Aufräumer (Destruktor mit Programmcode). **Behoben:** vergessen,
       der Speicher geht mit dem Bereich.
    5. niedrig – Zähler des System-Heaps zählte freigegebene Notbelegungen
       nicht ab (falsche Leck-Hinweise). **Behoben.**
    6. niedrig – `ins_programm`: Anhalten zwischen Kopie und Freigabe liess
       das Original liegen. **Behoben:** geschützt.
    7. niedrig – Start-Reserve: 20 Wiederholungen (~1 s blockiert).
       **Behoben:** einmal aufräumen, erneut prüfen.

## T. Nach Teil S (Nutzer 24.11. abends)

- [x] **T1 ColibriOS prüfen** – KolibriOS heisst jetzt ColibriOS
  (colibrios.org), viele neue Programme und Ports (build.colibrios.org/
  ports). Prüfen: Lizenz der ColibriOS-Quellen und der Ports; welche
  Programme sich mit unserem ksys.h-Weg (kolibri/include, praefix.py)
  einfach übernehmen lassen. Nachweis: Ergebnis in STATUS unter „Offene
  Fragen“. (Info: Der Haupt-Designer hat unsere Oberfläche auf Reddit
  gelobt.)
  Nachweis: STATUS „Offene Fragen“, Eintrag T1 (24.11.): Lizenz GPL-2.0
  (COPYING.TXT und Ports-LICENSE über die Gitea-API gelesen), Kandidaten aus
  programs/other und programs/games, Ports (SDL/C++) passen nicht; Frage zum
  Übernehmen einzelner C-Programme an den Nutzer. Vorgezogen, während das
  Board den Dauertest M4 lief (S braucht das Board).
- [x] **T2 Wetter-App** (→ erledigt als Q2, 25.11.) (Nutzer 24.11. spät; **nach Teil D**) – nur die
  Wetter-App „Weather“ aus ColibriOS übernehmen, die anderen Programme
  nicht. Vorher die Lizenz prüfen. Per Touch bedienbar, Standort in den
  Einstellungen festlegbar, Daten über WLAN. Passt die ColibriOS-Version
  nicht (Lizenz, Wetterdienst, Aufwand), stattdessen eine eigene Wetter-App
  mit einem freien Wetterdienst ohne API-Schlüssel bauen. Nachweis:
  Lizenzprüfung in PLAN, PC-Test (Touch, Einstellungen), Board-Foto mit
  echten Wetterdaten.

## Gesamtauftrag 24.11. (ersetzt den vom 23.11. nachts)

Ziel: mit dem Konkurrenzprojekt BMDS (github.com/jthwho/bmds) in jedem
Bereich mindestens gleichziehen, in möglichst vielen vorne sein – mehr
Funktionen und stabiler. Aufbau: Teil A (= I, erledigt), Teil B (= J,
Browser), Teil C (= K, v1.1), Teil D (= L, Vorsprung). Nach jedem der Teile
B, C, D eine **Stabilitätsrunde** (SB, SC, SD): per Autopilot alle Programme
öffnen, bedienen, schliessen, das Menü oft öffnen und schliessen, Browser
mit mehreren Seiten; mindestens 30 min ohne Absturz; jeden Absturz
nachstellen, Ursache beheben, bevor der nächste Teil beginnt. Nach jeder
Stabilitätsrunde ein Release vorbereiten (v1.0.3, v1.1, v1.2: README,
CHANGELOG, Paket, Release-Check), OK in STATUS erbitten, weitermachen.
Web-Flasher bleibt auf 1.0.1, bis der Nutzer anders entscheidet. Board ab
24.11. 06:20 weg: bis „Board ist wieder da, mach weiter“ kein Zugriff auf
COM3; alles vorbereiten, Board-Tests als Liste in STATUS („Board-Tests“).
Die Punkt-Kürzel BR1/BR2 bleiben (B1/B2 sind im Plan schon vergeben).

## I. Teil A: v1.0.2 (Auftrag 23.11. nachts, Vorrang) – erledigt

- [x] **A1 Quake stürzt bei „New Game“ ab** – per Autopilot nachstellen
  (Quake öffnen, „New Game“ tippen), Absturz seriell mitschneiden (Panic,
  Backtrace, freier Speicher), Ursache finden und beheben; Doom und die
  anderen Spiele auf denselben Fehler prüfen. Nachweis: per Touch „New
  Game“, Level lädt und läuft ≥ 60 s ohne Absturz, Foto und fps.
  ✔ 23.11.: per Autopilot nachgestellt (Desktop → Quake, Menü → OK → OK):
  „Sys_Error: progs.dat has wrong version number (0 should be 6)“, Abbruch
  (`docs/nachweise/v102/quake_log_vorher.txt`). Ursache: die Firmware nahm
  als PAK-Grösse Verzeichnis-Offset + -Länge; in der Shareware-PAK liegt
  progs.dat aber hinter dem Verzeichnis (Offset 18 276 119, 413 116 Byte),
  Lesen dort lieferte 0 Byte. Jetzt gilt die Dateilänge
  (`firmware/src/quake_board.rs`). Danach: „New Game“ per Touch, Level
  „start“ läuft 108 s (36 s bis 144 s) mit 27,5 FPS ohne Absturz
  (`quake_log.txt`, Fotos `quake_level_50s.png`, `quake_level_110s.png`).
  Doom lädt die WAD ganz in den Speicher, Pudding-Panik und Würfelwelt
  haben keine Spieldaten-Datei – derselbe Fehler kann dort nicht auftreten.
- [x] **A2 Rückmeldung auf der Bildschirmtastatur** – gedrückte Taste
  sichtbar kleiner (85–90 %, leicht dunkler), solange der Finger drauf ist,
  beim Loslassen normal; alle Tasten (auch Shift, Löschen, Leerzeichen,
  Enter); nur die Taste neu zeichnen (Dirty Rect), schnelles Tippen nicht
  langsamer. Nachweis: Foto mit gedrückter Taste per Autopilot, Messung der
  Tippgeschwindigkeit vorher/nachher.
  ✔ 23.11.: Die Gesten melden die Fingerlage beim Aufsetzen
  (`kern::sys::eingabe::beruehrung`, der Klick kommt erst beim Loslassen);
  die Tastatur zeichnet die Taste unter dem Finger 87 % gross und 20 %
  dunkler, beim Loslassen wieder als Knopf. Funktion 8 markiert nur noch den
  Knopf statt des ganzen Fensters. PC: `desktop/tests/tastatur_druck.rs`
  (q, Löschen, Leerzeichen, Enter, Shift). Board: Foto mit gehaltener Taste
  (`docs/nachweise/v102/tastatur_gedrueckt_board.png`); Tippen mit 110 und
  70 ms je Zeichen: vorher und nachher 59 von 59 Zeichen, Compositor
  nachher 7,9 statt 10,3 ms/Bild (`tastatur_messung.txt`).
  Review (Subagent, Teil A): 1 echter Befund behoben – ein Tastendruck konnte
  verloren gehen, weil die Taste zum Normalzeichnen kurz gelöscht wurde
  (Klick dazwischen ging ins Leere). Jetzt ersetzt Funktion 8 einen Knopf
  mit gleicher Kennung und gleichem Rechteck in einem Schritt; die Gesten
  melden die Fingerlage erst nach Klick/Loslassen und beim Tippen die
  Aufsetzstelle (dort klickt es). Der PC-Test prüft jetzt auch die vom Kern
  markierten Bereiche (mit der alten Ganz-Fenster-Markierung schlägt er
  fehl). Quake: Überlauf bei kaputtem PAK-Kopf abgefangen.
- [x] **A3 v1.0.2 vorbereiten** – CHANGELOG, Release-Paket, Release-Check;
  OK des Nutzers in STATUS erbitten, nicht darauf warten.
  ✔ 23.11.: VERSION „1.0.2“, CHANGELOG, Release-Text `docs/release/v1.0.2.md`,
  Paket mit `release_paket.ps1 -Version 1.0.2` (keine WLAN-Daten, keine
  lokalen Pfade, Benutzer-/echter Name 0 Treffer;
  `docs/nachweise/v102/release_paket_v1.0.2.txt`). OK in STATUS erbeten;
  veröffentlicht wird erst danach.

## J. Teil B: Browser (Auftrag 23.11. nachts, Gesamtauftrag 24.11.)

- [x] **BR1 Messen** – ~30 bekannte Seiten am Board (Wikipedia, Google,
  DuckDuckGo, GitHub, SRF, 20 Minuten, Blick, Digitec, Galaxus, SBB,
  MeteoSchweiz, Reddit, Hacker News, BBC, Stack Overflow, Amazon, Spiegel,
  Heise …): lädt / kaputt / gar nicht, Grund (TLS/Zertifikat, Weiterleitung,
  Cookies/Zustimmung, CSS Flexbox/Grid, fehlende JS-Funktionen, Speicher,
  Zeitüberschreitung). Nachweis: Tabelle unter `docs/`.
  Stand 23.11. nachts: Messwerkzeug fertig – Entwicklungs-Build
  `ESP32OS_SEITENLISTE` (firmware/src/seitenliste.rs, Skript
  br_lauf.ps1 im Scratch): je Seite frischer Browser, 60 s, Foto, Log
  „SEITE i/n“. Erster Lauf (30 Seiten) brach ab: interner RAM fiel über
  die Seiten auf 0 KB, dann Abbruch der ganzen Firmware (abort) und Neustart.
  Behoben: Abrufe verbinden nur mit 32 KB internem RAM Reserve (sonst Fehler
  „Zu wenig Speicher“), TIME_WAIT 10 s statt 120 s – 6 Seiten ohne Abbruch.
  Offen: Leck im internen RAM je Browser-Sitzung (81→67→41→31 KB, je mehr
  Abrufe desto mehr); nächster Schritt Heap-Tracing der Systemaufrufe.
  Heap-Tracing (24.11., Build `ESP32OS_HEAP_TRACE` + vorübergehend
  CONFIG_HEAP_TRACING_STANDALONE, Auswertung nach Inhalt): offen bleiben
  kleine Header-Strings des HTTP-Clients (Content-Type, Content-Length,
  ETag, image/png …, ~3 KB über 2 Seiten) – Teil des Lecks; der freie
  interne RAM fiel aber um ~56 KB, die Spur erfasst den Rest nicht
  (Puffer voll? 1500 Einträge). Aufrufer gehen nicht: Frame-Pointer macht
  den Bootloader zu gross. Nächste Schritte: Spurpuffer 4000 und Zählung
  ausgeben; prüfen, warum esp_http_client seine Header-Listen nicht frei
  gibt (Abbruch des Browsers mitten im Abruf?).
  24.11.: Abrufe eines beendeten Browsers werden jetzt verworfen
  (Sitzungsnummer im Transport, `ns_transport_neue_sitzung`) – richtig, aber
  nicht die Ursache: Lauf br_kurz2 zeigt dasselbe Muster (86→73→46→31 KB).
  Spur mit 6000 Einträgen (br_spur4, 1493 belegt, kein Überlauf): über
  Seite 2–3 bleiben 29 KB interner RAM in kleinen Blöcken belegt – passt
  zum Abfall (82→42 KB). Inhalt: HTTP-Kopfzeilen als getrennte Namen und
  Werte (Content-Type, Content-Length, Accept-Encoding, Strict-Transport-
  Security, NEL-JSON, Set-Cookie-Werte …), je 20–43 Kopien ≈ je Abruf eine.
  Ausgeschlossen: Kopien des Transports (PSRAM), esp_http_client (gibt
  Kopf-Listen beim cleanup frei, Ereignis-Loop bekommt nur den Zeiger),
  Funktion 68.12 (kein Rückfall auf den Systemheap), verwaiste Abrufe
  (Sitzungsnummer). Offen: welcher Code die Kopfzeilen mit dem Systemheap
  kopiert – Kandidaten: QuickJS-Gruppe (ohne ns_programm.h; fetch/XHR
  geben Kopfzeilen an JS), libc-Funktionen in NetSurf (strndup u. a.).
  Gegenprobe ohne JavaScript (Build `ESP32OS_JS_AUS`, br_ohnejs): 84 → 76
  → 68 → 52 KB – weniger, aber das Leck bleibt; es hängt an den Abrufen,
  nicht an QuickJS. Nächster Schritt: Kopfzeilen-Weg vom Transport bis
  llcache auf Belegungen ausserhalb des Programm-Heaps prüfen.
  ✔ Ursache gefunden (24.11.): NetSurf nutzt auf dem Board das strndup der
  newlib (HAVE_STRNDUP) – llcache kopiert damit Name und Wert jeder
  Kopfzeile in den Systemheap (kleine Blöcke → interner RAM); beim Ende des
  Browsers blieben sie liegen („X-NS-Base“ aus css_fetcher.c verriet den
  Weg). Behoben: ns_programm.h leitet strndup auf dem Board in den Heap des
  Programms um. Lauf br_strndup2: interner RAM nach jeder Seite 88–89 KB
  (vorher 86 → 73 → 46 → 31). Neu sichtbar, weil Seiten jetzt ganz laden:
  zwei Abstürze des Browsers unter Speicherdruck (Wikipedia, Heap fast
  voll): `_dom_html_document_initialise` (libdom html_document.c:184, Zeiger
  zeigt auf Text) und `_gettimeofday_r` (Schreiben an Adresse 8) → BR2.
  ✔ Beide behoben (24.11.): libdom-Fehlerweg las `doc->elements`, bevor es
  gesetzt war (geprüfte Kopie dom_html_document.c); Scheduler des
  Framebuffer-Frontends nutzte calloc ohne Prüfung (fb_schedule.c). Board,
  Lauf br_absturz1: 6 Seiten ohne Absturz, alle geladen (47/10/23/30/53/82
  Abrufe), interner RAM nach jeder Seite 86–91 KB
  (`docs/nachweise/br/br_stabil.txt`). Offen für BR1: der Messlauf über
  alle 30 Seiten mit Tabelle – braucht das Board (ab 24.11. 06:20 weg).
  Nachweis Board (25.11., `br_lauf.ps1`, 30 Seiten, je 60 s, frischer
  Browser): **21 geladen, 7 abgeschnitten (HTML > 512 KB: Wikipedia
  Schweiz, GitHub, 20min, MeteoSchweiz, heise, NZZ, YouTube), 2 Browser
  beendet (Heap 10,6 MB voll: Tages-Anzeiger, tutti)**; 0 Abstürze, 0
  Neustarts, intern danach 210–217 KB. Häufigste Ursache: Speicher
  (Heap-Spitze 10 372 von 10 628 KB auf allen abgeschnittenen Seiten);
  Tracker-/Werbe-Hosts teils nicht erreichbar (ohne Folgen). Grund-Spalte
  aus dem Log (Fotos nur der ersten 6 Seiten). Tabelle
  `docs/nachweise/br/br1_tabelle.md`. Folge: BR2/M6 – mehr Heap für den
  Browser, höhere HTML-Grenze.
- [x] **BR2 Verbessern** – häufigste Ursachen zuerst; nach jeder
  Verbesserung dieselbe Liste erneut, Vorher/Nachher festhalten. Seiten, die
  mit 32 MB PSRAM grundsätzlich nicht gehen, unter „Abweichungen“ mit Grund.
  Kein Fernmodus, der Browser bleibt eigenständig. Laufende Arbeit an
  Speicherleck und libdom-Absturz zuerst sauber abschliessen (Review des
  Diffs, Board-Nachweis über alle 30 Seiten).
  Review Teil B (Subagent, 24.11.): 3 echte Befunde behoben – (1) Abrufe,
  die vor dem Zwangsbeenden schon fertig waren, blieben liegen (die
  Sitzungsnummer half nur laufenden): jetzt Liste aller Abrufe, der
  Sitzungswechsel gibt für den toten Besitzer ab; (2) „Besitzer weg“ und
  Zähler nicht gemeinsam gesperrt (doppeltes Freigeben möglich): jetzt in
  einem Schritt; (3) ein beim Zwangsbeenden gehaltener Mutex hätte die
  Arbeiter für immer blockiert: alle Sperren im Transport sind jetzt kurze
  kritische Abschnitte (Spinlock), in denen eine Aufgabe nicht angehalten
  werden kann. Dazu Überlauf bei ESP32OS_SEITENLISTE_S < 3 (nur
  Entwicklung). Board-Nachweis folgt mit BR1 (Liste „Board-Tests“).
  Stand 27.11. (1.0.5, Lauf mit Treap-Heap, `docs/nachweise/m7/
  br_treap_tabelle.md`): 30/30 ohne vorzeitiges Ende, 0 Neustarts. Häufigste
  Ursachen jetzt: (1) 8 Seiten bei 512 KB HTML abgeschnitten (fest,
  `NS_HTML_MAX_STANDARD`) – diese Seiten erreichen schon 10,8 von 11,1 MB
  Heap, eine höhere Grenze bräuchte mehr Speicher (siehe M6); (2) 7× JS „out
  of memory“ – ebenfalls Speicher. Eine höhere oder vom freien Heap
  abhängige HTML-Grenze verworfen: mit 780 KB lief der Heap schon voll (B10),
  bei 512 KB stehen diese Seiten bei 10,8 von 11,1 MB – mehr HTML machte aus
  „abgeschnitten, aber sichtbar“ ein „Browser beendet“. **Abgeschlossen:**
  30/30 Seiten ohne vorzeitiges Ende, 0 Neustarts (Nachweis oben); die
  speicherbedingten Reste unter Abweichungen („BR2 Speichergrenzen“).

- [x] **BR3 lexbor prüfen (nur prüfen, nicht einbauen)** – lexbor
  (github.com/lexbor/lexbor) als Ersatz für libdom/hubbub: Lizenz
  (Apache-2.0 gegen unser GPL-2.0), Speicherersparnis, Aufwand. Nachweis:
  Ergebnis in STATUS unter „Offene Fragen“.
  ✔ 24.11.: geprüft, Empfehlung „nicht einbauen“ (STATUS, Offene Fragen):
  Apache-2.0 ist mit NetSurfs GPL-2.0-only nicht vereinbar; NetSurf
  nutzt libdom in 25 Dateien mit 1260 Aufrufen, dazu libcss-Auswahl und
  QuickJS-Anbindung (183 Aufrufe) – Umbau Monate; Speicherersparnis nicht
  belegt.
- [x] **SB Stabilitätsrunde nach Teil B** – Autopilot ≥ 30 min (alle
  Programme, Menü oft auf/zu, Browser mit mehreren Seiten), 0 Abstürze;
  Browser und Menü besonders (Nutzer: stürzen am Board oft ab). Nachweis:
  Log mit Dauer und Abstürzen, Fotos.
  Vorbereitet (24.11., ohne Board): PC-Test `desktop/tests/stabil.rs`
  (i686, in `alle_tests.sh`) – alle Programme über das Startmenü öffnen,
  Titelleiste ziehen, im Browser Inhalt antippen, über das Kreuz schliessen
  (auch Folgefenster), Menü oft auf/zu; jeder Schritt geprüft, kein
  Absturz. Er erzeugt den Board-Autopilot
  (`werkzeuge/board/stabil_autopilot.txt`, 6 Runden à 382 s = 38 min,
  3528 Ereignisse); Lauf und Auswertung `werkzeuge/board/stabil_lauf.ps1`
  (zählt Guru Meditation, abort, Panik, Absturz, Speicher voll, Neustarts;
  schreibt danach die normale Firmware zurück). Am PC gefunden und behoben:
  „Bild-Demo“ (libimg_demo) endete sofort, weil logo.png in /sys fehlte –
  auch am Board; die Firmware legt sie jetzt beim Start in /daten an.
  Am PC brach das Ende eines C-Programms (exit) den Testprozess ab
  (Abwickeln durch `extern "C"`); kos_syscall ist jetzt "C-unwind" (am
  Board ohne Wirkung). Menü am PC: 40 Mal auf/zu ohne Fehler – der
  Absturz am Board ist am PC nicht nachstellbar, Board-Lauf nötig.
  **Fehlerbericht des Nutzers 24.11. (Board unterwegs, v1.0.2), Vorrang:**
  (1) Browser lädt nichts (auch http://1.1.1.1), Meldung
  ESP_ERR_HTTP_CONNECT; (2) Browser offen, Startknopf („Home“) → ganzes
  System startet neu, Meldung „@menu: Illegal instruction“; (3) Browser und
  Menü stürzen oft ab.
  Fall 2 am PC (`desktop/tests/browser_menue.rs`): 15 Mal Menü bei offenem
  Browser ohne Absturz – am PC nicht nachstellbar, also Speicher am Board.
  Ursache (Befund aus dem Code): `abort()` erscheint auf dem RISC-V-Kern als
  „Illegal instruction“; das Menü legt beim Öffnen seinen Fensterpuffer im
  System-Heap an (`Puffer::neu`, `vec!`) – schlägt das fehl, bricht Rust die
  ganze Firmware ab. Den PSRAM füllte der Browser: empfangene Daten warten
  als 4-KB-Blöcke ohne Grenze, bis NetSurf sie abholt. Behoben: (a)
  Fensterpuffer (neues Fenster, Maximieren) nur noch, wenn der grösste freie
  Block des System-Heaps reicht (+256 KB Reserve, `Puffer::versuche`,
  Plattform `system_frei`), sonst endet nur dieses Programm mit „Speicher
  voll“; (b) der Abrufer liest erst weiter, wenn höchstens 512 KB warten und
  1,5 MB PSRAM frei sind. PC-Test: Menü bei vorgetäuscht vollem System-Heap
  endet mit „Speicher voll“, Browser und Desktop laufen weiter, danach geht
  das Menü wieder. Board-Nachweis folgt (Liste „Board-Tests“).
  Fall 1: Die Meldung erklärt jetzt die Ursache – nach einer gescheiterten
  Verbindung prüft der Abrufer Namensauflösung, TCP (5 s) und sonst TLS und
  zeigt „Adresse … nicht gefunden (DNS-Fehler)“, „Keine Verbindung ins
  Internet … Anmeldeseite des WLANs oder Router ohne Internet?“ (mit
  eigener IP, Router, DNS) bzw. „Sichere Verbindung gescheitert (TLS)“. Dazu
  Ersatz-Namensserver 1.1.1.1 und DNS in den Einstellungen (Commit b9c0a9a).
  Warum TCP in diesem WLAN scheitert, zeigt erst die neue Meldung am Board.
  Review (Subagent, 24.11., Fehlerbericht und Konsole): behoben – lsmod
  hing in einer Endlosschleife (unbekannte 68.x lassen ebx stehen; jetzt
  geprüft, Test tippt lsmod); die Konsole verlor Tasten, die während einer
  Ausgabe kamen (jetzt Vorrat); Funktion 67 (Grösse ändern) und 35
  (Bildpunkt) legten Puffer noch ohne Prüfung an (jetzt `versuche`); die
  Fehlerdiagnose blockierte die Arbeiter bei jedem gescheiterten Bild (jetzt
  30 s je Rechner gemerkt, Abbruch wird beachtet), sofortige
  Verbindungsfehler wurden als TLS gemeldet, Adresstexte nicht
  fadensicher, user@ in URLs; Zeileneingabe in der letzten Zeile rollte bei
  jeder Taste; Rückruf von con_gets2 ohne Abwickeln. con_exit(0) kehrt
  nicht zurück: unter Abweichungen.
  Nachweis Board (25.11., `stabil_lauf.ps1`, 40 min, alle Programme über
  das Menü, Menü oft auf/zu, Browser mit Seiten und Startknopf aus dem
  Browser): 0 Guru Meditation, 0 abort, 0 Panik, 0 Programmabstürze, 0
  Speicher voll, 0 Neustarts; Fotos nach 10/20/30 min
  (`docs/nachweise/sb/`). Dazu M4 Läufe 5/6 (je 75 min, 0 Abstürze).
- [x] **R103 v1.0.3 vorbereiten** – README, CHANGELOG, Release-Paket,
  Release-Check; OK in STATUS erbitten, nicht warten.
  Erledigt mit M5 (siehe dort): Release v1.0.3 am 25.11. veröffentlicht.

## K. Teil C: v1.1 (Auftrag 23.11. nachts, Gesamtauftrag 24.11.)

- [x] **C1 Konsole** (vorher Z4) – console.obj nativ nachbauen (gleiche
  Schnittstelle wie KolibriOS), KolibriOS-Shell unverändert (wenn C), dazu
  kmatrix; bedienbar per Touch und Bildschirmtastatur. Vorher prüfen, ob es
  in Flash-Platz und Programm-Heap passt. Nachweis: PC-Test der
  Schnittstelle, Shell und kmatrix am Board per Touch, Foto.
  Stand 24.11. (am PC, läuft): console.obj nativ (`kolibri/src/konsole.rs`,
  `include/conio.h`, Zeiger in `c/libc_zusatz.c`): 80×25 Zeichen mit der
  kleinen Systemschrift 6×9, Farben und Esc-Sequenzen (Farben,
  Cursorbewegung, Löschen, Zeilen einfügen/löschen, Rollbereich, zweiter
  Puffer, Titel), getch/getch2/kbhit/gets/gets2/get_input mit
  Zeilenbearbeitung, printf/puts/fgets(stdin) der libc in die Konsole;
  Bildschirmtastatur hält die Zeile mit der Schreibmarke frei. Konsole je
  Faden (Kern `Faden::bibliothek`, Speicher im Heap des Programms).
  KolibriOS-Shell 0.8.4 unverändert in `kolibri/c/shell/` (zwei Dateien
  angepasst, siehe Abweichungen), Systemschicht nativ
  (`c/shell_system.c`). PC-Test `kolibri/tests/konsole.rs`: echo, ver, ls,
  Zeilenbearbeitung, touch/rm, Schliessen über das Kreuz (Fotos
  `kolibri/tests/erwartet/c1_*`). Passt: Firmware 5,76 MB von 16 MB.
  kmatrix: GPL-3.0-or-later, darf nicht mit NetSurf (GPL-2.0-only) in eine
  Firmware (Abweichung, Frage in STATUS) – Ersatz: eigenes Programm
  „Matrix“ (`kolibri/c/matrix.c`, Foto `c1_matrix.png`). Konsole und Matrix
  stehen im Startmenü unter „Mehr Programme“; die Stabilitätsrunde
  (`stabil.rs`) öffnet und schliesst beide. Touch am PC
  (`desktop/tests/konsole_touch.rs`): Konsole über das Menü, „ver“, „touch
  neu“, „ls“, „rm neu“ auf der Bildschirmtastatur getippt (Datei entsteht
  und verschwindet), Kreuz; Matrix öffnen/schliessen – erzeugt den
  Board-Autopilot (`werkzeuge/board/c1_autopilot.txt`, `c1_lauf.ps1`).
  Offen: Board per Touch (Liste „Board-Tests“, Punkt 5).
  Nachweis Board (24.11., `c1_lauf.ps1`, Autopilot aus konsole_touch.rs):
  Konsole über Startmenü → Mehr Programme, „ver“, „touch neu“, „ls“,
  „rm neu“ auf der Bildschirmtastatur getippt, Kreuz; Matrix öffnen und
  schliessen; 0 Abstürze, 0 Neustarts. Fotos
  `docs/nachweise/c1/c1_board_shell.png`, `c1_board_matrix.png`.
- [x] ~~**C2 WLAN 6**~~ **gestrichen (Nutzer 19.12.: „Nein das lassen wir weg“)** (vorher W2 und W5) – eigene C6-Firmware (Host/Slave
  versionsgleich, Update vom P4 aus), iTWT. Vorher/Nachher: Durchsatz,
  Verbindungsaufbau, Stromverbrauch soweit messbar. Nachweis: Log mit
  gleichen Versionen, iTWT-Setup ok, Messwerte.
  Vorbereitet (24.11., ohne Board): eigenes C6-Projekt `esp32/c6_firmware`
  (esp_hosted 3.1.0 als Koprozessor wie der Host, SDIO, Funktionen WLAN und
  iTWT wie am Host, eigene Partitionstabelle mit zwei App-Plätzen à
  1,875 MB für spätere Updates vom P4); Bau `werkzeuge/c6_bauen.ps1`
  (esp32os_c6.bin 1,07 MB, Wi-Fi- und iTWT-Funktionen gelinkt); Schreiben
  nur mit geprüfter Sicherung `werkzeuge/board/c6_flashen.ps1` (-Sichern
  liest zweimal und vergleicht SHA-256, -Schreiben, -Zurueck).
  Nutzer 24.11.: erstes Schreiben ohne Adapter über die OTA-Funktion von
  esp_hosted, wenn die Werks-Firmware das kann. Geprüft (Quellen und
  Board-Logs): die Werks-Firmware ist ein älterer esp_hosted-Koprozessor
  (kennt die Versionsabfrage nicht → „0.0.0“, WLAN über dasselbe RPC); die
  OTA-Befehle begin/write/end gibt es im Koprozessor schon lange vor 2.6
  (das alte `esp_hosted_slave_ota` nutzte sie), nur „activate“ kam mit 2.6 –
  ältere schalten bei „end“ um; der Host 3.1.0 empfiehlt selbst „OTA
  coprocessor from host“. Endgültig zeigt es erst das Board; der Versuch ist
  ungefährlich (OTA schreibt nur in den freien Platz). Umgesetzt: P4-Seite
  `esp32os_c6_ota` (wlan.c: begin, write in 1-KB-Blöcken, end, activate;
  SHA-256 im Log), Entwicklungs-Build `ESP32OS_C6_OTA` (C6-Bild eingebettet,
  einmal je Build, danach Neustart), C6-Seite Rückweg: Probezeit 90 s nach
  dem ersten Start, meldet sich der P4 nicht (Handshake), schaltet der C6
  selbst auf die alte Firmware zurück; App auf 1,02 MB verkleinert (passt
  auch in einen 1-MB-Werksplatz). Board-Lauf `werkzeuge/board/c2_lauf.ps1`.
  Review (Subagent, 24.11.): Blockgrösse 1 KB < Grenze 1488, Abbruch in
  begin/write/end lässt die alte Firmware aktiv, factory als Ziel geht.
  Behoben: Absturz beim Start der neuen Firmware hätte die Probezeit bei
  jedem Neustart neu begonnen (kein Rückweg) → nach Absturz/Wächter in der
  Probezeit sofort zurück; Bestätigung erst nach Handshake und 60 s stabil
  (WLAN-Start eingeschlossen), Schlüssel ist die SHA-256 der Firmware, und
  `esp_ota_mark_app_valid_cancel_rollback` (sonst nähme ein Werks-Bootloader
  mit Rollback das Update beim nächsten Rücksetzen still zurück);
  vorherige Firmware je nach laufendem Platz (ota_1 → ota_0, ota_0 →
  factory); Rückgabewerte geprüft; „activate“-Fehler bei C6-Firmware ab 2.6
  gilt als Fehlschlag.
- [x] **C3 Standby** (vorher P5 ohne Akku) – Bildschirm aus, Aufwachen per
  Touch, danach WLAN-Verbindung wieder da und offene Programme laufen
  weiter. Nachweis: Log und Fotos vor/nach dem Standby per Autopilot.
  Vorbereitet (24.11.): Ruhezustand gibt es seit P5 (Startmenü →
  Ruhezustand, Panel schläft, Antippen weckt, WLAN spart). PC-Test
  `desktop/tests/standby_touch.rs`: Matrix läuft, Menüeintrag fordert den
  Ruhezustand an; erzeugt den Board-Autopilot (`c3_autopilot.txt`,
  `c3_lauf.ps1`: 90 s schlafen, wecken, Fotos danach und 15 s später). Das
  Log beim Aufwachen nennt jetzt den WLAN-Zustand. Dabei gefunden und
  behoben: die Konsole forderte die Bildschirmtastatur schon beim Start an
  und schob sie mit der Schreibmarke – bei Matrix lag sie über der
  Taskleiste, der Startknopf war nicht erreichbar. Jetzt erst, wenn das
  Programm auf eine Taste wartet.
  Nachweis Board (25.11., `c3_lauf.ps1`): Matrix läuft, Startmenü →
  Ruhezustand: Log „Ruhezustand: Panel schläft (0/0), aus dem Menü“, nach
  90 s Antippen: „aufgeweckt (Panel 0/0) nach 89 s, WLAN verbunden“; Fotos
  direkt danach und 15 s später – Matrix läuft weiter
  (`docs/nachweise/c3/`); 0 Abstürze, 0 Neustarts.
- [x] **SC Stabilitätsrunde nach Teil C** – wie SB, dazu Konsole und
  Standby. Nachweis: Log ≥ 30 min, 0 Abstürze.
  Nachweis (26.11., `stabil_lauf.ps1`, 40 min): Autopilot aus `stabil.rs`
  – alle Programme (auch Konsole und Matrix über „Mehr“), Menü oft auf/zu,
  Browser mit Startknopf, neu: je Runde Ruhezustand aus dem Menü, 20 s
  schlafen, Antippen weckt; zu Beginn jeder Runde räumt der Autopilot noch
  offene Programme ab (keine waren offen). **0 Abstürze, 0 Neustarts**, 4×
  „Ruhezustand: aufgeweckt … WLAN verbunden“ –
  `docs/nachweise/sc/sc_auswertung.txt`, Fotos `sc_board_*min.png`.
  C2 (WLAN 6) ist nicht enthalten (wartet auf das OK zum C6-Flashen) –
  nach C2 eine weitere Runde. (19.12.: C2 gestrichen, die weitere Runde
  entfällt.)
- [x] **C4 v1.1 vorbereiten** – README, CHANGELOG, Release-Paket,
  Release-Check (Web-Flasher bleibt auf 1.0.1, Nutzer 24.11.); OK des
  Nutzers in STATUS erbitten, nicht warten.
  Nachweis: als **1.0.5** veröffentlicht (OK des Nutzers 28.11.) – Paket
  `docs/nachweise/v105/release_paket_v1.0.5.txt`, Dauertest 9 (75 min,
  0 Abstürze, 0 Neustarts) `docs/nachweise/q4/dauertest9.txt`, Release
  v1.0.5 auf main f19bc48, Web-Flasher liefert 1.0.5 (manifest 1.0.5, alle
  Abbilder gegen SHA256SUMS OK) `docs/nachweise/v105/webflasher_1.0.5.txt`.
  Der Web-Flasher folgt jetzt dem neuesten Release (OK 28.11. ersetzt die
  Regel vom 24.11.).
- [x] **C5 ESP32-OS bekannter machen** (Auftrag 28.11.) – erst beginnen,
  wenn 1.0.5 veröffentlicht ist (OK des Nutzers) und der Web-Flasher 1.0.5
  ausliefert; bis dahin normal am Plan weiter. Alle Texte beschreiben den
  Stand 1.0.5, Bilder aus `docs/press/` dürfen verlinkt werden. Nichts
  abschicken oder posten, nichts fragen: alles fertig zum Kopieren.
  1. 20–30 passende Stellen suchen (Tech-Seiten, YouTuber, Subreddits,
     Foren, Newsletter, „awesome“-Listen auf GitHub, Hackster.io,
     Hackaday.io). Nicht: XDA, Tom's Hardware, CNX Software, Liliputing,
     Hackaday (Tipps), Action Retro (hat der Nutzer schon).
  2. Je Stelle: Weg (Mail, Formular, Post), Regeln dort (bei Subreddits
     die Regeln zu Eigenwerbung lesen), fertige Nachricht auf Englisch –
     locker, kleingeschrieben, nicht nach KI klingend, je Stelle angepasst.
  3. awesome-Listen: fertiger Eintrag und PR-Beschreibung.
  4. Zeitplan (z. B. höchstens 2 Reddit-Posts pro Tag).
  5. Am Repo direkt verbessern: Social-Preview-Bild, GIF oder Bild oben in
     der README, Topics; pushen nur nach dem pre-push-Check.
  Alles Weitere lokal in `promo.local/` (in `.gitignore`), nichts davon
  auf GitHub. Kein echter Name (nur TheUnkn0wnC0DE), als Mail die
  Proton-Adresse des Nutzers; nur Fakten aus dem Repo, keine erfundenen
  Zahlen. Nachweis: Übersicht des Vorbereiteten in STATUS, `promo.local/`
  vorhanden und nicht im Repo (`git check-ignore`).
  Nachweis (28.11.): `promo.local/` mit UEBERSICHT, kontaktliste (30
  Stellen), zeitplan, fakten und nachrichten/ (reddit 8, mails 11,
  communities 7, awesome 4); `git check-ignore -v promo.local/UEBERSICHT.md`
  → `.gitignore:45:promo.local/`; private Suchbegriffe in promo.local: 0
  Treffer; nichts abgeschickt. Repo: 9 Topics ergänzt (17), GIF oben in der
  README (`docs/images/esp32-os.gif`, 8 Framebuffer-Fotos),
  `docs/press/social_preview.png` – Hochladen durch den Nutzer (Abweichung
  „C5 Social-Preview“). Übersicht in STATUS 28.11.

Stand der früheren Punkte (bis 23.11.):

Vom Nutzer am 23.11. aus v1.0 genommen – kommt mit einem späteren Update,
blockiert v1.0 nicht mehr (Stand und Nachweise der Punkte unverändert).

- **P5 Standby und Akku** (Auftrag 12.2; 13.1: Strommessung und
  Akkuteiler macht der Auftraggeber beim Einlöten des Akkus, Anleitung in
  STATUS – bis dahin offen) – Bildschirm nach einstellbarer
  Zeit aus, Ruhezustand, Aufwachen per Power-Knopf oder Touch, Akkustand in
  der Taskleiste. Nachweis: Log Abschalten + Aufwachen (Knopf und Touch),
  Foto Taskleiste, Stromverbrauch im Standby gemessen (STATUS).
  Stand 22.11.: Bildschirm aus / Ruhezustand / Aufwecken per Touch /
  Ruhezustand aus dem Startmenü am Board nachgewiesen
  (`docs/nachweise/p5_board_*`), Energie-Seite und Akku in der Taskleiste
  per PC-Test (`desktop/tests/energie.rs`). Offen (wartet auf Nutzer):
  PWR-Knopf (Knopfsuche gebaut, braucht Drücken am Board), Strommessung
  (kein Messgerät), Akkuanzeige am Board (Spannungsteiler).
- **W2 C6-Firmware versionsgleich** + Update vom P4 aus. Nachweis: Log mit
  gleichen Host/Slave-Versionen nach OTA vom P4. Auftrag 13.2: jetzt nicht
  (WLAN läuft); Anleitung mit Rückweg in STATUS (V4). W5 wartet darauf.
- **W5 iTWT** zum Stromsparen. Nachweis: Log iTWT-Setup ok.
  Stand 22.11.: Code fertig (iTWT beim Abdunkeln, Abbau beim Aufwachen);
  die C6-Firmware 0.0.0 beantwortet die Anfrage nicht
  (`docs/nachweise/w5_board_log.txt`) → wartet auf W2 (Abweichung).
- **Z2 Kamera-App** (OV5647 an MIPI-CSI, aus „Wenn Zeit bleibt“) –
  Vorschau, Foto als JPEG auf die SD (Hardware-JPEG). Nutzer 23.11.: kein
  Kameramodul am Board → in ein späteres Update verschoben; nichts
  begonnen.
- **Z4 Konsole** (Nutzer 23.11.) – console.obj nativ nachbauen (gleiche
  Schnittstelle wie in KolibriOS), dann die KolibriOS-Shell unverändert
  übernehmen, wenn sie in C ist, dazu Konsolen-Programme wie kmatrix.
  Vorher prüfen, ob es in den Speicherbereich passt (Flash-Platz des
  Abbilds, Programm-Heap). Nachweis: PC-Test der Schnittstelle, Shell und
  kmatrix am Board per Touch/Bildschirmtastatur, Foto.

## L. Teil D: Vorsprung ausbauen (Gesamtauftrag 24.11.)

Reihenfolge nach Nutzen und Aufwand (Begründung): **D5** zuerst – der
Nutzer erlebt Abstürze von Browser und Menü; ein Hardware-Fehler in einem
Programm soll nicht mehr das ganze Board neu starten (grösster Nutzen für
„stabiler“, mittlerer Aufwand, baut auf absturz.c auf). Dann **D4**
(Dateimanager besteht, Kopieren/Verschieben/Papierkorb sind überschaubar,
täglich gebraucht), dann **D1** (baut direkt auf der Shell aus C1 auf),
dann **D2** (braucht Dekoder MP3/Ogg/MIDI und den ES8311-Weg, mittlerer
bis grosser Aufwand), zuletzt **D3** (grösster Aufwand: Programme zur
Laufzeit laden braucht den ELF-Lader, siehe Abweichung O2, dazu Signatur
und Verzeichnis auf GitHub).

- [x] **D5 Absturzschutz** – Hardware-Fehler (Load/Store access fault,
  illegal instruction) in einem Programm abfangen und nur dieses Programm
  beenden statt das Board neu zu starten, soweit ohne User-Mode möglich.
  Grenzen ehrlich unter „Abweichungen“. Nachweis: PC-/Board-Test mit
  absichtlichem Fehler in einem Testprogramm – Programm endet, Desktop
  läuft weiter, Foto.
  Vorbereitet (24.11., ohne Board – nur am Board prüfbar): Der
  Ausnahme-Handler von ESP-IDF (`xt_unhandled_exception`, aus vectors.S)
  ist per Linker umhüllt (`absturz.c`, `--wrap`). Kommt ein Adress- oder
  Zugriffsfehler bzw. ein unerlaubter Befehl aus einem Programm-Faden
  (kein Kern-Code, nicht geschützt, kein `abort()`, nicht aus einer
  Unterbrechung, Cache an, erster Fehler dieses Fadens), wird `mepc` auf
  `esp32os_programm_fehler_ende` gesetzt und zurückgekehrt – der Faden
  beendet sich dort wie nach einer Rust-Panik („Absturz“, Meldung mit Art
  und Adressen). Alles andere wie bisher: Panik, Neustart, Meldung danach.
  Testprogramm `absturz_test` mit drei Arten (Schreiben 0, Lesen 4,
  unerlaubter Befehl); Board-Lauf `werkzeuge/board/d5_lauf.ps1` (erwartet:
  drei abgefangen, kein Neustart). Firmware gebaut.
  Review (Subagent, 24.11., D5 und C2): Rückweg über `_return_from_exception`
  bestätigt (Panik-Zähler, Anhalten des zweiten Kerns, Wächter kommen erst
  danach). Behoben: Fehler bei gesperrtem Programm-Heap (das Ende hinge für
  immer) → jetzt Neustart wie bisher; Fehler bei maskierten Unterbrechungen
  (kritischer Abschnitt, Schwelle erhöht) → Neustart; Fehler im Handler
  selbst → kein zweites Abfangen (Wiedereintritt je Kern gesperrt); Meldung
  im Kern-Abschnitt.
  Board 25.11., Lauf 1 (`d5_lauf.ps1`): **nicht bestanden** – Schreiben
  auf Adresse 0 startete das Board neu. Ursache: die Prüfung „Unterbrechungen
  frei“ verglich die CLIC-Schwelle mit RVHAL_INTR_ENABLE_THRESH_CLIC; im
  Ausnahmepfad des P4 stimmte das nie, D5 lehnte jeden Fehler ab. Ersetzt
  durch den Zähler der kritischen Abschnitte von FreeRTOS
  (`port_uxCriticalNesting` des Kerns): in einem kritischen Abschnitt
  weiterhin Neustart, sonst nur das Programm beenden.
  Nachweis Board, Lauf 2: Schreiben auf 0, Lesen von 4, unerlaubter Befehl
  – „Hardware-Fehler in Programm … nur dieses Programm wird beendet“ (3 von
  3 abgefangen), 0 Neustarts, Desktop startet danach normal
  (`docs/nachweise/d5/`).
- [x] **D4 Dateimanager** – Kopieren, Verschieben, Löschen mit
  Papierkorb, per Touch (lange drücken = Menü). Nachweis: PC-Test per
  Autopilot, Board-Foto.
  Stand 24.11. (am PC fertig): Kopieren, Ausschneiden/Einfügen, Umbenennen
  und langer Druck = Menü gab es seit P1. Neu: Papierkorb – „Löschen“
  verschiebt (nach Rückfrage) in den Papierkorb des Geräts (SD:
  `ESP32-OS/Papierkorb`, nur im eigenen Ordner; intern: `Papierkorb`), die
  Herkunft steht in `.herkunft`; links unter den Geräten „Papierkorb“, dort
  im Menü „Wiederherstellen“ (fehlende Ordner werden angelegt) und
  „Endgültig löschen“, oben „Leeren“. SD ohne Ordner ESP32-OS: endgültig
  wie bisher. PC-Test `desktop/tests/dateimanager.rs` per Touch: in den
  Papierkorb, wiederherstellen, erneut löschen, endgültig löschen, Leeren
  (Foto `d4_papierkorb.png`). Offen: Board-Foto.
  Nachweis Board (25.11., `d4_lauf.ps1`, nur ansehen): Dateimanager über
  das Startmenü, links „Papierkorb“ → `/sd0/1/ESP32-OS/Papierkorb` mit
  „Leeren“, 0 Objekte; Foto `docs/nachweise/d4/d4_board_papierkorb.png`;
  0 Abstürze. Kopieren/Verschieben/Löschen auf der SD des Nutzers nicht am
  Board ausgeführt (fremde Daten) – Ablauf per Touch im PC-Test.
- [x] **D1 Shell ausbauen** – Pipes, Umleitungen, Skripte, möglichst viele
  Standardbefehle. Nachweis: PC-Tests je Funktion, Board-Foto.
  Stand 24.11. (PC): `kolibri/c/shell_zusatz.c` (eingebunden in
  `shell_haupt.c`; in der Shell nur ein Aufruf am Anfang von
  `command_execute` und sechs Zeilen in der Befehlstabelle): `>`, `>>`, `<`
  und Pipes `a | b | c` für alle eingebauten Befehle; neue Befehle cat,
  grep (-i, -v, -c), wc (-l, -w, -c), head/tail (-n N), sort (-r). Die
  Ausgabe fängt die native Konsole je Faden auf
  (`kos_konsole_aufnahme_*` in `kolibri/src/konsole.rs`), andere
  Konsolenprogramme schreiben ungestört weiter. Skripte (#SHS) gab es schon;
  zwei Fehler der Original-Shell behoben: `ls -1` las hinter dem Textende
  („Error!“), die Skript-Erkennung verglich 4 Bytes ohne Nullzeichen.
  PC-Test `kolibri/tests/shell_umleitung.rs` (i686): 10 Befehlszeilen mit
  Umleitung/Pipe gegen die geschriebenen Dateien geprüft, Skript mit
  Umleitungen, Foto `d1_shell_pipe` (Pipe auf dem Bildschirm, `help grep`),
  `echo x >` ohne Datei meldet einen Fehler. Offen: Board-Foto.
  Nachweis Board (24.11., C1-Lauf): per Touch getippt „ls | wc“ → „2 8
  144“ und „help sort“ (| über die Ebene 123 der Bildschirmtastatur), Foto
  `docs/nachweise/c1/d1_board_pipe.png`; 0 Abstürze.
  Review 24.11. (Diff seit 62a34e3 gegen M/S/D1 und Abschnitt 9) – behoben:
  (1) Shell prüfte malloc/realloc nicht (Datei 450–880 KB → NULL-Schreiben →
  Neustart): jetzt jede Belegung geprüft, höchstens 256 KB je Datei/Pipe,
  Aufnahme der Konsole ebenso begrenzt; (2) Rückfall am Pool vorbei leerte
  die PSRAM-Reserve: nur noch, wenn 2 MB grösster Block bleiben; (3) lange
  Zeilen über printf (2 KB) abgeschnitten: Zeilen direkt geschrieben;
  (4) „ls -“ las hinter das Textende; (5) Dateiname nach > / < endet an
  | < >, > nur nach dem letzten, < nur nach dem ersten Befehl; dazu (alt,
  Original-Shell) Zeilen über 250 Zeichen und überlange Skriptzeilen
  überschrieben den Stapel bzw. CMD → abgelehnt bzw. gekürzt. Test
  `shell_umleitung.rs` um grosse Dateien und falsche Umleitungen erweitert.
- [x] **D2 Medienplayer** – MP3, Ogg, WAV, MIDI über den
  ES8311-Lautsprecher, per Touch; vorhandenen KolibriOS-Player nehmen, wenn
  passend. Nachweis: PC-Test der Dekoder, Board: Ton (Log), Foto.
  Stand 25.11. (PC, Board ist unterwegs): MP3 gab es (nanomp3). Neu WAV
  (`musik::WavLeser`: RIFF/PCM 8 und 16 Bit, mono/stereo, jede Rate,
  andere Blöcke wie LIST übersprungen; gleiche Umrechnung auf die
  Ausgaberate), Liste zeigt .mp3 und .wav, Dateimanager öffnet .wav im
  Musikplayer. Unit-Test `musik::tests::wav_lesen` (16 Bit stereo mit LIST,
  8 Bit mono wertgleich; keine WAV und 24 Bit abgelehnt). Offen: Ogg
  (Vorbis-Dekoder), MIDI (Synthesizer), Board-Nachweis (Ton im Log, Foto).
  Stand 26.11. abends: **MIDI** (`desktop/src/midi.rs`): Standard-MIDI-
  Dateien Format 0/1 mit Tempowechseln, eigener Synthesizer (bis 24
  Stimmen, Dreieck+Rechteck mit Hüllkurve, Kanal 10 als Rauschen), 22050 Hz
  mono, Liste und Dateimanager kennen .mid/.midi. Unit-Tests
  `midi::tests` (Grundton a' = 420–460 Hz gemessen, Länge, Ende, keine
  MIDI-Datei abgelehnt). Offen: Ogg (Vorbis-Dekoder – braucht Fremdcode,
  z. B. lewton oder stb_vorbis, Download mit OK), Board-Nachweis (Ton im
  Log, Foto).
  Board 27.11. (MIDI): eigene Test-Melodie (`werkzeuge/test_midi.py`,
  Format 1, 3 Spuren, Tempowechsel; PC-Test `testmelodie_format1`) über
  den Entwicklungs-Build `ESP32OS_MUSIK_TEST` nach `ESP32-OS/Musik_Test`,
  Musik mit der Datei gestartet: „spielt Testmelodie.mid (22050 Hz)“, nach
  4 s 88 576 Frames ausgegeben (Echtzeit), „Ende“ nach 5,4 s, weiter zum
  nächsten Titel (`docs/nachweise/d2/midi_board.txt`, Foto
  `midi_board.png`). Offen bleibt nur Ogg.
  Ogg (27.11., OK des Nutzers): **stb_vorbis v1.25** aus dem offiziellen
  Repo (nothings/stb, Commit 033efa1, SHA-256 in THIRD_PARTY_NOTICES),
  unverändert in `desktop/c/`, MIT oder Public Domain. Anbindung
  `desktop/src/ogg.rs`: Push-Schnittstelle, Datei stückweise (Fenster 64 KB,
  höchstens 512 KB), Dekoder nur im festen Puffer (384 KB im Heap des
  Players, kein malloc), `NDEBUG` (kein assert/abort), ohne Fortschritt =
  Ende. Player und Dateimanager kennen .ogg/.oga. Tests (64 Bit und i686):
  keine Ogg-Datei/leer/nur Kopf/Zufallsdaten → Fehler; mit echter Datei
  (`OGG_TESTDATEI`, lokal) ganz dekodiert, 63-mal abgeschnitten und 200-mal
  mit gekippten Bytes → nie Absturz oder Endlosschleife.
  Board 27.11. (`werkzeuge/board/d23_lauf.ps1 -OggDatei …`): „spielt
  Test.ogg (48000 Hz)“, 89 088 Frames nach 4 s (Echtzeit), „Ende“, weiter
  zum nächsten Titel, 0 Abstürze (`docs/nachweise/d2/ogg_board.txt`, Foto
  `docs/press/music_player_ogg.png`). Freie Testdatei im Repo seit 28.11.
  (siehe Abweichung „D2 Ogg-Testdatei“).
- [x] **D3 App-Store** – Programme per WLAN aus einem signierten
  Verzeichnis auf GitHub laden, installieren, entfernen, per Touch; gleiche
  Signaturprüfung wie beim OTA. Nachweis: PC-Test Signatur, Board:
  Installieren/Entfernen per Autopilot, Foto.
  Vorgabe des Nutzers (27.11.): anbieten die Spiele (Doom, Quake,
  Würfelwelt, Pudding-Panik), PasswordGen, TinyHashView und die laufenden
  KolibriOS-Programme aus T1; Grundsystem fest; nur GPL-2.0-kompatibel, jedes
  mit Prüfsumme, Download über GitHub Releases; Unmögliches als Abweichung.
  Entwurf (27.11.): Programm „App-Store“ (Liste, Installieren/Entfernen).
  Doom und Quake sind eigene Abbilder (Partitionen doomapp/quakeapp, je
  Release mit SHA256SUMS): echter Download über HTTPS (Zertifikat geprüft) aus
  dem neuesten Release, SHA-256 gegen SHA256SUMS, Schreiben in ihre Partition
  ohne Startplatz-Wechsel (`esp32os_ota_von_url` mit Schalter); Entfernen
  löscht den Kopf des Abbilds; „installiert“ = gültiges Abbild in der
  Partition. Die übrigen Programme sind in die Firmware einkompiliert – ein
  getrennter Download bräuchte einen Lader für Programmcode zur Laufzeit
  (O2, nicht vorhanden): sie werden ein-/ausgeblendet (Einstellungen),
  Menü und Desktop richten sich danach → Abweichung „D3 einkompilierte
  Programme“.
  PC 27.11.: `desktop/tests/appstore.rs` – per Touch (Gesten) Doom
  entfernen (erst nach zweitem Tippen, weil danach ein neuer Download nötig
  ist), wieder installieren (simulierter Download mit Fortschritt),
  PasswordGen aus- und wieder einblenden; Startmenü-Liste folgt, Zustand in
  `hidden_apps` der esp32os.ini und nach dem Neuladen gleich. Fotos
  `d3_*.png`. Kern: `aktualisierung::tests::app_store_datei_und_pruefsumme`
  (nur https-Adresse genau dieser Datei, SHA-256 aus SHA256SUMS).
  Board 27.11. (`d23_lauf.ps1`, Autopilot): Doom entfernen (2× tippen) →
  „APP-STORE: doomapp entfernt“, „nicht installiert – Download“; Installieren
  → Download aus Release v1.0.4 über HTTPS (Zertifikate geprüft), danach
  „installiert“; doomapp am Board ausgelesen = bytegleich zu doomapp.bin
  des Releases (SHA-256 fd9c93b7…); PasswordGen entfernt und wieder
  installiert; 0 Abstürze (`docs/nachweise/d3/`).
- [x] **SD Stabilitätsrunde nach Teil D** – wie SB mit allen neuen
  Programmen. Nachweis: Log ≥ 30 min, 0 Abstürze.
  Nachweis 27.11.: Autopilot neu aus `desktop/tests/stabil.rs` (i686, mit
  App-Store), `stabil_lauf.ps1 -Minuten 40` auf dem Stand mit D2/D3:
  0 CPU-Fehler, 0 abort, 0 Panik, 0 Programmabstürze, 0 „Speicher voll“,
  0 Neustarts (`docs/nachweise/sd/sd_auswertung.txt`).
- [x] **R12 v1.2 vorbereiten** – README, CHANGELOG, Paket, Release-Check;
  OK in STATUS erbitten. Am Ende: Liste aller Punkte mit Nachweis.
  Erledigt 18.12.: `VERSION` 1.2, CHANGELOG-Abschnitt „1.2 (not released
  yet)“, Release-Text `docs/release/v1.2.md` (Inhalt Z1–Z11, Dateitabelle),
  Paket `release_paket.ps1 -Version 1.2` mit Release-Prüfung (keine
  WLAN-Daten, keine lokalen Pfade) – `docs/nachweise/v12/release_paket_v1.2.txt`;
  Starttest beider Boards mit den Release-Dateien –
  `docs/nachweise/v12/starttest_release_v1.2.txt`. README nennt erst beim
  Veröffentlichen 1.2 als neueste Version (Zeilen „latest release“ und
  Grösse). OK des Nutzers in STATUS erbeten. Nutzer-OK 18.12. („Ja pushe
  es und mache weiter“): Paket neu gebaut, Starttest wiederholt, README
  und CHANGELOG auf 1.2, Release `v1.2` veröffentlicht.
  Danach Update über WLAN am Guition 1.1 → 1.2 aus dem Release geprüft,
  bitgleich (`docs/nachweise/v12/update_guition_1.1_auf_1.2.txt`).
  Punkte seit 1.1 mit Nachweis: Z1–Z3 (Malen, Zahlenschieber, Minenfeld),
  Z4–Z8 (Sudoku, Vier, Stoppuhr, Schlange, Paare), Z9 (−165 KB), Z10
  (Board-Test), Z11 (Solitär), Tastatur-Tests unter Last – je mit Nachweis
  bei ihrem Punkt in Teil Z bzw. Q2.

## Q2. Qualität 1.0.6 (Nutzer 28.11.)

Der Reihe nach abarbeiten. Punkte heissen Q2.1–Q2.5 (nicht zu
verwechseln mit dem älteren Punkt „Q2 Wetter-App“ in Teil Q). Bei der
Absturzsuche gilt `EFFORT: xhigh empfohlen`. Kein Release ohne OK des
Nutzers.

- [x] **Q2.1 Tastatur-Absturz beim Schnelltippen** – stürzt ohne Meldung
  ab. Mit dem Autopilot sehr schnelle Touch-Folgen auf die
  Bildschirmtastatur einspeisen (z. B. 20 Tasten pro Sekunde, zwei Finger
  gleichzeitig, Tippen während des Wechsels auf Grossbuchstaben oder
  Zahlen). Erst den Absturz nachstellen, dann die Ursache finden und
  beheben, nicht nur abfangen. Nachweis: 10 Minuten Schnelltippen ohne
  Absturz, Bildschirmfoto mit richtigem Text.
  Nachweis (28.11.): `docs/nachweise/q2_1/q21_board.txt` – 10 Minuten
  Schnelltippen am Board (q21_lauf.ps1: 20 Tasten/s, zwei Finger,
  Rollover, Tippen 5 ms nach Shift/123, Rück, Enter): 0 Abstürze,
  0 Neustarts, kein Wächter/Stapelüberlauf, @tastatur-Speicher gleich;
  Schlussfoto `q21_schluss_esp32_os_test.png` zeigt „esp32 os test“.
  Gefunden und an der Ursache behoben: (1) Kern hatte je Fenster nur einen
  Platz für einen gedrückten Knopf – schnelle Tipps überschrieben sich
  (nach 2 min 5–40 Zeichen statt Hunderten) → Warteschlange (32);
  (2) jeder Ebenenwechsel löschte alle Knöpfe und zeichnete die Tastatur
  ganz neu – halb leere Tastatur sichtbar (`q21_vorher_halbe_tastatur.png`),
  Tipps gingen ins Leere → Tasten werden an ihrer Stelle übermalt.
  PC-Test `desktop/tests/tastatur_schnell.rs`, Autopilot-Wiederholung
  `a:b:n:7` mit Test `autopilot_wiederholung.rs`. Der gemeldete Absturz
  selbst liess sich nicht auslösen (Abweichung „Q2.1 Absturz nicht
  nachgestellt“).
  **Nachtrag Browser (Nutzer 29.11.: der Fehler trat im Browser auf):**
  `docs/nachweise/q2_1/q21_browser_board.txt` – Adressleiste 3 min und
  Textfeld einer Seite (Skript baut bei jeder Eingabe das DOM neu)
  **10 min** Schnelltippen am Board: 0 Abstürze, 0 Neustarts, Browser
  läuft weiter; Schlussfoto `q21_browser_schluss_esp32_os_test.png`
  („Q esp32 os test“). PC-Test `netsurf` `schnelltippen` (64 Bit und
  i686, Zeichen aller Ebenen, Rück, Pfeile, Enter) grün. Dabei gefunden
  und behoben: Tastatur war mitten im Ebenenwechsel sichtbar
  (`q21_browser_vorher_halb_umgeschaltet.png`) → neue Funktion 12.3
  „Neuzeichnen beginnen, Knöpfe behalten“, die Tastatur zeigt den
  Wechsel erst ganz (Test `neuzeichnen_halten.rs`).
- [x] **Q2.2 Hellblaues Aufblitzen** – im Code suchen, wo Hellblau als
  Farbe vorkommt (Füllfarbe, Boot-Farbe, leerer Puffer, Löschen vor dem
  Neuzeichnen) und wann ein halbfertiges Bild auf den Bildschirm kommt
  (PPA, DMA, Pufferwechsel). Mit Logs nachweisen, in welchem Moment es
  passiert. Beheben, sodass nie ein leeres oder halbfertiges Bild sichtbar
  ist. Nachweis: Log vorher/nachher, Ursache und Änderung.
  Nachweis (29.11.): `docs/nachweise/q2_2/q22_board.txt` – Bildwächter im
  Desktop (meldet jedes Bild, das zu ≥ 25 % ohne Fenster ist). **Vorher:**
  „leeres Bild (100 % Kern-Hintergrund 3a6ea5) bei 61 ms … vorbei bei 227
  ms“ – nach dem Einschalten 166 ms hellblau: `@start` las erst die
  Einstellungen aus dem Flash und legte danach sein Fenster an; der Kern
  zeigt ohne Fenster seinen Hintergrund 0x3A6EA5 (Ablauf: Panel lila →
  hellblau → schwarzer neuer Fensterpuffer → Startbild). **Nachher:** kein
  leeres Bild; „erstes Bild mit Fenster bei 61 ms (vorher nichts
  gezeigt)“, 0 Abstürze. Änderungen: Desktop gibt vor dem ersten Fenster
  kein Bild aus; Panel-Füllung, Kern-Hintergrund (Board) und neuer
  Startbild-Puffer in der Startfarbe 0x0E1A2B; `@start` legt das Fenster
  vor dem Laden der Einstellungen an. **Halbfertige Fenster:** Der Kern
  übernimmt ein Fenster nicht, solange sein Programm zwischen 12.1 und 12.2
  neu zeichnet (höchstens 100 ms) – PC-Test `neuzeichnen_halten.rs`
  (halbrotes Fenster nie sichtbar; ohne die Änderung nach 2,9 ms sichtbar,
  Test schlägt fehl). PPA/Pufferwechsel geprüft: Umschalten erst am
  Bildende, geänderte Zeilen über alle drei Bildspeicher nachgetragen.
- [x] **Q2.3 Weitere Bildfehler** – alle Programme öffnen, schliessen,
  verschieben, schnell wechseln, Startmenü schnell auf und zu. Jeden
  sichtbaren Fehler (Flackern, falsche Farben, Reste alter Fenster,
  abgeschnittene Ränder) mit Bildschirmfoto in einer Liste festhalten und
  beheben. Nachweis: Liste mit Foto vorher/nachher je Fehler.
  Nachweis (29.11.): `docs/nachweise/q2_3/q23_liste.txt` – Rundgang am
  Board (Autopilot `q23_lauf.ps1`, alle Programme öffnen, ziehen,
  schliessen, Taskleiste wechseln, Menü 10× schnell; 58 Fotos je Lauf,
  0 Abstürze, Bildwächter ohne leeres Bild). 7 Fehler mit Foto
  vorher/nachher: Musik-Hinweis abgeschnitten, Taskleiste zeigte nur 2
  von 3 Fenstern, Taskleisten-Reihenfolge sprang, offenes Startmenü als
  Taskleisten-Eintrag, Startmenü schnell auf/zu verlor Tipps und blieb
  offen (Menü-Zustand atomar; Kern prüft beim Loslassen das Rechteck des
  gedrückten Knopfs und nimmt beim Drücken während des Neuzeichnens die
  Knöpfe von vorher – Board: 20 von 20 Tipps, am Ende zu,
  board_menue_20_tipps_zu.png), Tastatur halb umgeschaltet (Q2.1),
  Task-Manager „Faeden“ → „Fäden“. Tests knopf_beim_neuzeichnen,
  bildfehler_lauf, taskleiste_eintraege. Nicht behoben: thashview
  (KolibriOS-Originaltext) zeigt „No file selected!“ englisch.
- [x] **Q2.4 Browser zeigt immer, was passiert** – nie nur eine weisse
  Seite. Ruhige, kurze Meldung als schmale Leiste oben, auf Deutsch, für:
  lädt gerade (Fortschritt oder sich bewegende Anzeige); Seite zu gross,
  nach 512 KB abgeschnitten; JavaScript-Speicher voll, Seite ohne
  JavaScript angezeigt; Fehler beim Laden (keine Verbindung,
  Zeitüberschreitung, Zertifikat). Nachweis: Bildschirmfoto für jeden Fall.
  Nachweis (29.11.): `docs/nachweise/q2_4/q24_nachweis.txt` – Meldungsleiste
  oben über der Seite (c/meldung.c, nur sichtbar, wenn es etwas zu sagen
  gibt): grau „Lädt …  N KB“, gelb „Seite zu gross – nach 512 KB
  abgeschnitten“ / „JavaScript-Speicher voll – Seite ohne JavaScript
  angezeigt“ / „Seite erschien nicht – ohne JavaScript angezeigt“, rot
  „Fehler beim Laden: keine Verbindung | Zeitüberschreitung | Zertifikat
  ungültig | Adresse nicht gefunden | Verbindung abgebrochen“. Fotos je
  Fall: PC (q24_pc_laedt, _zu_gross, _js_speicher_voll, _keine_verbindung;
  Tests meldungsleiste_laedt, html_abgeschnitten, ohne_js_rueckfall_speicher
  und _zeit, meldungsleiste_keine_verbindung, meldung_fehlertexte) und Board
  (board_laedt_130kb, _fehler_keine_verbindung, _ohne_javascript,
  _fehler_zertifikat, _fehler_zeitueberschreitung; 0 Abstürze). Die Leiste
  liegt als eigenes Feld nur während der Anzeige über der Seite, wird nach
  jedem Zeichnen der Seite mitgezeichnet und beim Rollen nicht mitkopiert.
  „Seite zu gross“ am Board nicht fotografiert (Gutenberg in Wartung,
  Wikipedia bricht vorher ab) – Abweichung „Q2.4 zu gross am Board“.
- **Review Q2 (29.11., Subagent, Diff seit 89ba3b1 gegen PLAN und
  Abschnitt 9):** kein Absturz-, Speicher- oder 64-Bit-Atomic-Fund.
  Behoben: (1) Schirm: ein gehaltener Bereich zeigte im anderen Puffer
  kurz den Stand von vor zwei Bildern (Taste sprang zurück) – gehaltene
  Bereiche kommen jetzt aus dem angezeigten Puffer (Test
  neuzeichnen_halten Fall 1c, ohne Korrektur rot); (3) Meldungsleiste:
  Ladebeginne von Iframes zählten als neues Laden (Zähler zurück, Hinweis
  „ohne JavaScript“ fehlte nach dem Neuladen) – nur ein neuer Inhalt des
  Hauptfensters zählt (Test ohne_js_hinweis_mit_iframe: Seite mit
  Iframes, Hinweis steht nach dem Neuladen; der Test ist auch mit dem alten
  Code grün, weil das Neuladen sofort beginnt – das sichtbare alte
  Fehlerbild war der KB-Zähler, der bei jedem Iframe auf 0 sprang; dafür
  kein eigener Test). Nachgezogen (13:40): (2) ein Programm, das ohne
  Pause neu zeichnet, stand auf dem Schirm still – jetzt höchstens 100 ms
  am Stück gehalten, dann ein Bild (Test neuzeichnen_halten Fall 1d: ohne
  Korrektur 0 Wechsel in 480 ms); (4) die rote Leiste bleibt nur für
  NetSurfs Fehlerseite (about:…), sonst beginnt ein gewöhnliches Laden
  (Test meldungsleiste_keine_verbindung sichert die Fehlerseite ab);
  (7) alte Knöpfe gelten nur noch während der Haltezeit, ein zweites 12.1
  behält die letzte ganze Liste (Test knopf_beim_neuzeichnen Fall 4, ohne
  Korrektur rot). Offen (geringe Sicherheit, siehe Abweichung „Review Q2
  Rest“): 5, 6, 8.
- [x] **Q2.5 Stabilitätsrunde** wie bei 1.0.5 (Dauertest 75 Minuten,
  m4_lauf.ps1). Nachweis: 0 Abstürze, 0 Neustarts.
  Nachweis (29.11.): `docs/nachweise/q2_5/dauertest_75min.txt` – 75 min,
  10 Runden (alle Programme, Menü auf/zu, Browser mit Links, Ruhezustand):
  0 Guru Meditation, 0 abort(), 0 Panik, 0 Programmabstürze, 0 Speicher
  voll, 0 Neustarts, 0 Startfehler, 0 Runden mit Resten; interner RAM
  frei 218 KB → 214 KB (−4 KB, tiefster Wert 212 KB). Foto nach 70 min
  `dauertest_70min.png`. Lief mit dem Stand Q2.1–Q2.4 vor den zwei
  Review-Korrekturen (Schirm-Halten, Iframe-Zählung); diese sind danach
  gebaut und am Board geflasht (bau_normal fehlerfrei).
  Zweiter Lauf (13:23–14:38, `dauertest_75min_2.txt`, mit den
  Review-Korrekturen 1 und 3): wieder 0 Abstürze, 0 Neustarts, 0
  Startfehler, RAM 218 → 214 KB (−4 KB). Die Korrekturen 2, 4 und 7 kamen
  während dieses Laufs dazu: Tests grün, Firmware danach gebaut und
  geflasht, aber nicht mehr im Dauertest.

- [x] **Release 1.0.6** (OK des Nutzers 29.11., ohne neuen Dauertest –
  die zwei Läufe aus Q2.5 gelten). Nachweis: `docs/nachweise/v106/` –
  alle Tests grün; Paket `release_paket.ps1 -Version 1.0.6`, Prüfungen der
  9 Dateien sauber (keine WLAN-Daten, keine Pfade, private Suchbegriffe 0
  in exakter Schreibweise); GitHub-Release v1.0.6 (Ziel main 0fc98a9,
  neuestes), Dateien geprüft; Web-Flasher liefert 1.0.6 (Lauf
  46275599152). Release-Text `docs/release/v1.0.6.md`.

- [x] **1.0.7 vorbereitet** (29.11., nicht veröffentlicht): Meldungsleiste
  folgt der Sprache (LANGUAGE, Englisch Standard) – Test
  meldungsleiste_englisch, Foto `docs/nachweise/v107/meldungsleiste_englisch.png`.
  Ablauf neuer Nutzer am Board (Start, Desktop, englische Seite, Doom aus
  dem App-Store, bytegleich mit v1.0.6): 0 Abstürze; 3 Fehler notiert in
  `docs/nachweise/v107/neuer_nutzer.txt`. VERSION 1.0.7, CHANGELOG,
  Entwurf `docs/release/v1.0.7.md`.

- [x] **1.0.7 Nacharbeit** (29.11.): (1) Detailzeile der Fehlerseite folgt
  der Sprache (transport_esp.c/transport_pc.c, Englisch Standard; Test
  meldungsleiste_englisch prüft „Connection refused“ und die englischen
  Kurztexte); (2) Logzeilen während eines Bildschirmfotos werden
  gepuffert und danach ausgegeben (hw.rs; Board: 64 Zeilen aus den
  Fotofenstern im Log, `docs/nachweise/v107/board_kurztest.txt`);
  (3) Wikipedia am Board ohne Abbruch (860 KB, bei 512 KB abgeschnitten,
  direkt nach dem WLAN gestartet wie im fehlgeschlagenen Lauf) – siehe
  Abweichung; (4) Review-Rest: Befund 5 behoben (Leistenzustand je Tab,
  Tests meldung/ohne_js/abgeschnitten grün), Befund 6 behoben
  (Taskleisten-Knöpfe nach Fenster-Slot, Test taskleiste_eintraege grün),
  Befund 8 kein Fehler (siehe Abweichung).

- [x] **PR #3 Guition JC4880P443C_I_W** (aramix, 05.12.): auf beiden Boards
  testen und übernehmen (ohne Web-Flasher-Teil, der kommt erst nach OK des
  Nutzers). Stand 05.12. (Zweig `guition`, lokal): PR übernommen (Autor
  aramix, ed58174) und integriert (f021708, d99896b: Review-Punkte
  cmake_utilities 0.5.3 und Änderungshinweis, `bauen_flashen.ps1 -Board`,
  Review-Befunde behoben). Alle Tests grün (64 Bit und i686), Firmware
  beider Boards gebaut. Guition (Rev. v1.3, 16 MB, ohne SD-Karte) vorher
  komplett gesichert (`sicherung/guition_original_16mb.bin`, verify OK),
  getestet: Erststart-Einrichtung, Desktop ×1,25 nach 0,5 s, Ecken von Hand
  (Nutzer) und per Autopilot, Startmenü, Tastatur, Schnelltippen, Rundgang
  16 Programme (58 Fotos), Browser (lokale Startseite), Updater/App-Store
  aus; 0 Abstürze in allen Läufen (`docs/nachweise/pr3/`). Nicht geprüft:
  Doom/Quake (keine SD-Karte, Autopilot startet keine Spiele), Browser mit
  Netz (Testnetz aus wlan.local abgelehnt). **Offen:** Waveshare-Tests wie
  1.0.7 + 30 min Dauertest (Board war nicht angeschlossen), dann in
  esp32-os übernehmen, pre-push, main pushen; PR-Kommentar-Entwurf in
  `promo.local/pr3_kommentar.md`.
  Abschluss 05.12. (Nutzer: „merge den request und veröffentliche die
  software“): Waveshare mit 1.0.8 geprüft – Start, Wikipedia, App-Store
  (installiert und geprüft), Dauertest 30 min 0 Abstürze, 0 Neustarts
  (`docs/nachweise/v108/`); alle Tests grün; als 1.0.8 veröffentlicht
  (Waveshare-Dateien, Guition aus den Quellen, Web-Flasher unverändert
  bis auf die Version).
- [wartet] **Später: drittes Board (Issue #4, Ratty7198)** – ESP32-P4-Core-DEV-KIT
  mit 6,25"-Panel (720×1560) und eigenen Korrekturen; nach PR #3 prüfen, ob
  es sich als weitere Board-Wahl wie beim Guition einfügen lässt.
  20.12.: Issue auf Wunsch des Nutzers geschlossen (der Melder hat die
  Anpassung für sein Panel selbst in seinen Stand übernommen). Bleibt offen,
  falls er sie als Pull Request schickt.
  25.12.: wartet auf den Melder; ohne sein Board nicht prüfbar.

- [x] **Fehler 05.12.** Guition-Hänger im Browser (PPA) und „no connection“
  bei 20min.ch (eigentlich Speicher voll) behoben, Build-Lücke bei
  esp32/netsurf/c geschlossen. Nachweis `docs/nachweise/fix_1205/`.
- [x] **Browser-Speicher bei grossen Nachrichtenseiten** (20min.ch: Bilder
  füllen die 10,5 MB) – Bildspeicher begrenzen statt die Seite abzubrechen.
  Erledigt mit Y1 (13.12.): Bildcache-Grenze, `loading="lazy"`,
  Bild-Reserve 2 MB, verkleinertes Dekodieren, verlassene Seiten werden
  freigegeben; Nachweis siehe Y1 (20min.ch lädt auf beiden Boards).

- [x] **Release 1.0.9** (06.12., OK des Nutzers): Guition-Hänger und
  Speichermeldung; beide Pakete, Datenschutz-Check, Starttest beider Boards
  mit den Release-Dateien (`docs/nachweise/v109/`).
- [x] **Release 1.1** (14.12., OK des Nutzers nach dem 180°-Test aller
  Spiele): beide Pakete (`docs/nachweise/v11/release_paket_v1.1.txt`,
  Release-Prüfung ohne WLAN-Daten und Pfade), Starttest beider Boards mit
  den Release-Dateien (`starttest_release_v1.1.txt`: Desktop nach 2,8 s
  bzw. 2,0 s, WLAN läuft), Y10-Spieletest (`y10_spiele_gedreht.png`),
  alle Tests grün (ein wackeliger Test, siehe unten).
- [x] **Tastatur-Tests unter Last robuster machen:** d8_tastatur und
  gedrueckte_taste_kleiner_und_dunkler schlugen je einmal fehl, als
  parallel Firmware gebaut wurde (feste Wartezeit 150 ms); ohne Last
  6 × 79/79 grün (06.12.). Auf ein Ereignis warten statt auf eine Zeit.
  Ebenso `bildschirmfoto_per_uhr_und_menue` (14.12.): einmal rot im
  Gesamtlauf (Pixelvergleich während eines Neuzeichnens), danach allein
  3 × grün.
  Erledigt 18.12.: d8_tastatur (`bild` wartet auf zwei gleiche Fotos) und
  gedrueckte_taste_kleiner_und_dunkler (wartet auf Ruhe und auf das
  Neuzeichnen der Taste) warten auf Ereignisse; der Bildschirmfoto-Test
  vergleicht die Pixel bis zu 2 s lang. Nachweis: alle drei Testdateien
  5 × hintereinander grün unter Volllast aller Kerne (Python-Lastschleifen
  parallel), je `test result: ok`.

### X. Extremtest und WLAN-Update Guition (Nutzer 06.12.)

- [x] **X1 Extremtest-Generator** (`esp32/desktop/tests/extrem.rs`): Seed
  20261206 (xorshift64*), zehn abwechselnde Szenarien (Programme,
  Browser, Tastatur, Musik im Hintergrund, App-Store Doom, Doom/Quake,
  Dateien/PDF/Bild, WLAN aus/an beim Laden, wenig Speicher, Startmenü/
  Home), jedes mit Foto-Prüfpunkten und erwarteten Log-Zeilen
  (`extrem_erwartung.txt`); läuft auch am PC (Teil von `alle_tests.sh`).
  Auswertung `esp32/werkzeuge/board/extrem_auswertung.py` (Abstürze,
  ungeplante Neustarts, hängende Bilder, Szenario-Ergebnisse, RAM-Verlauf
  aus den 30-s-Zeilen „SPEICHER“). Ablauf `extrem_lauf.ps1`.
  Nachweis: `alle_tests.sh` 13.12. FEHLER=0, darin i686 desktop mit
  `--test extrem` grün; Board-Lauf 6 (X2): 186 von 186 Szenarien
  begonnen, 343 Prüfpunkte, 207 Log-Muster, 30 Ordnerlisten und
  246 RAM-Messungen von `extrem_auswertung.py` ausgewertet.
- [x] **X2 2 h Extremtest Guition, 0 Abstürze** – Befunde und Behebung:
  - Taskleiste: Eintrag blieb aktiv nach Schliessen (shell.rs) – PC-Lauf
    rot, nach Fix grün.
  - Guition-SD-Karte nach ~27–30 Software-Neustarts weg (sdmmc 0x107):
    `esp_restart` setzt den SDMMC-Host des P4 nicht zurück. Fix:
    Neustart als System-Reset (`hw::neustart_als_system_reset`) plus
    Wiederherstellung in `speicher::sd_einbinden`. Nachweis
    Neustart-Schleife: vorher Ausfall bei Zyklus 30 bzw. 27, danach
    150/150 eingehängt (alle `rst:0x3 SW_SYS_RESET`).
  - Leerer Autopilot liess den Desktop abstürzen (`lib.rs`, `then_some`
    wertete `v[0]` sofort aus) – Bootschleife; Regressionstest
    `leerer_ablauf_stuerzt_nicht_ab` rot ohne, grün mit Fix.
  - 2-h-Lauf 1 (Seed 20261206) nur 30 von 186 Szenarien: nach jedem Spiel
    wartete der Autopilot die ganze bisherige Laufzeit nochmals ab
    (`autopilot_ab`: `uhr − punkt` mit `saturating_sub` = 0, weil die Uhr
    nach dem Neustart bei 0 beginnt); Bildschirm schlief ein, Tipps gingen
    daneben (Quake statt Programm). Fix: Vorlauf der Autopilot-Uhr; Test
    `nach_dem_spiel_sofort_weiter` rot ohne, grün mit Fix.
  - Gleiche Zeit, umgekehrte Reihenfolge der Autopilot-Befehle (Review):
    Test `autopilot_reihenfolge` rot ohne, grün mit Fix.
  - Guition-/daten voll (alle 181 Cluster belegt, nur ~10 in Dateien:
    verlorene Ketten aus dem Probelauf, als die WAD noch ohne Platzprüfung
    kopiert wurde) → Einstellungen nicht speicherbar, Ersteinrichtung nach
    jedem Neustart, `/sys/logo.png` abgeschnitten → libimg_demo (KolibriOS,
    prüft NULL nicht) stürzte 2× ab. Fix: Partition neu formatiert,
    halb geschriebene Systemdateien werden entfernt (`sys_dateien_ablegen`).
  - Auswertung: abgeschnittene Neustart-Ankündigung („– Neustar“) als
    ungeplanter Neustart gezählt (8 → 0), Foto-Pause als Hänger gezählt,
    zweite Ordnerliste gegen die erste verglichen (Review) – behoben.
  - SD-System-Reset nur mit bestätigtem NVS-Merker (Review, sonst
    Reset-Schleife bei vollem NVS).
  - Lauf 2: Wiederaufsetzen nach dem Spiel nahm den ersten Punkt nach der
    Abfahrt – startete das Spiel 0,4 s nach dem `!weiter`, fielen sieben
    Szenarien weg. Fix: nächstgelegener Punkt (bis 10 s); Test
    `abfahrt_knapp_nach_dem_punkt` rot ohne, grün mit Fix. Merker
    `ap_weiter` trägt die ELF-Kennung des Abbilds (Review: alter Merker
    nach Abbruch).
  - Lauf 2: Browser stürzte 2× ab (`Heap::free(0x20)`, `strcmp(NULL)`),
    beide nach „HTML nach 512 KB abgeschnitten“ und NSERROR_DOM: NetSurf
    gab in `browser_window__handle_error` den Inhalt frei und benutzte
    danach dessen Adresse; scheiterte die Fehlerseite selbst, lud es sie
    109-mal neu. Fix (Kopie in netsurf/build.rs): eigene Referenz auf die
    Adresse, keine Fehlerseite für die Fehlerseite.
  - Lauf 2: im Speicher-Szenario bekam das Startmenü kein Fenster mehr
    (13× „@menu: Speicher voll“), der Nutzer konnte nichts mehr öffnen.
    Fix: gewöhnliche Programme lassen den Diensten 768 KB System-Heap frei
    (`grafik::VORBEHALT_DIENSTE`); Test `dienst_vorbehalt` rot ohne, grün
    mit Fix. Ein grosses Programm wird bei knappem Speicher sauber
    abgelehnt (Meldung) – das wertet die Auswertung im Speicher-Szenario
    als richtig, Abstürze von Diensten bleiben Fehler.
  - Lauf 3 (bis Szenario 158): der Vorbehalt wurde vom grössten freien
    Block abgezogen. Nach den Speicher-Szenarien war der PSRAM zerstückelt
    (2,7 MB frei, grösster Block 1,3 MB) – Dateimanager, Notizen, PDF,
    Browser bekamen auch ohne offene Programme kein Fenster (12× „program
    memory full“ ausserhalb der Speicher-Szenarien); in Szenario 158 trafen
    die Tipps deshalb den Desktop und starteten Würfelwelt (Ablauf stand).
    Fix: Vorbehalt am gesamten freien Heap (`grafik::fenster_grenze`,
    Plattform `system_frei_gesamt`); die Meldung nennt Bedarf, grössten
    Block und Gesamt. Test `heap_zerstueckelt` rot ohne, grün mit Fix.
    Extremtest-Build: unerwartetes Startziel (Würfelwelt/Pudding) wird als
    Fehler gemeldet und verlassen, die Auswertung zählt ungeplante Spiele.
  - Lauf 3, Musik-Szenarien 17 und 124: nach „alle schliessen“ blieben
    Dateimanager und Musik offen. Mit dem Seed nachgestellt (Mini-Ablauf
    Szenario 17 ×3, 2 von 3 falsch) und gemessen (`ns_ende` im Log): der
    Browser verliess seine Schleife nach dem Kreuz sofort (0–64 ms), sicherte
    dann aber Verlauf, Lesezeichen und Cookies (bis 4,7 s, Seite lud noch) –
    so lange stand sein Fenster und fing den nächsten Tipp ab, der dem
    Dateimanager galt. Fix: Kern-Funktion `sys::fenster_entfernen` (Fenster
    sofort weg, Faden läuft weiter), der Browser ruft sie beim Kreuz. Test
    `kern/tests/fenster_entfernen.rs` rot ohne, grün mit Fix.
  - Lauf 4, Szenario 56 (Speicher): „@menu: program memory full“ – Menü
    brauchte 298 KB, grösster Block 544 KB, gesamt 1347 KB; verlangt waren
    Puffer plus Reserve (256 KB) am Stück. Fix: Dienste brauchen nur den
    Puffer am Stück, die Reserve zählt am gesamten Heap
    (`grafik::fenster_grenze`). Test `heap_zerstueckelt` (Startmenü bei
    grösstem Block 400 KB) rot ohne, grün mit Fix.
  - Testaufbau: Testnetz-Verbindung wird bis zur ersten Verbindung
    wiederholt (einmal Grund 201 → Board ohne Netz); Extrem-Build blendet
    Doom zu Beginn eines Laufs wieder ein (abgebrochener Lauf liess es
    ausgeblendet); Zuschlag der Mitschnittzeit 600 → 1500 s.
  - Lauf 5 (06./07.12., Seed 20261206, alle 186 Szenarien, 2 h 27 min):
    Guru/Panic/Stapelüberlauf/Watchdog 0, ungeplante Neustarts 0, hängende
    Bilder 0, 337/343 Prüfpunkte, 207/207 Logmuster; RAM intern 184 → min
    175 → Ende 208 KB, PSRAM 2883 → min 886 → Ende 3195 KB. Aber
    **3× Programmabsturz Browser** (Szenarien 70, 107, 170: `strcmp(NULL)`
    bzw. `lwc__calculate_hash(NULL)`, immer nach Wikipedia „RISC-V“, auf
    512 KB gekürzt, DOM-Fehler 22); die 6 falschen Prüfpunkte sind Folgen.
    Ursache am PC (i686, Board-Heap 10,5 MB) gefunden: doppelte Freigabe in
    libcss – `css__get_parent_bloom` gab dem Elternknoten einen geliehenen
    Bloom, den der Fehlerpfad (`CSS_NOMEM` aus `presentational_hint`)
    freigab; danach Zyklus im Heap-Treap. Fix in `netsurf/build.rs`
    (`css_auswahl_kopie`: Eltern besitzt den Bloom, Fehlerpfad löst ihn vor
    dem Freigeben). Dazu im Kern: Belegt-Bit im Blockkopf, doppelte oder
    fremde Freigaben werden abgelehnt und als „Speicherfehler:“ geloggt
    (`heap::abgelehnte_freigaben`); Absturzmeldung mit Rücksprungadresse
    und Code-Adressen vom Stapel. Tests
    `css_auswahl_fehlerpfad_ohne_doppelte_freigabe` (rot ohne, grün mit
    Fix) und `doppelte_freigabe_abgelehnt`; RISC-V-Seite am PC mit
    Board-Heap: 0 abgelehnte Freigaben.
  - Board-Kurztest Szenario 70 ×6 mit dem libcss-Fix (07.12.): 0
    Speicherfehler, aber weiterhin 3× Absturz Browser `strcmp(NULL)` bei
    0x4ff1a790, Rücksprung = `fbtk_text.c:589` (`fbtk_set_text`). Ursache
    (12.12.): bei knappem Speicher liefert `strdup` in
    `browser_window_set_status` NULL, und NULL ging als Statustext an die
    Oberfläche. Fix in `netsurf/build.rs`: Status bei fehlendem Speicher
    auslassen (`browser_window_kopie`), `fbtk_set_text` nimmt NULL als
    leeren Text und bleibt bei fehlgeschlagener Kopie leer (`text_kopie`).
    Test `status_ohne_speicher_kein_null` (füllt den Heap): ohne Fix rot
    (NULL an die Oberfläche), mit Fix grün. Board-Kurztest danach: 6/6
    Szenarien, 0 Abstürze, 0 Speicherfehler, 0 Neustarts. Review (13.12.):
    bei fehlgeschlagener Kopie blieben Breite und Caret-Versatz alt – jetzt
    läuft `fbtk_set_text` den normalen Weg mit Länge 0 weiter.
  - **Lauf 6 (12.12., Seed 20261206, 2 h 2 min, alle 186 Szenarien): alles
    richtig.** 343/343 Prüfpunkte (9 mit sauber abgelehntem Programm im
    Speicher-Szenario), 207/207 Log-Muster, 30/30 Ordnerlisten; 0 Guru
    Meditation, 0 abort, 0 Panik, 0 Programmabstürze, 0 Stapelüberlauf,
    0 Wachhund, 0 Speicherfehler; 106 Starts = 105 geplant + erster Start,
    0 ungeplante Neustarts, 0 Hänger, 0 serielle Trennungen. RAM (246
    Messungen alle 30 s): intern Anfang 183 KB, min 175 KB, Ende 207 KB,
    kleinster Block 62 KB; PSRAM Anfang 2879 KB, min 661 KB (Speicher-
    Szenarien), Ende 3190 KB – kein Abwärtstrend.
- [x] **X3 WLAN-Update Guition** wie Waveshare: nur `guition-esp32os.bin`,
  SHA-256, Rollback; fremdes Board abgelehnt (Projektkennung
  esp32os-waveshare/-guition, Fehler 0x10A), Release-Paket mit beiden
  Dateien. Tests über lokale Testquelle (`update_testquelle.py`,
  `update_lauf.ps1`): Erfolg, Prüfsumme falsch, Abbruch mitten im Download.
  Nachweis 12./13.12. am Guition (Testquelle v9.9.9, nur `guition-`-Dateien
  abgefragt): **erfolg** – 5998272 Byte in esp32os_b geschrieben und
  geprüft, Neustart, „esp32os_b als gültig markiert (war in Prüfung)“, nach
  erneutem Start weiter B; **sha** – „Prüfsumme des Abbilds stimmt nicht“,
  nicht installiert, nach Neustart weiter esp32os_a; **abbruch** – Quelle
  bricht nach 2000000 Byte ab, „Abbild unvollständig“, nicht installiert,
  nach Neustart weiter esp32os_a. Zusätzlich **fremd** – Waveshare-Abbild
  unter dem Guition-Namen: „Abbild für ein anderes Board: esp32os-waveshare“,
  nicht installiert, weiter A; **defekt** – Abbild startet nicht (Panik),
  Bootloader-Rollback: „esp32os_b ist als ungültig markiert – läuft wieder
  esp32os_a“, auch nach erneutem Start. Board-Trennung: Test
  `updater_ignores_other_boards_assets` (beide Richtungen, App-Store-Dateien,
  HTTP nur für die Testquelle). Release-Paket: `release_paket.ps1` baut
  beide Boards (`guition_release.py`, eigene `guition-SHA256SUMS`).
  Testskript: `$Fall:` in PowerShell als Laufwerk gelesen → `${Fall}:`;
  Log-Muster mit Umlauten (Datei ohne BOM) kodierungsunabhängig.
- [x] **X4 Gegenprüfung Waveshare:** alle Tests, 30 min Extremtest.
  Nachweis: Lauf 8 (13.12., Seed 20261206, 45 Szenarien, 32 min, Stand des
  Commits): „ERGEBNIS: alles richtig“ – 81/81 Prüfpunkte, 51/51 Log-Muster,
  8/8 Ordnerlisten, 0 Abstürze, 0 ungeplante Neustarts (28 Starts, 27
  geplant), 0 Hänger; RAM intern 203→min 194→208 KB, PSRAM 3008→min
  1212→2960 KB; Browser startet unter Musik mit 7680–9728 KB Heap; im
  Speicher-Szenario 1× sauber abgelehnt (wie geplant). `alle_tests.sh`
  FEHLER=0.
  - Lauf 1 (13.12., Seed 20261206, 45 Szenarien): 0 Abstürze, aber nach
    Szenario 15 nicht weiter: Doom kopierte die fehlende WAD 39 s lang von
    der SD nach /daten (Bild stand), die Test-Tipper
    (`ESP32OS_SPIEL_TIPPEN`) zählten ab dem Einschalten und waren vorbei –
    Doom lief bis zum Ende. Dazu 2 „ungeplante“ Neustarts: die Zeile
    „… liegt in … – Neustart“ schnitt der Reset am UART ab. Fix: WAD von
    der SD laden (Abweichungen), Tipper zählen ab Beginn der
    Spielschleife, 50 ms Pause vor dem Neustart ins Spielabbild.
  - Lauf 2 (13.12., gleicher Seed): 0 ungeplante Neustarts, Doom lädt die
    WAD in 70 ms; 76/81 Prüfpunkte. Befunde: (a) 9 „Hänger“ = die geplante
    Pause, während das Spiel vor dem Wechsel zurück das OS-Abbild prüft
    (~1,4 s) – Auswertung zählt nach „Wechsel … (Neustart)“ bis zum
    Boot-ROM nicht mehr (`extrem_auswertung.py`). (b) In allen vier
    Musik-Szenarien startete der Browser nicht (-30, kein Speicher): Pool
    des Waveshare 14848 KB (Guition 17920), neben Diensten, Musik (2,3 MB)
    und Dateimanager blieben ~9 MB, der Browser braucht 11,1 MB am Stück.
    Fix im Kern: grosse Programme (ab 4 MB Heap) starten notfalls mit dem
    grössten Heap, der passt (bis 1/3 kleiner), sofort, wenn nichts mehr
    aufzuräumen ist (Test `grosses_programm_startet_mit_kleinerem_heap`).
    (c) Browser „Speicher des Programms voll“ auf Wikipedia
    (Spezial:Suche, Heap 10,3 von 10,9 MB): eine Rust-Belegung im Faden
    des Browsers fand keinen Block – Absturzzeile nennt jetzt Grösse,
    freien Platz und grössten Block (`kern::letzte_volle_belegung`).
  - Lauf 3 (13.12., gleicher Seed, mit allen Fixes): 80/81 Prüfpunkte,
    0 Abstürze (auch kein Browser-„Speicher voll“ mehr), 0 ungeplante
    Neustarts, 0 Hänger; der Browser startet in den Musik-Szenarien mit
    7936–9728 KB Heap („kein Block für 10752 KB Heap – startet mit …“) und
    lädt die Seiten. RAM: intern min 194 KB, PSRAM min 1227 KB. Fehler:
    Prüfpunkt 52 – Startmenü → Rechner startete nicht.
  - Lauf 4 (Diagnose im Startmenü): derselbe Fehler, Log „Startmenü: zu,
    aktiv wurde Libimg“ 77 ms nach dem Öffnen. Ursache: die Bild-Demo
    braucht unter Last (Matrix läuft) Sekunden bis zu ihrem Fenster; ein
    neues Fenster wird beim Anlegen aktiv, und das Menü hielt das für einen
    Tipp daneben und schloss sich. Fix: Fenster, die erst nach dem Menü
    erscheinen, schliessen es nicht (Menü holt sich nach vorn); Test in
    `menue_start.rs` (ohne Fix: „Menü aktiv und offen“ scheitert, mit Fix
    grün). Sonst wie Lauf 3: 80/81, 0 Abstürze, 0 Neustarts, 0 Hänger.
  - Review-Subagent (Diff Kern/Desktop/Auswertung): keine blockierenden
    Befunde; behoben: Auswertung setzt die Neustart-Pause auch an der
    Bootloader-Zeile bzw. bei zurückspringender Zeit zurück (Guition ohne
    ROM-Zeile hätte sonst Hänger verdeckt; Guition-2-h-Lauf neu
    ausgewertet: unverändert „alles richtig“); Programmstart wartet vor dem
    Verkleinern/Ablehnen mindestens 150 ms (gerade geschlossenes Programm,
    M4); Belegungsdaten nur bei „Speicher voll“ abholen.
  - Folgefehler, durch `sprache.rs` gefunden: Ein Tipp auf den leeren
    Desktop schloss das Startmenü nie (der Desktop liegt auf Ebene −1 und
    wird nicht aktiv); bisher schloss es erst das nächste neue Fenster. Fix:
    das Menü wertet Maus-Druck ausserhalb seiner Fläche aus (Taskleiste
    ausgenommen, dort schaltet der Startknopf). Test in `menue_start.rs`
    (Tipp auf leeren Desktop → nur noch @icon/@taskbar; ohne Fix rot).
  - Lauf 6 (Menü-Fix, ohne Desktop-Fix; nach Prüfpunkt 69 abgebrochen, um
    den endgültigen Code zu prüfen): 69/69 Prüfpunkte richtig, auch 52;
    0 Abstürze, 0 Neustarts, 0 Hänger.
  - Lauf 7 (Menü- und Desktop-Fix; bei Prüfpunkt 53 abgebrochen):
    Prüfpunkt 52 wieder falsch – „aktiv wurde Libimg“ 78 ms nach dem
    Öffnen, diesmal ein Fenster, das schon 9 s offen war. Die Annahme
    „nur neue Fenster“ war zu eng; wer die Bild-Demo aktiviert, zeigt das
    Log nicht (sie selbst ruft keine Aktivierung auf). Fix, unabhängig vom
    Auslöser: ein Fokuswechsel schliesst das Menü nur, wenn in den letzten
    500 ms ein neuer Druck kam (Druck-Ereignis oder steigende Flanke des
    globalen Tastenzustands, also auch auf der Taskleiste); sonst holt sich
    das Menü einmal je Fenster wieder nach vorn (zweites Mal: zu, kein
    Hin und Her). Tests in `menue_start.rs`: Fenster wird ohne Tipp aktiv
    → Menü bleibt vorn (ohne Fix rot); Taskleisten-Eintrag antippen → Menü
    zu; neues Fenster, Desktop-Tipp, Rechner-Start wie oben.
    Offen (nur beobachtet, ohne Folgen): wer die Bild-Demo ohne Tipp
    aktiviert, ist nicht gefunden – weder sie noch Matrix noch die
    C-Laufzeit rufen 18.3 auf, der Kern aktiviert nur beim Anlegen, beim
    Druck und über Titelleiste/Taskleiste.

### Y. Bekannte Probleme beheben, beide Boards (Nutzer 12.12., nach X)

Quelle: „Known issues“ in `docs/release/v1.0.8.md` und `v1.0.9.md`. Jeder
Punkt gilt für Waveshare und Guition; Nachweis je Board (Test, Bildschirmfoto
oder Messwert). Reihenfolge nach Nutzen pro Aufwand.

- [x] **Y1 Browser: Speicherbudget für Bilder** – grosse Bilderseiten
  (20min.ch) enden mit „zu wenig Speicher“. Plan: Obergrenze für dekodierte
  Bilder (NetSurf-Bildcache mit Grenze und Hysterese), Bilder ausserhalb der
  Sicht verwerfen und bei Bedarf neu dekodieren, übergrosse Bilder beim
  Dekodieren verkleinern. Nachweis: 20min.ch lädt am Board vollständig,
  Bildschirmfoto, PSRAM-Verlauf.
  Umgesetzt (13.12.): (1) Bildcache-Kopie (`image_cache_esp32os.c`):
  Grenze 2 MB, Hysterese, LRU nach letztem Zeichnen, Neuversuch nach
  Verwerfen, echte Bitmapgrösse; (2) `<img loading="lazy">` erst nahe der
  Sicht holen (`c/spaet.c`, auch der Vorab-Abruf beim Einfügen ins DOM);
  (3) Bilder bei weniger als 2 MB freiem Heap auslassen statt den Browser
  zu sprengen; (4) **verlassene, noch ladende Seiten freigeben**
  (`hlcache.c`-Kopie, laufende Skript-Abrufe abbrechen, `script.c`) – die
  eigentliche Ursache bei 20min.ch; (5) Bilder, die in voller Grösse nicht
  passen, beim Dekodieren verkleinern (`kolibri::dekoder::verkleinert`,
  JPEG in der IDCT) statt sie wegzulassen.
  Nachweis PC: `bilder_grenze_verwirft_unsichtbare` (Spitze 1 Bitmap,
  6 verworfen), `bilder_spaet_laden` (a 1, b 0, c 2),
  `bilder_knapp_keine_bilder` (i686: keine Abrufe, Seite da),
  `ohne_js_rueckfall_zeit` (1 verlassene Seite freigegeben),
  `bild_verkleinert_dekodiert_bei_knappem_speicher` (Abweichung ≤ 1,04).
  Nachweis Board (Autopilot, 20min.ch, 270 s mit 50× Wischen hin und
  zurück): Waveshare – keine Fehlermeldung, Titelbild da (vorher rosa
  Platzhalter bzw. Fehler 2 nach 77 s), Heap 6,0 → 1,7 (nach Freigabe der
  verlassenen Seite) → 8,5 → 9,3 MB, Spitze 9,6 MB, PSRAM frei konstant
  2,85 MB (grösster Block 2,6 MB), 1 verlassene Seite freigegeben, Bilder
  1009 KB in 8 Bitmaps. Guition – gleich: keine Fehlermeldung, Titelbild
  da, Heap-Spitze 9,6 MB, 1 verlassene Seite freigegeben. Bei knappem
  Heap ausgelassene Bilder (je Board 18) bleiben leer; die Seite bleibt
  bedienbar. Siehe Abweichungen.
- [x] **Y2 Browser: HTML über 512 KB und JS-Speicher** – Grenze anheben, so
  weit der mit Y1 frei gewordene Speicher reicht; Seiten mit zu wenig
  JS-Speicher erneut prüfen. Nachweis: Wikipedia „RISC-V“ ohne Abschneiden
  (oder Messwert, warum nicht), PC-Test.
  *Zwischenstand 13.12. (noch nicht abgehakt):* HTML-Grenze nach freiem
  Heap (`c/abruf.c`: ab 512 KB nur bei mehr als 5,5 MB frei, höchstens
  4 MB), Speicherfehler einer JS-Seite → ohne JS neu laden
  (`ohne_js.c`, Hook in der `browser_window.c`-Kopie). PC-Tests
  `html_grenze_nach_heap_knapp/_genug` (i686) grün. Board Waveshare:
  20min.ch mit 4 MB Reserve ganz (835 KB), Wikipedia mit JS → Fehler 22 →
  ohne JS neu geladen (Läufe y2/ws2–ws5). **Messwert, warum Wikipedia
  „RISC-V“ nicht ganz geht:** am PC (i686, Heap wie am Board) braucht die
  Seite ohne JS 29,9 MB Heap-Spitze (`NS_JS=0 seite_ueber_proxy`), am Board
  hat der Browser 10,5 MB. Offen: am Board scheitert die Seite ohne JS
  manchmal bei ~324 KB mit Fehler 20 (Box-Aufbau, Speicher) statt gekürzt
  angezeigt zu werden (Lauf ws5; ws4 zeigte sie gekürzt an) – soll gekürzt
  angezeigt werden; Diagnose-Logs („HTML ganz/abgebrochen“, „Abrufe
  laufen“) in `abruf.c`/`flaeche_esp32os.c` bleiben bis dahin drin;
  Guition-Lauf fehlt.
  Nachweis (13.12.): der Fehler-20-Fall ist behoben – nach einem
  Speicherfehler scheiterte das Neuladen ohne JS, weil der NetSurf-Planer
  dafür Speicher brauchte (malloc schlug fehl, Guition hing bei „Loading
  738 KB“); jetzt läuft das Neuladen aus der Ereignisschleife
  (`ns_ohne_js_takt`, `c/ohne_js.c`, aufgerufen in `e_input`/`probe_input`).
  PC: `html_grenze_*` und 4 `ohne_js_*`-Tests grün. Board Guition (Lauf
  y2/gu2): Wikipedia „RISC-V“ mit JS → Speicherfehler → nach 2 s ohne JS neu
  geladen, HTML nach 520 KB (Reserve) bzw. 260 KB abgeschnitten und
  angezeigt; 20min.ch ohne-JS-Rückfall, angezeigt; kein Absturz, kein
  Hänger. Waveshare (Lauf y2/ws8): gleich (520/260 KB, 20min.ch 528 KB).
  Messwert, warum Wikipedia nicht ganz geht: ohne JS 29,9 MB Heap-Spitze
  (PC i686), am Board hat der Browser 10,5 MB. Siehe Abweichungen.

- [x] **Y3 Browser-CSS: abgerundete Ecken, Schatten, Übergänge, Grid** –
  `border-radius` und `box-shadow` in libcss und im Zeichnen, Übergänge
  springen sauber auf den Endzustand, `display: grid` mindestens als
  einfache Spalten-/Zeilenanordnung. Nachweis: Testseiten am PC
  (Erwartungsbilder) und am Board.
  Nachweis (13.12.): libcss kennt die Eigenschaften nicht; die
  CSS-Vorbereitung (`c/css_vorbereitung.c`) schreibt `border-radius`
  (auch Einzelecken) und `box-shadow` in Eigenschaften um, die NetSurf nie
  liest (column-*, page-break-*, orphans), `c/ecken.c` zeichnet daraus
  Schatten (vor dem Hintergrund) und runde Ecken (nach dem Rahmen, Ecken in
  der Hintergrundfarbe des Elternteils); `display: grid` wird Flex mit
  Umbruch, `grid-template-columns` (fr, feste Längen, `repeat(N)`,
  `repeat(auto-fill, minmax())`) wird zu Breiten-Regeln der Kinder;
  `transition` hat keine Wirkung, Werte springen auf den Endzustand.
  Dazu libdom-Fehler behoben: Klassenwechsel per JS (`className`) wurde nie
  angewandt (Klassen-Cache nur beim Anlegen des Attributs; Kopie von
  `core/element.c` in `build.rs`). PC: `y3_css_umgeschrieben` (CSS-Text),
  `y3_ecken_schatten_grid` (Seite 320×240: Ecken, Schatten, Grid-Spalten,
  Übergang per Inline-Stil, Klassenwechsel per Timer; Erwartungsbild
  `tests/erwartet/y3_css.png`). Board Guition (Lauf y2/gu2): Zähler im
  Protokoll, z. B. 20min.ch „border-radius 137, box-shadow 22, Grid-Spalten
  24“, MDN mit runder Suchleiste (Foto y1_5). Board Waveshare (Lauf
  y4/ws2, Firmware nach dem Review): Zähler bei Wikipedia „border-radius
  30, box-shadow 38, Grid-Spalten 12“, 20min.ch „133, 22, 24“, MDN „12, 0,
  15“; kein Absturz. Grenzen siehe Abweichungen.
- [x] **Y4 PDF-Betrachter** – eingebettete Schriften (TrueType/Type 1/CFF)
  statt Systemschrift, Grenze 4 MB anheben (Datei nicht ganz in den
  Speicher), CCITT-Fax-Bilder; JBIG2 und JPEG 2000 je nach Aufwand.
  Nachweis: Test-PDFs am PC und am Board.
  Umgesetzt (13.12.): `desktop/src/pdf_schrift.rs` liest TrueType
  (glyf/loca, cmap 0/4/6/12, zusammengesetzte Glyphen), CFF (Type-2-
  Charstrings, CID mit FDSelect/FDArray) und Type 1 (eexec, Flex, seac);
  `pdf.rs` zeichnet die Umrisse geglättet (4 Teil-Zeilen, Abdeckung
  waagrecht), Ersatz ist weiter die Systemschrift.
  `desktop/src/pdf_ccitt.rs`: CCITT Gruppe 3 (1D, 2D) und 4, EOL/EOFB,
  BlackIs1. Dateien über 4 MB (bzw. wenn der Heap nicht reicht) liest der
  Betrachter blockweise aus der Datei (`pdf::Quelle`, 16 Blöcke à 16 KB,
  Querverweis-Suche in Stücken); Grenze jetzt 2 GB.
  Nachweis PC: `eingebettete_schriften_als_umriss` (TrueType, TrueType
  zusammengesetzt, CFF, Type 1 mit Differences, Type0/CIDFontType2,
  Ersatz), `schrift_pdf_dejavu_und_fax` (echtes PDF aus matplotlib mit
  DejaVu Sans eingebettet, `werkzeuge/test_pdf_y4.py`: Umlaute, geglättete
  Überschrift, Faxbild), `ccitt::gruppe_3_und_4` (bitgenau gegen
  libtiff-Ausgabe, 2600×40) und `grenze_und_schwarz_ist_1`,
  `teil_lesen_wie_ganz` (gleiches Bild wie ganz gelesen, auch mit kaputtem
  Querverweis; bei 3-MB-Strom werden < 1/4 der Bytes gelesen),
  `pdfbetrachter` (Datei über 4 MB öffnet, Erwartungsbild
  `z1_pdf_gross.png`). JBIG2/JPEG 2000: siehe Abweichungen.
  Review (Sonnet) behoben: Komponenten-Budget für zusammengesetzte
  TrueType-Glyphen, kein verschachteltes seac (CFF/Type 1), `/Length2`-
  Überlauf, CCITT-Zeilen ohne Fortschritt begrenzt (Test
  `laeufe_der_laenge_null_begrenzt`), Teil-Lesen ohne Fenster über 1 MB
  bzw. über dem freien Heap, Querverweis-Tabelle in Blöcken, Stückgrenzen
  der Objektsuche.
  Nachweis Board Waveshare (Lauf y4/ws2, Entwicklungs-Build mit
  PDF-Testdaten, Autopilot): `schrift.pdf` geöffnet in 39 ms, Seite in
  182 ms, 250 Textstücke, Foto y1_6: DejaVu Sans eingebettet, Umlaute,
  kursiv/fett. `gross.pdf` (4122 KB, beim Start auf der SD erzeugt):
  „blockweise gelesen“, 3 Seiten, geöffnet in 70 ms, Seite 1 in 199 ms,
  Foto y1_7. Das Faxbild liegt unterhalb des sichtbaren Bereichs (nicht im
  Foto; Dekoder am PC bitgenau geprüft, gleicher Code).
- [x] **Y5 Guition: WLAN-Update und Rollback** – wird mit X3 erledigt; danach
  den Eintrag in den Known issues streichen.
  Nachweis (13.12.): X3 erledigt (zwei OS-Plätze, WLAN-Update mit SHA-256
  und Rollback, mit lokalem Prüfserver getestet). README „Known
  limitations“: Eintrag „keine Updates über WLAN“ ersetzt durch „1.0.9 noch
  ohne, im Quellcode vorhanden, kommt mit dem nächsten Release (einmal per
  USB flashen)“. Die Release-Texte 1.0.8/1.0.9 bleiben als Stand jener
  Versionen; im nächsten Release-Text entfällt der Punkt (Release nur mit
  OK des Nutzers).
- [entschieden] **Y6 WLAN-Passwörter unverschlüsselt im Flash** – echte Abhilfe
  (Flash- oder NVS-Verschlüsselung) brennt eFuses, nicht umkehrbar: nur mit
  ausdrücklichem OK des Nutzers. Nutzer 12.12.: „Nein, nichts brennen“ –
  keine eFuses; Punkt bleibt mit dieser Begründung offen, Hinweis bleibt im
  Release-Text.
  25.12.: entschieden (Nutzer 12.12.: nein), nichts mehr zu tun.
- [x] **Y7 Gemeinsamer Adressraum** – Programme mit PMP-Bereichen des P4
  voneinander und vom Kern abgrenzen (grosser Eingriff in die Kernschicht);
  zuerst Machbarkeit und Kosten messen, dann entscheiden.
  Nachweis (13.12., Messung): ESP-IDF 5.5.5 setzt in
  `esp_hw_support/port/esp32p4/cpu_region_protect.c` alle 16 PMP-Einträge
  (0–15) und sperrt jeden mit dem L-Bit (`NONE/R/RW/RX/RWX = PMP_L | …`);
  gesperrte Einträge bleiben bis zum Reset fest, nicht gesperrte gelten im
  Maschinenmodus nicht. Alle Programme laufen als Fäden im Maschinenmodus
  und rufen den Kern direkt auf (gezählt: 1497 Aufrufe `kern::`/`sys::` in
  `desktop`, 164 in `kolibri`, 49 in `netsurf/src`). ESP-TEE, der einzige
  Weg von ESP-IDF zu Programmen im Benutzermodus, unterstützt nur
  ESP32-C6/H2/C5 (`esp_tee/CMakeLists.txt`), nicht den P4. Kosten einer
  Abgrenzung: Speicherschutz von ESP-IDF ersetzen, FreeRTOS-Port für Fäden
  im Benutzermodus (Kontextwechsel mit PMP je Faden), Aufrufschicht über
  `ecall` für ~1700 Aufrufstellen samt Daten, die heute als Rust-Objekte
  über die Grenze gehen. **Entscheidung: nicht umgesetzt** – siehe
  Abweichungen.
- [entschieden] **Y8 Hardwaregrenzen** – kein Akku-Messchip (nur optional über einen
  Spannungsteiler, vorhanden), keine Kamera (kein Modul am Board, Z2), C6
  behält die Werksfirmware (C6 nie flashen). Ohne neue Hardware bzw. ohne OK
  nicht behebbar – im Release-Text bleibt der Hinweis.
  25.12.: Grenzen der Boards, keine Arbeit offen.
- [x] **Y10 Bildschirm um 180° drehen** (Nutzer 12.12.) – Schalter in den
  Einstellungen (Anzeige), gespeichert, gilt ab sofort und nach dem
  Neustart, auch in Doom/Quake und für Bildschirmfotos. Die Ausgabe kennt
  die Drehung schon (`rahmen.gedreht()`, PPA 90°/270°, Touch über
  `panel_to_raster(…, flip, …)`); fehlt: Einstellung, Speichern, Guition-Weg
  (`drehen_skaliert`), Touch-Test. Nachweis je Board: Bildschirmfoto gedreht,
  Touch per Autopilot trifft nach dem Drehen das richtige Feld.
  Umgesetzt (13.12.): Schalter „Bildschirm um 180 Grad drehen“ unter
  Einstellungen → Anzeige (`einstellungen.rs`, gespeichert als
  `rotate_180`), Desktop meldet die Drehung an die Firmware
  (`Spiel::gedreht`), die sie in NVS `gedreht` für Doom/Quake ablegt;
  Bildschirmfotos tragen die Drehung im Kopf. Autopilot-Befehl
  `!panel x y` tippt an einer Panel-Stelle (wie ein Finger, durch
  `panel_to_raster` mit Drehung).
  Nachweis PC: `einstellungen` (an/aus/an, nach Neustart geladen,
  Erwartungsbild `p3_anzeige.png`), `gedreht_trifft_gegenueberliegenden_punkt`
  (beide Panels, Ecken).
  Nachweis Waveshare (Autopilot): Drehung aus → an (Foto-Kopf „gedreht 1“),
  Panel-Tipp (569, 82) → Raster (41, 75) = Zurück-Taste (Foto 2:
  Einstellungsübersicht), Panel-Tipp (491, 120) → Raster (60, 114) = Kachel
  „Display“ (Foto 3), Doom gestartet und gedreht (Foto-Kopf 1), Home zurück
  in den Desktop, Drehung nach dem Neustart noch an, per Panel-Tipps
  (491, 120) und (203, 470) → (235, 258) wieder aus (Foto-Kopf 0).
  Nachweis Guition: dieselbe Folge mit den Panel-Stellen des 480×800-Panels
  ((370, 51) → (40, 75), (321, 75) → (60, 114), (141, 294) → (235, 258)),
  Fotos 1–4 richtig; Doom zeigte „Spieldaten fehlen“ (die SD-Karte steckt
  im Waveshare) – siehe Abweichungen.
  Nachweis alle Spiele (14.12., Nutzer: „180 Grad mit Doom, Quake,
  Würfelwelt und Pudding-Panik“), Waveshare, Lauf y10s/ws5: Ausgangszustand
  per neuem Autopilot-Befehl `!drehen 0`, per Touch an (Foto-Kopf 1), dann
  nacheinander Pudding-Panik (55 FPS, verlassen über „Zum Desktop“),
  Würfelwelt (28 FPS), Doom (35 FPS) und Quake (26 FPS) – jedes Spiel mit
  Foto-Kopf „gedreht 1“ und richtigem Bild, jedes kehrt in den Desktop
  zurück (Wiederaufsetzpunkte 35100/55100/75100/95100 ms), danach per
  Panel-Tipps wieder aus (Foto-Kopf 0). Kein Absturz. Belege:
  `docs/nachweise/v11/y10_spiele_gedreht.png`, `…_log.txt`, `…_ablauf.txt`.
- [x] **Y9 Lizenz der Binärabbilder** (GPL-2.0 mit Apache-2.0) – Rechtsfrage,
  keine Code-Aufgabe; Entscheidung beim Nutzer. Bleibt im Release-Text.
  Erledigt durch Entscheidung (Nutzer 23.11. und 14.12.: veröffentlichen).
  Geprüft 14.12.: NetSurf ist GPL-2.0 *only* (nur OpenSSL-Ausnahme,
  `netsurf/COPYING`), ESP-IDF Apache-2.0 – eine Ausnahme für ESP-IDF
  kann nur der Rechteinhaber geben, eine Code-Änderung löst das nicht
  (ohne NetSurf kein Browser). Release v1.1 wie bisher: ehrlicher Hinweis
  unter „Known issues“, Quellcode am Tag, `THIRD_PARTY_NOTICES.md`,
  Angebot des vollständigen Quellcodes samt Patches.

### Z. Freie Verbesserungen (Nutzer 18.12.: „du kannst frei das OS verbessern, füge ein paar coole Sachen hinzu“)

- [x] **Z1 Malen** – Mal-App für den Finger: acht Farben, drei
  Strichstärken, Radierer, Rückgängig (vier Schritte), neue Leinwand,
  Speichern als PNG unter `/sd0/1/Zeichnungen` (ohne SD `/rd/1/…`).
  Dafür neu im Kern: `sys::zeichenflaeche_setzen` – ein Fenster meldet eine
  Fläche an, auf der ein Finger sofort mit gedrückter Taste zieht (sonst
  würde die Bewegung in den ersten 300 ms als Wischen/Scrollen erkannt).
  Desktop-Symbol (Palette, Symbol 59).
  Startmenü: Das Hauptmenü hätte am Board damit 16 Einträge (6. Zeile bis
  an den oberen Rand, `browser_menue` schlug fehl). Neu: höchstens 15
  (`MENUE_MAX`), Programme mit Desktop-Symbol, die nicht mehr passen,
  stehen vorne in „Mehr Programme“ (`hauptmenue_programme`, Test
  `hauptmenue_hoechstens_15`) – am Board Malen.
  Nachweis PC: `tests/malen.rs` (Rot antippen, Strich per Finger, Farbe
  im Bildschirmfoto, Speichern, PNG zurückgelesen mit Strich),
  Einheitstests `strich_und_rueckgaengig`, `rand_und_png`.
  Nachweis Waveshare (18.12., Autopilot durch die Gestenerkennung): Rot,
  Blau, Stärke „Dick“, Gelb gewählt, drei Striche gemalt (Foto
  `docs/nachweise/z/z1_malen_waveshare.png`), gespeichert als
  `/sd0/1/Zeichnungen/Zeichnung_….png` (Log `LISTE`), kein Absturz.
- [x] **Z1b Malen: Füllen (Farbeimer)** – Knopf „Füllen“: Tippen füllt
  die zusammenhängende Fläche gleicher Farbe (Zeilen-Flutfüllung ohne
  Rekursion), Rückgängig wie beim Strich. Leiste dafür schmaler
  (Farbfelder 28 px, Knöpfe 57 px).
  Nachweis PC: `tests/malen.rs` (Blau, Füllen, Fläche blau, roter Strich
  bleibt, gespeicherte PNG mit gefüllter Fläche, Bild
  `malen_fuellen.png`), Einheitstest `fuellen_bleibt_in_der_flaeche`.
  Board: noch nicht (kein Board angesteckt), siehe Abweichungen.
- [x] **Z2 Zahlenschieber** – eigenes Schiebe-Puzzle 4 × 4 (Mechanik wie
  2048, eigener Name und eigene Farben): Wischen oder Pfeiltasten, ein Zug
  je Wisch, Punkte, Rekord in den Einstellungen (`best_number_slide`, nur
  bei Spielende, neuem Spiel und Schliessen geschrieben – schont den
  Flash). Startmenü → Spiele.
  Nachweis PC: `tests/zahlenschieber.rs` (8 Wische per Finger → 8 Züge),
  Einheitstests `verschmelzen`, `richtungen_und_ende`,
  `neue_steine_nur_2_und_4`.
  Nachweis Waveshare (18.12.): 8 Wische (links, rechts, hoch, runter) → 8
  Züge, Punkte 20 (Log `docs/nachweise/z/z_board_log.txt`, Foto
  `z2_zahlenschieber_waveshare.png`). Guition nicht geprüft (nicht
  angesteckt), siehe Abweichungen.

- **Review Z (18.12., Subagent, nur Diff):** behoben – (1) Malen: Loslassen
  über der Taskleiste kommt nie an (dort gehört die Maus nur ihr), der
  nächste Finger hätte eine Linie vom alten Ende gezogen → ein neuer Druck
  beendet den alten Strich, Maske ohne „nur über dem Fenster“; Test in
  `tests/malen.rs` (Strich über den Rand, keine Verbindungslinie).
  (2) Speicherspitze beim Speichern nach vier Rückgängig-Ständen ~3,3 MB →
  Heap 4 MB. (3) `tests/fenster_board.rs` (32 Bit, Board-Ablauf) sucht den
  Menü-Ordner jetzt selbst wie `stabil.rs`. Füllen ohne Änderung gibt den
  Rückgängig-Platz zurück.
- [x] **Z3 Minenfeld** – eigenes Minensuch-Spiel 14 × 8, 18 Minen:
  Tippen deckt auf (erster Tipp immer sicher, leere Flächen öffnen sich),
  Halten setzt eine Fahne, Schalter „Tippen: Fahne“ für den Finger, Zeit
  und verbleibende Minen, Startmenü → Spiele (Symbol 14).
  Nachweis PC: `tests/minenfeld.rs` (erster Tipp öffnet 12 Felder, Fahne
  per Halten und per Schalter, Fahnen decken nichts auf, Zeit läuft, Bild
  `minenfeld.png`), Einheitstests `erster_tipp_sicher_und_flaeche_oeffnet`
  (49 Saaten), `fahne_schuetzt_mine_verliert_alles_offen_gewinnt`,
  `feld_lage`. Board: noch nicht, siehe Abweichungen.
- [x] **Z4 Sudoku** – 9 × 9, drei Stufen (Leicht 38, Mittel 31, Schwer
  ~25 Vorgaben). Jedes Rätsel wird neu erzeugt (volles Feld zufällig, dann
  Felder leeren, solange die Lösung eindeutig bleibt – Prüfung mit
  Rückverfolgung, Feld mit den wenigsten Möglichkeiten zuerst). Feld
  antippen, Ziffer im Zahlenblock (gross), Löschen, Hinweis, Stufe, Neues
  Spiel; Tasten 1–9, 0/Rücktaste, Pfeile. Widersprüche rot, gleiche Ziffern
  und Zeile/Spalte/Block hell markiert, Zeit. Startmenü → Spiele (Symbol 25).
  Nachweis PC: `tests/sudoku.rs` (leeres Feld im Bildschirmfoto gesucht und
  angetippt, Ziffer 5, Löschen, Hinweis ohne Widerspruch, Vorgabe bleibt,
  Tasten 0 und 7, Stufe → Mittel mit neuem Rätsel, Bild `sudoku.png`),
  Einheitstests `raetsel_eindeutig_und_loesung_gueltig` (4 Saaten, alle
  Stufen, genau eine Lösung), `eintragen_konflikt_und_loesen`,
  `auswahl_und_lage`. Board: noch nicht, siehe Abweichungen.
- [x] **Z5 Vier in einer Reihe** – 7 × 6 gegen den Computer (eigene
  Umsetzung der bekannten Spielidee): Spalte antippen oder Taste 1–7, der
  Computer antwortet nach einer kurzen Pause (Alpha-Beta-Suche, Tiefe 2/4/6
  je Stufe, Mitte zuerst). Siegreihe markiert, Zähler Du/Computer, wer
  beginnt, wechselt mit jedem Spiel. Startmenü → Spiele (Symbol 13).
  Nachweis PC: `tests/vier.rs` (Spalten per Finger, Computer antwortet,
  volle Spalte – im Bild geprüft – nimmt nichts, Spiel bis zum Ende, Zähler, Stufe → Schwer
  mit Computer-Beginn, Bild `vier.png`), Einheitstests
  `viererreihen_und_sieg` (69 Reihen, schräg), `computer_gewinnt_und_blockt`
  (alle Tiefen), `ganzes_spiel_endet`. Board: noch nicht, siehe Abweichungen.
- [x] **Z6 Uhr: Stoppuhr** – vierter Reiter „Stoppuhr“: Zehntelsekunden
  (Anzeige ×4), Start/Stopp/Weiter, Runde (läuft) bzw. Zurück
  (angehalten), die letzten acht Runden mit Rundenzeit. Die Reiter sind
  dafür schmaler (92 px, Beschriftung einfach gross).
  Nachweis PC: `tests/uhr.rs` erweitert (Reiter per Finger, Start, Runde,
  Stopp – Zeit steht 0,7 s still, Zurück auf 00:00.0, Bild
  `z6_stoppuhr.png`), Einheitstest `stoppuhr_runden_und_pause`.
- [x] **Z7 Schlange** – eigenes Schlangenspiel 24 × 12: Äpfel machen die
  Schlange länger und schneller (170 → 75 ms je Schritt), Rand oder eigener
  Körper beenden das Spiel. Steuerung per Wisch, Tipp neben den Kopf
  (biegt zur Seite ab, auf der getippt wurde) oder Pfeiltasten, bis zu zwei
  Abbiegungen vorgemerkt; Pause (Knopf/Leertaste), Rekord in den
  Einstellungen (`best_snake`, nur bei Verbesserung geschrieben).
  Neu gezeichnet werden je Schritt nur die geänderten Felder. Startmenü →
  Spiele (Symbol 32).
  Nachweis PC: `tests/schlange.rs` (Tipp startet, Wisch nach oben lenkt,
  Tipp links neben den Kopf biegt ab, Pause hält den Kopf 0,6 s an,
  Weiter, linker Rand → vorbei, Neues Spiel,
  Bild `schlange.png`), Einheitstests `laufen_fressen_wachsen`,
  `wand_und_eigener_koerper` (Schwanzfeld erlaubt), `tippen_und_wuensche`.
  Board: noch nicht, siehe Abweichungen.
- [x] **Z8 Paare** – Gedächtnisspiel mit 24 Karten (12 Paare), Bilder
  aus den Systemsymbolen (48 px, jedes Spiel zwölf aus zwanzig): zwei
  Karten antippen, gleiche bleiben offen (grüner Rand), falsche drehen sich
  nach 0,9 s um oder sofort beim nächsten Tipp. Züge, Paare, Zeit,
  Bestwert (wenigste Züge, `best_pairs`). Startmenü → Spiele (Symbol 68).
  Der Ordner „Spiele“ hat damit 10 Einträge (Test `spieleordner_passt`:
  höchstens 15).
  Nachweis PC: `tests/paare.rs` (Karte 0 und nacheinander andere per
  Finger, falsche Paare decken sich selbst zu, bis das erste Paar gefunden
  ist; Neues Spiel; Bild `paare.png`), Einheitstests
  `je_motiv_zwei_karten`, `paar_falsch_und_gewonnen` (ganzes Spiel in 13
  Zügen), `lage`. Board: noch nicht, siehe Abweichungen.
  Grösse mit Z1–Z8 (Bau 18.12., beide Exit 0): Waveshare 5 983 504 Byte
  (96,1 % von 6 225 920), Guition 5 986 432 Byte (98,2 % des Update-Slots
  0x5D0000, ~108 KB frei) – keine weiteren grossen Programme ohne vorher
  Platz zu sparen.

- **Review Z4–Z8 (18.12., Subagent, nur Diff):** keine harten Fehler;
  behoben – (1) Vier: die 69 Viererreihen werden beim Übersetzen berechnet,
  die Wurzel der Suche bricht schlechtere Züge ab dem besten bisherigen ab;
  gemessen am PC längster Zug „Schwer“ ~10 ms (Board ~20–40-mal langsamer,
  also unter 0,5 s; Test `rechenzeit_schwer`). Sudoku „Schwer“ ~3 ms je
  Rätsel am PC (Test `erzeugungszeit`). (2) Schlange: ein Wisch lenkt nur
  einmal (schräge Wische merkten sonst eine zweite Abbiegung vor), Halten
  zählt wie Tippen (auch bei Vier). (3) Tests schärfer: `tests/vier.rs`
  prüft die volle Spalte im Bildschirmfoto und dass ein weiterer Tipp nichts
  ändert; `tests/schlange.rs` prüft den Tipp neben den Kopf (biegt nach
  links ab, linker Rand → vorbei).
  Dazu aus dem vollen Testlauf: `leck_system` meldete Paare (je neues
  Motiv eine 48-px-Kopie im gemeinsamen Symbol-Zwischenspeicher des
  System-Heaps, bis ~180 KB) → Paare entpackt seine Bilder mit
  `shell::symbol_eigen` nur im eigenen Heap.
  Nicht per Touch getestet (nur Einheitstests): Sieg und Bestwert bei Paare,
  Sudoku-Sieg per Finger, Rekord der Schlange. **Nachgeholt 18.12.:** mit
  fester Saat (`SAAT`, nur Tests) – `tests/paare_gewinnen.rs` (12 Paare per
  Finger, „Gewonnen“, `best_pairs=12` gespeichert), `tests/sudoku_loesen.rs`
  (alle 43 freien Felder per Finger, „Geloest“, Zeit steht still),
  `tests/schlange_rekord.rs` (Tipp in der Spalte des Apfels lenkt hin,
  Apfel gefressen, Wand → `best_snake=1` gespeichert); je 3 × grün.
- [x] **Z9 Platz im Flash: Stapelspuren ohne Namensauflösung** – Die
  Firmware enthielt ~170 KB Code der Standardbibliothek, der Stapelspuren in
  Funktionsnamen auflöst (gimli, addr2line, Entpacker; Messung mit
  `riscv32-esp-elf-nm`). Am Board findet er nichts (Debug-Infos liegen nicht
  im Flash), Panikmeldungen laufen über den eigenen Hook (nur Text). In
  `esp32/firmware/.cargo/config.toml`: `build-std-features =
  ["panic-unwind", "backtrace-trace-only"]` – Abwickeln (Programme fangen
  ihre Panik) bleibt gleich.
  Nachweis: Bau beider Boards Exit 0; Guition 5 986 432 → 5 818 752 Byte
  (−167 680; 95,5 % des Update-Slots, ~276 KB frei), Waveshare 5 983 504 →
  5 815 520 Byte (93,4 %); Auflösungscode danach 2 102 Byte.
  Board-Start und Absturz geprüft (siehe Z10).
- [x] **Z10 Board-Test Z1b, Z3–Z9 auf beiden Boards (18.12. abends)** –
  Autopilot durch die Gestenerkennung (`docs/nachweise/z/z4_z9_ablauf1.txt`,
  `…ablauf2.txt`), Waveshare (COM3) und Guition (COM6), Firmware mit Z9.
  Ergebnisse (Logs `z4_z9_ws_log.txt`, `z4_z9_gu_log.txt`, Fotos
  `z_*_waveshare.png` / `z_*_guition.png`): Startmenü 15 Einträge, Malen
  unter „More programs“; Sudoku – Feld wählen, falsche Ziffer (2
  Konflikte, rot), Hinweis (0 Konflikte), Stufe Mittel: neues Rätsel in
  ~0,3 s; Vier – vier Züge, Computer antwortet in ~0,25 s (Mittel) bzw.
  ~0,3 s (Schwer, erster Zug); Schlange – Start, Wisch nach oben, Tipp
  links, linker Rand → vorbei; Paare – vier Züge, falsche Paare drehen
  sich um; Minenfeld – erster Tipp öffnet 9 bzw. 36 Felder, zwei Fahnen per
  Halten; Malen – Blau, Füllen (129 930 Pixel); Stoppuhr – Start, Runde
  (00:02.5), Stopp bei 00:04.5; Z9 – `absturz_test` meldet „Store access
  fault“, das Fenster „Program crashed“ erscheint, Rechner startet danach
  normal (beide Boards). Kein Neustart, kein Hänger ausser den bekannten
  „HÄNGT bei Bild“-Meldungen während der Foto-Übertragung.
  Erste Runde: Sudoku lief nicht, weil mein Ablauf das Startmenü offen
  liess (Taps landeten im Menü und öffneten Einstellungen → Datum/Zeit,
  nichts gespeichert); zweite Runde ohne Menü, siehe oben. Danach wieder
  normale Firmware auf beiden Boards.
- [x] **Z11 Solitär (Klondike, eine Karte ziehen)** (`src/solitaer.rs`) –
  sieben Spalten, Stapel/Ablage, vier Zielstapel; Karte antippen wählt
  (gelber Rahmen), Ziel antippen legt; zweimal dieselbe Karte = selbst
  ablegen (Zielstapel zuerst); Zurück (bis 300 Züge), Abräumen am Schluss,
  Bestzeit (`best_solitaire`). Startmenü → Spiele (Symbol Spielkarten;
  Paare bekommt das Kachel-Symbol).
  Nachweis: 7 Einheitstests (Regeln, Umdrehen, Stapel/Ablage, Tippen,
  Abräumen bis Sieg, Treffer/Lage, Textlänge) und Touch-Test
  `tests/solitaer.rs` mit fester Saat (ziehen/zurück, Wahl mit gelbem
  Rahmen im Foto, Zug Spalte→Spalte deckt die Karte darunter auf, Ass
  zweimal → Zielstapel, Abwählen, Stapel durch und Ablage umdrehen, Neues
  Spiel) 3 × grün; Review (Subagent) ohne Fehler, zwei Kleinigkeiten
  behoben. Board (18.12.): beide Boards per Autopilot
  (`docs/nachweise/z/z11_*`) – ziehen, zurück, wählen, selbst ablegen
  (Waveshare: eine Karte auf Spalte 5), Neues Spiel; Grösse Waveshare
  5 841 584 Byte (93,8 %), Guition 5 844 688 Byte (95,9 % des Update-Slots,
  +26 KB).
- [x] **Z12 Umrechner** (`src/umrechner.rs`) – Länge, Masse, Temperatur,
  Volumen (US), Fläche, Geschwindigkeit, Daten (kB und KiB), Zeit; Wert
  über ein grosses Tastenfeld (2 × 7 Tasten), Einheit antippen schaltet
  weiter, „Tauschen“ dreht die Richtung, Hinweis „1 m = 3,28084 ft“
  (sechs gültige Stellen), sehr kleine Werte mit Exponent. Startmenü →
  „Mehr Programme“ (Symbol Messgerät). Nachweis: 6 Einheitstests
  (Faktoren und Hin-/Rückweg aller Einheitenpaare, Eingabe, Tauschen,
  kleine Werte, Textlänge, Lage im Fenster) und Touch-Test
  `tests/umrechner.rs` (27 Tipps, nach jedem Tipp Stand gleich dem Modell;
  Foto `tests/erwartet/umrechner.png`); Review (Subagent): kleine
  Ergebnisse verloren gültige Stellen → Exponent ab unter 0,0001, Minus der
  Tastatur ergänzt. Board (19.12.): beide Boards per Autopilot
  (`docs/nachweise/z/z12_*`) – 100 m in ft, Temperatur, Tauschen, Daten,
  Einheit zweimal weiter; Log gleich dem PC. Grösse Waveshare
  5 850 768 Byte (94,0 %), Guition 5 854 000 Byte (96,05 % des
  Update-Slots, +9 KB). Nebenbei: 15 Erwartungsbilder (Desktop, Menü,
  Update-Dialog) waren seit Z1/v1.2 veraltet (Symbol „Malen“, Version) und
  sind jetzt erneuert.
- [x] **Z13 Solitär: Zurück beim Abräumen** – war am Schluss alles offen,
  legte das selbsttätige Abräumen eine mit „Zurück“ genommene Karte sofort
  wieder ab (Zurück wirkte nicht). Jetzt ruht das Abräumen nach „Zurück“
  bis zum nächsten eigenen Zug. Nachweis: Einheitstest
  `zurueck_beim_abraeumen` (zweimal zurück bleibt stehen, eigener Zug
  setzt das Abräumen bis zum Sieg fort), alle 8 Solitär-Tests grün;
  Touch-Test `tests/solitaer_abraeumen.rs` (Testschalter `FAST_GELOEST`:
  erstes Spiel fast gelöst) – räumt selbst ab, Tipp auf „Zurück“, 1,5 s
  bleibt der Stand stehen, oberste Karte zweimal antippen, Abräumen bis
  „Gewonnen“ – 3 × grün; Gegenprobe ohne den Fix schlägt fehl
  („Zi 6/6/5/5“ lief weiter).
- [x] **Z14 Umrechner merkt sich die Auswahl** – beim Schliessen (Kreuz)
  Bereich und Einheiten aller Bereiche in `esp32os.ini` (`converter=`,
  nur bei Änderung), der nächste Start beginnt damit; der Wert selbst
  bleibt 1. Ungültige Einträge fallen auf die Vorgabe zurück. Nachweis:
  Einheitstest `auswahl_speichern_und_laden` (Hin und zurück, kaputte
  Texte), Touch-Test `tests/umrechner.rs` erweitert (Kreuz → ini enthält
  die Auswahl → neuer Start zeigt sie) 3 × grün. Board (19.12., Guition):
  Temperatur, Tauschen, Kreuz, neu starten, Taste 5 → „2 15 °F =
  -9,4444444444 °C“ (`docs/nachweise/z/z14_*`).
- [x] **Z15 Befunde aus dem Review der Spiele (19.12.)** – Review
  (Subagent, nur gelesen) von Malen, Zahlenschieber, Minenfeld, Sudoku,
  Vier, Schlange, Paare und Stoppuhr: keine Abstürze, keine Regelfehler.
  Behoben: (1) Malen – Füllen auf eine Fläche, die schon die Stiftfarbe
  hat, kostete bei voller Liste den ältesten Rückgängig-Schritt; jetzt
  merkt nur ein wirkendes Füllen (`Leinwand::ausfuellen`). (2) Stoppuhr –
  ab Runde 100 stiess der Text an die nächste Spalte; höchstens 99 Runden.
  Nicht geändert: der Board-Logtext beim Speicherfehler in Malen kann über
  64 Byte gehen (nur Test-/Logtext gekürzt, die Meldung an den Nutzer ist
  vollständig). Nachweis: Einheitstests
  `wirkungsloses_fuellen_kostet_keinen_schritt`,
  `stoppuhr_runden_und_pause` (99 Runden) grün; Touch-Test
  `tests/malen.rs` erweitert (nochmals in die gefüllte Fläche → „gefüllt
  0“, „Zurück“ nimmt das Füllen zurück, Fläche wieder weiss) 3 × grün.
- [x] **Z16 Befunde aus dem Review der Alltagsprogramme (19.12.)** – Review
  (Subagent, nur gelesen) von Notizen, Rechner, Kalender, Uhr, Wetter:
  keine Abstürze. Behoben: Rechner – Rundungsrest bei + und − ist 0
  (0,3−0,1−0,2 zeigte −2,775558e-17), „0 ± 5“ zeigt −5 statt −05, ± nach
  einer Rechenart beginnt eine negative Zahl (5 + ± 3 = 2), nach „%“
  beginnt die nächste Ziffer eine neue Zahl, „%“ zweimal oder ohne Zahl
  wirkt nicht. Notizen – Datei ohne gültiges UTF-8 (z. B. Windows-1252)
  nur lesen statt beim Speichern mit Ersatzzeichen zu überschreiben;
  CRLF-Dateien behalten ihre Zeilenenden; Kreuz mit Ungespeichertem warnt
  erst (zweites Kreuz schliesst; die Tastatur geht dabei zu, sonst verdeckte
  sie die Warnung – Foto `z16_notizen_kreuz.png`); Antippen des Textes hebt die Warnung
  auf; Sondertasten (hoch/runter, Pos1/Ende, Entf) fügen keine Zeichen
  mehr ein; 64-KB-Grenze beim Tippen in Byte; Statuszeile passt ins Feld.
  Wetter – `null` in der Vorhersage lässt nur diesen Tag weg (vorher
  rutschten die folgenden Tage auf falsche Werte). Uhr – angehaltener
  Timer behält beim Verstellen den Rest (03:20 +1 min → 04:20); Wecker
  klingelt nicht, wenn man ihn über die laufende Minute stellt.
  Geprüft und nicht geändert (Befund trifft nicht zu): leere Ortssuche
  (der Eingabedialog nimmt leere Eingaben gar nicht an – jetzt im
  Touch-Test belegt), doppeltes Klingeln beim Zurückstellen der Uhr im
  Herbst (die lokale Minute wiederholt sich, `WECKER_MINUTE` verhindert
  das zweite Klingeln). Nicht geändert: Wecker in der beim Vorstellen im
  Frühjahr übersprungenen Stunde klingelt an diesem Tag nicht; Leerzeile
  bei genau 51 Zeichen vor einem Zeilenumbruch (nur Anzeige); mehrere
  Pfeiltasten in einem Tastenpuffer des Kalenders zählen einmal.
  Nachweis: Einheitstests `randfaelle_aus_dem_review` (Rechner),
  `kodierung_und_zeilenenden` (Notizen), `json_und_open_meteo` (null),
  `timer_stellen_und_anzeigen` grün; Touch-Tests je 3 × grün: Rechner
  (4 Randfälle getippt), Notizen (Windows-Datei bleibt unverändert,
  CRLF-Datei gespeichert als „eins\r\nzwei\r\ndrei“, Kreuz zweimal),
  Wetter (leere Eingabe: Dialog bleibt, keine Anfrage), Uhr (angehalten
  +1 min, Wecker 07:00→07:06 bei 07:05 ohne Klingeln; Gegenprobe ohne
  den Fix: „klingelt beim Stellen auf 07:05“).
- [x] **Z17 Befunde aus dem Review der Systemprogramme (19.12.)** – Review
  (Subagent, nur gelesen) von Dateimanager, Musik, Bildbetrachter,
  Einstellungen, Taskmanager, App-Store, konfig: kein Datenverlust an
  Nutzerdateien (Quelle bleibt bei Fehlern, nichts wird überschrieben).
  Behoben: Dateimanager – schlägt Kopieren/Verschieben fehl (Speicher
  voll, Lesefehler), wird das angefangene Ziel entfernt (vorher blieb eine
  abgeschnittene „(Kopie)“ oder ein halber Ordner stehen); Herkunftsliste
  des Papierkorbs wird ganz gelesen (vorher höchstens 64 KB – bei vielen
  Einträgen ging die Herkunft der übrigen verloren); lässt sie sich nicht
  schreiben, kommt die Datei an ihren Ort zurück. Bildbetrachter – „1:1“
  wirkt auch bei kleinen Bildern (Fit vergrössert sie), Wischen blättert,
  solange das Bild in den Bereich passt. App-Store – kann die Auswahl nicht
  gespeichert werden, meldet er das statt „installiert/entfernt“.
  Einstellungen – Texte enden am Fensterrand (lange Fehlertexte beim
  Update), Kachel „Weather“ statt „Weather place“ (ragte 3 px hinaus).
  Musik/Dateimanager – zwei fest deutsche Meldungen übersetzt.
  Nicht geändert: Herkunftsliste und Hintergrundbild werden nicht atomar
  geschrieben (Stromausfall genau beim Schreiben; kein Umbenennen über
  eine bestehende Datei im Dateisystem); Wetter-Ort aus drei Schlüsseln
  (Ausfall zwischen zwei Schreibvorgängen); Taskmanager kann ein Programm
  beim Schreiben beenden (bewusst: Nutzer will es beenden).
  Nachweis: Touch-Test `tests/dateimanager.rs` erweitert (Ordner mit
  gesperrter zweiter Datei kopieren → kein Ziel, Quelle heil; ohne Sperre
  vollständig unter dem freien Namen; Gegenprobe ohne den Fix: „halbe
  Kopie entfernt“ schlägt fehl), `tests/papierkorb_herkunft.rs` (1500
  Einträge ~110 KB erhalten, Herkunft schreibgeschützt → Datei zurück),
  `tests/bildbetrachter.rs` (kleines PNG: „1:1“ → 100 %, Wischen
  blättert), `tests/appstore.rs` (Einstellungen nicht schreibbar →
  „not saved“), je 3 × grün.
- [x] **Z18 Befunde aus dem Review der Desktop-Kernteile (19.12.)** –
  Review (Subagent, nur gelesen) von shell, tastatur, gesten, notify, wlan,
  ersteinrichtung, taskmanager, lib: Gesten, Tastatur, WLAN, Task-Manager
  ohne Befund. Behoben: Ersteinrichtung – der Uhr-Schritt zeigte die beim
  Start gelesene Zeit und setzte sie beim Weiter (auch ohne Änderung):
  die eben per WLAN (NTP) gestellte Uhr ging zurück; jetzt liest er beim
  Betreten neu und setzt nur, wenn man die Zeit geändert hat. Taskleiste –
  passten nicht alle Fenster, hatten die übrigen keinen Eintrag
  (minimiert unerreichbar); jetzt wird der letzte Platz „+N“, jeder Tipp
  holt das nächste verdeckte Fenster (reihum). Akkuanzeige 62 px (das „%“
  von „100%“ lag unter dem Tastaturknopf). Systemmeldung – Wörter über 38
  Zeichen (Pfade) werden geteilt, zu viele Zeilen enden mit „..“.
  Benachrichtigungen – Plätze mit der pid belegt; Plätze beendeter
  Meldungen werden frei (vorher konnten zwei Meldungen kurz nacheinander
  auf demselben Platz liegen). Nachweis: Touch-Test
  `tests/ersteinrichtung.rs` (NTP-Zeit 5.5.2031 vor dem Uhr-Schritt:
  „Uhr stellen“ ohne Änderung lässt sie stehen, Jahr + 1 → 2032) 3 × grün;
  `tests/taskleiste_ueberlauf.rs` (9 Fenster: 6 Einträge + „+3“, die drei
  minimiert, „+N“ holt sie reihum zweimal, nach dem Schliessen zweier
  wieder 7 Einträge ohne „+N“; Foto `z18_taskleiste_plus.png`);
  `tests/notify_plaetze.rs` (zwei Meldungen sofort nacheinander, 3 Runden
  mit Zwangsbeenden: eigene Plätze; der alte Code fiel 2 von 3 Läufen
  durch); Einheitstest `meldung_bricht_lange_woerter_und_zeilen`.
- [x] **Z19 Befunde aus dem Review der Kernschicht (19.12.)** – Review
  (Subagent, nur gelesen) von `esp32/kern/src`. Behoben: 15.2 mit Versatz
  nahe 0xFFFF_FFFF lief auf 32 Bit über (Panik im Kern = Systemabsturz);
  65/73 mit riesigen Massen liefen bis 2^62 Mal unter der Weltsperre
  (System eingefroren) und lasen vor dem Beschnitt – jetzt nur der
  sichtbare Teil, alle Rechnungen ohne Überlauf; Zwischenablage höchstens
  4 MiB zusammen und Kopien nur mit Platz im System-Heap; höchstens 4096
  Knöpfe je Fenster; Pfade mit '\' oder ':' (Ausbruch aus der Einhängung
  über „..\“ oder ein Laufwerk) abgelehnt; 37.1 mit Zeiger über dem
  Fenster (x um 1 zu klein); 70.6 setzt erst die Zeit, dann den
  Schreibschutz (vorher VERWEIGERT, Schutz trotzdem gesetzt), Ortszeit →
  UTC auch in der Stunde vor der Umstellung; 70.2/70.3 melden bei Fehler
  die schon geschriebenen Bytes; 70.1 meldet EOF nur am Listenende;
  75.6 blockierendes Senden in Häppchen mit Prüfung des Programmendes
  (vorher nicht zu beenden); 68.20 Verkleinern behält den Block; 67 ohne
  Überlauf; Minimieren-Knopf meldet die Fensterliste sofort; Fenster
  ziehen mit Skin höher als der Schirm ohne Panik; Skin-Bitmap-Masse
  geprüft; Update: übergrosse Versionsstellen bleiben an ihrem Platz,
  SHA-256 genau 64 Hex-Ziffern, kein Warten auf einen laufenden Download
  im Kern-Abschnitt; Ton-Ring: Schreibstelle per compare_exchange.
  Nachweis: `kern/tests/kern_grenzen.rs` (15.2, 65/73 in < 1 s, 8 × 1 MiB
  → ≤ 4 Einträge, 5000 Knöpfe → 4096, 37.1, 68.20, 67, Minimieren) und
  `kern/tests/netz_senden_abbruch.rs` (Gegenstelle liest nicht →
  Zwangsbeenden beendet den Sender) je 3 × grün; `tests/datei.rs`
  erweitert (EOF, „..\“, Laufwerk, 70.6 mit Datum auf geschützter Datei);
  Einheitstests `riesige_masse_nur_sichtbarer_teil`, Sommerzeit
  (`utc_aus_lokal`), Versionen und SHA-256. Gegenprobe ohne die Fixes:
  alle neuen Prüfungen schlagen fehl (Sender „Verwaist“, 5002 Knöpfe,
  8 Einträge, x 0x4b → 0x4a, Laufwerkspfad gelesen …). Nicht eigens
  geprüft (kein voller Speicher am PC): Bytezahl bei teilweisem
  Schreiben.
  Boards (19.12.): beide mit diesem Stand geflasht (normale Firmware);
  Start bis „Desktop bereit“ 521 ms (Waveshare) bzw. 509 ms (Guition),
  kein Autopilot, keine Panik im Startprotokoll.
- [x] **Z20 Befunde aus dem Review des PDF-Betrachters (19.12.)** – Review
  (Subagent, nur gelesen) von `pdf.rs`, `pdf_schrift.rs`, `pdf_ccitt.rs`,
  `pdfbetrachter.rs`. Behoben: Zeichnen ohne Zeitgrenze (lauter
  ganzseitige Füllungen, Formulare, die sich vervielfachen, liessen den
  Betrachter ohne Ende rechnen) → 30 s je Seite, danach wird das Fertige
  gezeigt und der Titel sagt „incomplete/unvollständig“ (auch bei
  2 Mio. Operatoren, zu grossem oder unlesbarem Inhalt); Formular, das
  sich selbst aufruft, nur einmal je Kette; Operanden ohne Operator,
  Felder (höchstens 70 000 Elemente), Pfadpunkte (60 000), Textstücke
  (20 000), Text je `Tj` (64 KB), Seiteninhalt (Entpackgrenze) und
  Strichmuster (Punkte) begrenzt; `Tj`/`TJ` ohne Kopie; Schriften je Seite
  nur einmal geladen (Rc, höchstens 16), XObject-Wörterbuch je Inhalt nur
  einmal aufgelöst; `bfchar` höchstens 70 000 Einträge; Indexed-Tabelle
  ≤ 256×32, DeviceN ≤ 32 Farbstoffe, Bildzeile ohne Überlauf auf 32 Bit;
  ASCII85 begrenzt und mit Vorspann `<~`; Querverweis auf ein anderes
  Objekt gilt nicht mehr, Wurzel/Seiten nicht gefunden → einmal aus den
  Objekten neu aufbauen; Ressourcen je Seite als Verweis statt tiefer
  Kopie, Kästen ohne Fläche ignoriert, über 5000 Seiten „5000+“ im Titel;
  `s`, `b`, `b*` schliessen den Pfad vor dem Strich; TrueType/CFF-Glyphen
  höchstens 50 000 Punkte (auch über Teilglyphen); FDSelect Format 3 nur
  mit aufsteigenden Bereichen; Zoom an der Speichergrenze zeichnet nicht
  bei jedem Tipp neu.
  Bewusst nicht geändert: freie xref-Einträge bleiben überschreibbar
  (Hybrid-Dateien mit XRefStm markieren Objekte in Objektströmen in der
  Tabelle als frei); Type 1 ohne /Encoding bleibt WinAnsi (viele Dateien
  schreiben WinAnsi-Bytes ohne /Encoding, Umlaute fielen sonst weg);
  Wischen nach einem Zeichenfehler (Knöpfe blättern weiter, am PC kein per
  Touch auslösbarer Zeichenfehler); `xref_suchen` ohne Zeitgrenze (nur
  kaputte Riesendateien, endet von selbst), cmap Format 12 linear und
  kein Zwischenspeicher für Formulare/Bilder (fängt die Zeitgrenze ab).
  Nachweis: 7 neue Einheitstests (`cargo test --release --lib z20`) grün,
  ohne die Fixes schlagen alle 7 fehl; Touch-Test `pdfbetrachter`
  erweitert (präparierte Seite → „incomplete“, rote Fläche sichtbar,
  Bild `z20_pdf_gekuerzt.png`; „+“ an der Speichergrenze zeichnet nicht
  neu, „−“ geht weiter), ohne Hinweis bzw. ohne Zoomgrenze schlägt er
  fehl. Voller Testlauf (`alle_tests.sh`): FEHLER=0 (64 desktop 158 ok,
  i686 netsurf 63 ok …); geänderte Erwartungsbilder nur in der Uhr.
- [x] **Z21 Befunde aus den Reviews von kolibri-Bibliotheken, Spielen und Firmware (19.12.)** – Reviews
  (Subagenten, nur gelesen) von `kolibri` (Dekoder, boxlib, libini,
  libimg, Dialog), den Spielen (Doom, Quake, Würfelwelt, Pudding-Panik)
  und der Firmware. Behoben:
  Dekoder – GIF: Einzelbilder nur im sichtbaren Teil der Leinwand, alle
  Bilder zusammen höchstens ein Drittel des freien Speichers (max. 32 MB),
  ungeprüfte Grafik-Erweiterung am Dateiende, Füllbytes nach vorhandenen
  Bildern; PNG: IHDR nur einmal und als erster Block, Nullen nach dem Bild
  werden nicht mehr entpackt; JPEG: zweites SOF abgelehnt, höchstens 100
  Scans, abgeschnittene progressive Bilder zeigen das Vorhandene,
  Baseline mit getrennten Scans je Komponente (auch Graustufen mit
  Abtastung 2×2), CMYK/YCCK mit Adobe-Marker in richtigen Farben.
  boxlib: Cursor/Auswahl hinter dem Text (C-Programm kürzt `size`),
  ungültiges UTF-8 (Rücktaste, Abschneiden), Auswahl im cp866-Feld,
  Fortschrittsbalken mit min > max, Rollbalken ab 2^31. libini: „fehlt“
  nur bei „nicht gefunden“ (unlesbare Datei wird nicht aus leerem Inhalt
  neu gebaut), höchstens 256 KB, halbe `.neu` ohne Prüfzeile gilt nicht,
  Schlüssel, die sich nie wiederfinden liessen, abgelehnt, Zeilenumbrüche
  im Wert zu Leerzeichen. libimg: Mischen auf 8-Bit-Ziel, Masse begrenzt,
  `img_convert`/`img_scale` legen das Ergebnis in `dst` ab (vorher
  freigegeben). Dateidialog: Namensfeld UTF-8 (Umlaute).
  Spiele – Quake: „New Game“ im laufenden Spiel fragt in einem eigenen
  Menü nach (vorher Endlosschleife in `SCR_ModalMessage`), Einstellungen
  aus dem Optionsmenü werden beim Beenden gesichert und beim Start nicht
  mehr überschrieben; Doom: Lauftempo hängt nicht mehr am Maus-Regler und
  gilt in jedem nachgeholten Tic, abgeschnittene WAD wird erkannt
  (Verzeichnis und Lumps), Speichertest nur in Plätzen 6/7 und danach
  weggeräumt, Release-Bau lehnt `DOOM_*` ab; Würfelwelt: Spielstand über
  `.neu`/`.alt` (Strom weg beim Speichern), kaputte Werte laden nicht;
  Pudding-Panik: Pause per zweitem Finger, auch mit dem Daumen auf dem
  Knüppel; Messläufe rufen `beenden()` nicht (schrieb Doom-Einstellungen).
  Firmware – Rückkehr aus Doom/Quake: gemerkter OS-Platz gilt auch nach
  abgebrochenem Start (vorher Neustart-Schleife bzw. stiller Rückfall auf
  die alte Version), frisch installiertes Update wird vorgemerkt, ohne
  OS-Platz kein Neustart in dieselbe Fehlerschleife; Touch: Freigabe auch
  bei I2C-Fehlern, Finger behalten ihren Platz (GT911-Kennung); USB-Serial
  wartet nicht mehr, wenn niemand liest; WLAN: „verbindet“ höchstens 45 s,
  nur die eigene Abmeldung (Grund 8) wird verschluckt, SSIDs, die kein
  UTF-8 sind, verbinden mit den echten Bytes; SD: zweiter Versuch nur ohne
  LDO-Kanal (vorher doppelte Wartezeit ohne Karte); JPEG-Sperre atomar
  angelegt; Update: zu grosse Antwort wird gemeldet bzw. mit 512 KB
  geholt, OTA löscht stückweise (Flash-Sperre nicht 10–30 s am Stück);
  NVS-Griffe werden geschlossen, neu angelegter NVS-Bereich wird im
  Desktop gemeldet.
  Bewusst nicht geändert: Neustart bei SDIO-Ausfall des C6 (ohne ihn
  liefe die Lese-Task von esp_hosted 3.1.0 bei totem C6 ohne Pause weiter,
  einen Wiederaufbau ohne Neustart bietet die Komponente nicht); Wachhund
  startet bei hängender Anzeige nicht neu (Programme rechnen im Bildtakt
  bis 30 s, z. B. PDF-Seiten – ein Fehlauslöser verlöre offene Daten);
  NVS-Bereich wird bei vollem Speicher/neuem Format weiter neu angelegt
  (ohne ihn kein WLAN, keine Einstellungen, kein Programmplatz), jetzt mit
  Hinweis; SSIDs mit Nullbyte; SD-Einhängen bleibt vor dem ersten Bild.
  Nachweis: neue Tests `kolibri/tests/dekoder_grenzen.rs` (8, auch
  i686), `libimg_grenzen.rs` (i686), erweitert `libini.rs`,
  `boxlib_umlaute.rs`, Testbild `jpg_cmyk` (mit Schwarzanteil, Vergleich
  mit Pillow); `kern` `sicher` (Abbruch an jeder Stelle), Würfelwelt
  `z21_kaputter_spielstand…`, Pudding `finger_behalten_ihren_platz` und
  `touch_only_play` (zweiter Finger pausiert), Doom
  `z21_abgeschnittene_wad…`, Lauftempo bei Maus-Regler 0 und 9 im
  Touch-Test, `doom/tests/speichertest.rs` (mit `DOOM_SPEICHERTEST=1`),
  Quake `tests/neues_spiel.rs` und `tests/einstellungen.rs` (zweiter Start
  als eigener Prozess). Gegenprobe ohne den jeweiligen Fix: alle 20 Fälle
  schlagen fehl (GIF auf i686 mit Kapazitätsüberlauf, PNG-Nullen 0,1 s
  statt < 40 ms, Quake mit alter `menu.c` bricht ab, Doom-Tempo [0, 50],
  Speichertest überschreibt Platz 0 …). Firmware (alle drei Abbilder)
  baut für beide Boards (OS Waveshare 5 884 688, Guition 5 887 968 Byte);
  dabei gefunden: `wad_gueltig` lag im Crate `doom`, das das OS-Abbild
  nicht hat → nach `konsole::spieldaten` verschoben; `sys_null.c` brauchte
  die Deklaration von `Host_WriteConfiguration` (GCC). Beide Boards
  geflasht (normale Firmware, 19:42/19:47): „Desktop bereit“ nach 502 bzw.
  509 ms, kein Autopilot, keine Panik.

- [x] **Z22 UI-Verbesserungen, Runde 1 und 2 (19.12.)** – aus der Durchsicht
  der Bildschirmfotos (Nutzer 11:35: „Mache auch UI-Verbesserungen“):
  Blätterknöpfe in Aufgabenmanager, App-Store und WLAN-Liste mit
  gezeichneten Dreiecken statt der Textzeichen „^“/„v“ (`desktop::pfeil`);
  Aufgabenmanager mit 30 px hohen Zeilen (5 statt 6) und lesbarem
  inaktivem „Beenden“ (grau auf hellgrau statt weiss auf 0xB0A8A8);
  Ordner im Startmenü (Spiele, Mehr Programme, System) mit Pfeil nach
  rechts (`desktop::pfeil_rechts`); Minenfeld und Vier in einer Reihe mit
  dunkleren Hinweistexten und grauen statt weisser Wahlknöpfe; Musik mit
  14 px hohem Fortschrittsbalken mit Rand und dunklerer Gesamtlänge;
  App-Store mit grünem Punkt vor „installiert“ und rotem „Entfernen“.
  Nachweis: Erwartungsbilder a6_*, d1/p5/s0_menue, p1b_de_menue, d3_*,
  w3_*, w6_wlan_aus_leiste, minenfeld, vier, a5_* erneuert und einzeln
  angesehen (nur die beabsichtigten Stellen und die Uhr geändert); die
  Touch-Tests (Aufgabenmanager tippt Zeilen über `ZEILE_H`, App-Store,
  WLAN blättern, Startmenü-Ordner) laufen unverändert durch.
  Bewusst nicht: Taskleiste (Vorschlag 4/11, ändert fast alle ~150
  Bilder), Notizen mit Tastatur (10, Programmlogik), Browser-Leiste (15,
  NetSurf-C-Code) – später eigene Punkte.

- [x] **Z23 UI-Runde 3 und Tastatur nach „Weg“ (19.12.)** – Datum und Zeit:
  die Werte zwischen „+“ und „−“ stehen in weissen Feldern mit Rahmen
  (p3_zeit, w3b_zeit*); Solitär: deutscher Knopf „Rückgängig“ statt
  „Zurück“ (war Rückgängig, nicht Schliessen – der Vorschlag 7 hatte das
  verwechselt; in Malen passt „Rückgängig“ nicht in 57 px, bleibt
  „Zurück“). Dabei gefunden und behoben: Nach „Weg“ auf der
  Bildschirmtastatur kam sie beim erneuten Antippen des Textfelds nicht
  wieder (Notizen, boxlib-Felder wie Umbenennen im Dateimanager,
  Konsole), weil der Fokus schon gesetzt war und `textfeld_fokus(true)`
  das manuelle Ausblenden nicht aufhebt (darf es nicht: boxlib meldet den
  Fokus bei jedem Neuzeichnen). Neu `sys::textfeld_angetippt()` für echte
  Tipps; Tastaturname `"weg"` in `tastatur::sondertaste`. Nachweis:
  `tests/notizen.rs` und `tests/dateimanager.rs` blenden per Touch mit
  „Weg“ aus und tippen ins Feld – Tastatur wieder da; Gegenprobe ohne den
  Aufruf: „Zeitüberschreitung: Tastatur nach Tipp ins Feld wieder da“
  (Notizen ebenso vor dem Fix). Browser (NetSurf meldet den Fokus bei jeder
  Schreibmarke) bewusst unverändert, sonst käme die Tastatur nach „Weg“ bei
  jeder Schreibmarke zurück.
  Bewusst nicht: Sudoku mit 28-px-Zellen (Vorschlag 12) – das Feld endet
  schon bei Bildschirm-y ≈ 294 von ≈ 304, 9 × 28 px passen nicht;
  Notizen mit mehr sichtbaren Zeilen beim Tippen (10) – die Tastatur legt
  sich nur unter ein Feld oberhalb y 127 bzw. über eines unterhalb y 233,
  mehr Zeilen bräuchten einen eigenen Schreibmodus ohne Knopfleiste
  (eigener Punkt, später).
  Voller Lauf `alle_tests.sh`: FEHLER=0 (20.12.). Im ersten Lauf schlug
  `taskleiste_ueberlauf` einmal fehl (Knöpfe nach dem Minimieren noch
  nicht neu aufgebaut, „+N“ sofort gelesen); der Test wartet jetzt darauf,
  5 Einzelläufe davor grün. Firmware Waveshare 5 887 136, Guition
  5 890 416 Bytes.
- [x] **Z24 Befunde aus dem Review der Browser-Anbindung (19./20.12.)** –
  18 Befunde zu c/abruf.c, c/transport_esp.c, c/transport_pc.c,
  c/ohne_js.c, c/tabs.c, c/download.c, c/lesezeichen.c, src/lib.rs, alle
  behoben: Iframe sprengt die JS-Grenze → nur sein JavaScript aus, kein
  Neuladen des Iframe-Fensters (1); nach dem Ende des Browsers die Abrufe
  der Sitzung verwerfen (2); abgebrochene Abrufe nicht mehr starten (3),
  Startfehler meldet einen Fehler statt endlos „Lädt …“ (9); POST ohne
  Körperkopie nicht absenden (4); Cookie-Zeile höchstens 8000 Zeichen,
  Sendepuffer 16 KB (5); Verlauf und Cookies atomar über „.neu“ und nach
  dem Laden höchstens jede Minute gesichert (6); Mindestrate beim Lesen
  (4 KB je 60 s Lesezeit) und eben unerreichbare Rechner (DNS/TCP, gleicher
  Port) 10 s sofort abgelehnt (7); mitten im Chunk geschlossene Antwort
  gilt als Fehler (8); kein „fertig“ nach Abbruch (10); HTML-Menge je
  Adresse (8 Einträge) (11); multipart-Teilkopf stückweise, Namen maskiert
  (12); `NS_DATEN_ORDNER` ohne `--daten=` gelöscht (13); Zwischenablage
  höchstens 256 KB mit Heap-Prüfung, Kern `sys::ablage_text_laenge` (14);
  höchstens 5 Tabs auch für target=_blank/window.open – NetSurf öffnet den
  Link dann im eigenen Tab (15); Downloads höchstens 1 GB, Abbruch beim
  Schliessen des Tabs, Grund bleibt stehen (16); `next` nach dem
  Verarbeiten neu gelesen (17); Zeiger vor dem Freigeben genullt (18).
  Review-Subagent über den Diff: 1 mittlerer Befund (voller Speicher –
  abgeschnittene .neu-Datei hätte die gute ersetzt; jetzt nur mit
  Zeilenende am Schluss und 16 KB frei, `esp32os_fat_info`) und 6 kleine
  (Leck bei ganz weggekürzter Cookie-Zeile, schnelles Scheitern auch nach
  TLS-Fehler, Knopf „Ohne JS“ beim Iframe, Kommentar Tab-Grenze,
  Zwischenablage-Länge nach der Umwandlung, doppeltes Löschen beim
  Download), alle behoben. Nachweis: neue Tests in src/lib.rs
  (abruf_startfehler_meldet_fehler, cookie_zeile_begrenzt,
  multipart_namen, iframe_js_speicher_ohne_neuladen,
  html_menge_je_adresse, ablage_begrenzt, tabs_grenze_blank,
  download_grenze, daten_zwischendurch_gesichert, daten_voll_alte_bleibt),
  64 Bit und i686 grün; 12 Gegenproben (Fix entfernt → Test scheitert)
  alle wie erwartet. Nur am Board (2, 7, 8, 18): Firmware baut ohne
  Warnungen, Waveshare 5 892 368, Guition 5 895 520 Bytes. Voller Lauf
  `alle_tests.sh`: FEHLER=0 (netsurf 64 Bit 63, i686 73 Tests).
- [x] **Z25 Robustheit der JavaScript-Anbindung (20.12.)** – Prüfung von
  c/js_quickjs.c und c/neu_layout.c, 14 Punkte plus ein neu gefundener
  Fehler, alle behoben: Attribute nur an Elementen (1); Box-Zeiger
  entfernter Knoten vor dem Freigeben des alten Baums gelöscht (2);
  replaceChild ohne alten Knoten → TypeError (3); iframe-Fenster nur bei
  gleicher Anzahl umgehängt (4); Promise-Aufträge in Runden (höchstens
  500 ms am Stück bzw. bis zur Zeitgrenze, Rest geplant) (5);
  Zeichenkette bei fehlendem Knoten freigegeben (6); Auswahlliste nur
  nachgezogen, wenn NetSurfs Liste noch auf die Optionen im DOM zeigt
  (Zeigervergleich) (7); Felder der Formulare nach gescheitertem Umbau
  nicht mehr mit Box im freigegebenen Teilbaum (8); voller
  Hüllen-Tabelle ohne Leck (9); Wiedereintritt über `__ns_proto` gibt
  dieselbe Hülle (10); ohne Vorspann keine Laufzeit, Seite ohne
  JavaScript (11); Kodierungswechsel verwirft die Laufzeit des ersten
  Durchgangs (12, build.rs html.c); Speicherfehler in zu_dom als
  Ausnahme (13); localStorage-Datei mit Herkunft im Kopf, gleicher
  Streuwert → nächster Platz (14). Neu gefunden: eine Auswahlliste in
  einem Formular bekam bei jedem Neu-Layout ihre Optionen erneut
  angehängt (NetSurf verwendet das Feld weiter) – alte Liste wird jetzt
  abgetrennt, auch für ausgeblendete Listen; box_select gibt Felder eines
  Formulars nicht mehr frei (build.rs, `ns_auswahl_aufgeben`).
  Review-Subagent über den Diff: 1 hoher Befund (ausgeblendete Listen
  weiter doppelt), 3 mittlere (Optionsknoten mitten im Umbau entfernt,
  gescheiterter Vorspann je Element neu versucht, leere Liste mit altem
  Text) und 2 kleine (Rest der Aufträge ohne weiteres Ereignis nie,
  localStorage-Plätze nur bis zur ersten Lücke), alle behoben. Nachweis:
  neue Tests in src/lib.rs (javascript_dom_robust,
  javascript_huelle_wiedereintritt, javascript_auftraege_zeitgrenze,
  javascript_auftraege_runden, javascript_box_nach_entfernen,
  javascript_localstorage_herkunft, javascript_kodierungswechsel,
  javascript_vorspann_fehler, javascript_auswahl_formular_neu_layout,
  javascript_auswahl_formular_versteckt,
  javascript_auswahl_optionen_ersetzt), 64 Bit grün; Gegenproben (Fix
  entfernt → Test scheitert) für 1/3, 2, 5, 10, 11, 12, 14 und beide
  Auswahllisten-Fehler wie erwartet. Nur im Code belegt (kein PC-Test
  möglich bzw. Speicherfehler am PC unsichtbar): 4, 6, 7, 8, 9, 13 –
  javascript_auswahl_optionen_ersetzt durchläuft 7, besteht aber auch
  ohne den Fix. Firmware baut ohne Warnungen in den geänderten Dateien,
  Waveshare 5 896 032, Guition 5 899 312 Bytes. Voller Lauf
  `alle_tests.sh`: FEHLER=0 (netsurf 64 Bit 74, i686 84 Tests).

- [x] **Z26 UI-Runde 4: Malen, Notizen-Schreibmodus, Taskleiste (20.12.)** –
  die drei offenen Vorschläge aus der UI-Durchsicht (5, 10, 4/11).
  Malen (5): die gewählte Farbe hat einen kräftigen blauen Rahmen um das
  ganze Feld (vorher ein kleines Quadrat innen); der Stärke-Knopf zeigt
  statt „Mittel“ einen Musterstrich in Dicke und Farbe des Pinsels
  (Radierer grau). Notizen (10): solange die Bildschirmtastatur offen ist,
  gilt ein Schreibmodus – Text oben mit drei Zeilen (vorher nur die Zeile
  der Schreibmarke), keine Liste, „Neu“/„Speichern“ klein links; als Feld
  meldet das Programm den ganzen Textbereich, die Tastatur steht fest
  darunter. Nach „Weg“ (oder über die Taskleiste) kommt die volle Ansicht
  zurück: mit Textfokus prüft das Programm alle 0,2 s, ob die Tastatur
  noch so steht wie gezeichnet (das Ein-/Ausblenden meldet sich nicht).
  Taskleiste (4/11): WLAN-Knopf 36 statt 32 px; schmale Einträge (unter
  80 px, ab etwa 7 Fenstern) zeigen das Programmsymbol (20 px, im eigenen
  Heap) und die ersten Buchstaben statt „Cal..“/„Cal..“; der aktive
  Eintrag ist heller (0x7E93C0) mit weissem Streifen unten, minimierte
  haben gedämpfte Schrift.
  Nachweis: `malen.png`, `malen_fuellen.png` (Rahmen, Musterstrich rot
  bzw. blau); `a1_getippt` (beide Zeilen über der Tastatur, Test prüft:
  Tastatur beginnt nicht über dem gemeldeten Textbereich),
  `a1_tastatur_weg` (neu: nach „Weg“ wieder Liste und volle Ansicht –
  ohne die Prüfung alle 0,2 s blieb der Schreibmodus stehen und der Tipp
  in den Text ging ins Leere: „Zeitüberschreitung: Tastatur nach erneutem
  Antippen wieder da“); `z18_taskleiste_plus` (Symbole + 2 Buchstaben),
  `w3_liste` (aktiver Eintrag mit Streifen, WLAN-Anzeige). Übrige
  geänderte Bilder (144) nur in der Taskleiste bzw. Uhr/Zeit geändert,
  per Pixelvergleich geprüft, Stichproben angesehen. Voller Lauf
  `alle_tests.sh`: FEHLER=0. Firmware Waveshare 5 896 832, Guition
  5 900 096 Bytes.

- [x] **Z27 Browser-Werkzeugleiste 40 px (Vorschlag 15, 20.12.)** – die
  Leiste war mit 30 px die kleinste Tippfläche im System (Symbole 22–26 px
  hoch). Jetzt `fb_toolbar_size` 40 (gesetzt nach `nsoption_commandline`),
  Knöpfe damit 36 px hoch. `fbtk/bitmap.c` als geprüfte Kopie
  (`fbtk_bitmap.c`): ein Bild wurde bisher auf die ganze Knopffläche
  gestreckt, jetzt steht es in Originalgrösse mittig (gleich grosse
  Flächen wie Rollbalkenpfeile unverändert). Text in Knöpfen und
  Adressleiste war schon senkrecht mittig (interne Schrift). Die
  Seitenfläche beginnt bei y 40 statt 30: PC-Tests mit Seitenkoordinaten
  um 10 px verschoben (Tipps, Pixelprüfungen, Menüzeilen, Bildausschnitt
  ohne Leiste 42 statt 32, Maske der Adresszeile y 3–37).
  Nachweis: erster Lauf nach der Änderung: 4 Tests rot (bilder_jpeg_png,
  zwei Formular-Auswahllisten, lesezeichen_verlauf_adressleiste – alle
  mit festen Koordinaten), nach dem Verschieben 74/74 grün;
  `b1_pc_seite`, `b8_pc_tabs` (Leiste 40 px, Symbole mittig). Voller Lauf FEHLER=0
  (netsurf 64 Bit 74, i686 84). Firmware Waveshare 5 896 960, Guition
  5 900 096 Bytes, ohne Warnungen in den geänderten Dateien.

- [x] **Z28 Review-Befunde zu Z26/Z27 (20.12.)** – Review-Subagent über
  den Diff 4d5e686..f58c26e: kein hoher Befund. Behoben: (1) Notizen-
  Schreibmodus nur mit dem eigenen Textfokus (vorher genügte das eigene
  `fokus`: nahm der Browser den Fokus, sprang Notizen im Hintergrund in
  den Schreibmodus); (2) Tastendruck nach einem Moduswechsel zeichnet das
  ganze Fenster statt nur den Text (sonst gemischtes Bild); (3) nach
  Ereignis 1 auch die Feldlage melden. Test-Hilfe `leistenpunkte` misst
  in der Mitte der Meldungsleiste (y 50, vorher die Randzeile 40).
  Zwischenspeicher für die 20-px-Symbole der Taskleiste: nachgeholt in Z30.
  Nachweis: `tests/notizen.rs` und die Meldungsleisten-Tests grün; voller
  Lauf `alle_tests.sh` FEHLER=0; Firmware beider Boards gebaut.

- [x] **Z29 Rechner zeigt die laufende Rechnung (20.12.)** – links in der
  Anzeige steht klein die ausstehende Rechenart („12 ×“), nach „=“ die
  ganze Rechnung („12 × 3,5 =“) bis zur nächsten Taste; bei Fehler nichts;
  nur wenn sie neben die Zahl passt. Nachweis: Test `vorgang_zeile`
  (Rechenart, zweite Zahl, „=“, neue Zahl, Division durch 0, Wechsel der
  Rechenart), `a2_rechner.png` zeigt „12 × 3,5 =“ neben „42“. Voller Lauf
  FEHLER=0; Firmware Waveshare 5 898 688, Guition 5 901 840 Bytes.

- [x] **Z30 Symbole der Taskleiste zwischengespeichert (20.12.)** – aus dem
  Review zu Z26 (niedrig): schmale Einträge entpackten und skalierten ihr
  20-px-Symbol bei jedem Neuzeichnen. Jetzt hält die Taskleiste die
  entpackten Symbole in ihrem eigenen Heap (höchstens eines je Programm,
  1,6 KB, kein System-Heap). Nachweis: `taskleiste_ueberlauf` grün
  (Bild unverändert). Voller Lauf FEHLER=0 (auch Lecktest
  i686); Firmware Waveshare 5 898 944, Guition 5 902 096 Bytes.

- [x] **Z31 Kalenderwochen im Kalender (20.12.)** – links eine Spalte
  „KW“/„Wk“ mit der ISO-8601-Woche je Zeile (Woche ab Montag, Woche 1
  enthält den ersten Donnerstag); Tageszellen 48 statt 54 px breit (nur
  Anzeige, keine Tippflächen). Nachweis: Test `kalenderwochen`
  (20./21.12.2026 = 51/52, 1.1.2027 = 53, 30.12.2024 = 1, 3.1.2021 = 53),
  Bilder `a4_dezember` (49–53), `a4_januar` (53, 1–4), `a4_november`. Voller
  Lauf FEHLER=0; Firmware Waveshare 5 900 752, Guition 5 904 016 Bytes.

- [x] **Z32 Laufzeit im Info-Fenster (20.12.)** – „Läuft seit 2 h 05 min“
  (ab einem Tag „1 Tag 3 h“) unter den bisherigen Zeilen, beim Zeichnen
  bestimmt. Nachweis: Test `laufzeit` (Minuten, Stunden, Tage, sprach-
  neutral geprüft), `d1_info.png`/`.fnv` erneuert („Running for 0 min“). Voller
  Lauf FEHLER=0; Firmware Waveshare 5 902 736, Guition 5 906 000 Bytes.

- [x] **Z33 Musik: Zufall und Wiederholen (20.12.)** – zwei Schalter unter
  den grossen Knöpfen: „Zufall“ mischt die Reihenfolge (laufender Titel
  vorn, jeder Titel genau einmal; nach dem letzten mit „Wdh. alle“ neu
  gemischt), „Wdh.“ schaltet aus → alle → Titel. Vor/Zurück folgen der
  Reihenfolge und laufen um; das Ende eines Titels folgt ihr (ohne
  Wiederholen endet die Wiedergabe nach dem letzten). Meldungen stehen
  mit Titeln unter den Schaltern. Nachweis: Test `reihenfolge`
  (Nachbarn, Umlauf, Mischen ist Permutation mit laufendem Titel vorn);
  Touch-Test `musik_spielt_pause_weiter_naechster` erweitert: „Wdh. alle“
  spielt nach Titel 2 wieder Titel 1, „Wdh. Titel“ beginnt Titel 1 von
  vorn, Zufall an/aus über die Schalter; Bild `a5_zufall`. Voller Lauf
  FEHLER=0; Firmware Waveshare 5 907 536, Guition 5 910 800 Bytes.

- [x] **Z34 Minenfeld: Bestzeit (20.12.)** – die kürzeste Zeit eines
  gewonnenen Spiels bleibt in den Einstellungen (`best_minefield`,
  mindestens 1 s) und steht als „Bestzeit 42 s“ in der Leiste; ein neuer
  Rekord zeigt „Neue Bestzeit!“. Nachweis: Touch-Test
  `minenfeld_gewinnen_bestzeit` (feste Saat, alle Felder ohne Mine
  angetippt → gewonnen, Wert in der ini, bleibt nach „Neues Spiel“),
  Bild `minenfeld_bestzeit.png`; `minenfeld.png` unverändert bis auf die
  engere Zeilenhöhe der Leiste. Voller Lauf FEHLER=0; Firmware
  Waveshare 5 908 912, Guition 5 912 176 Bytes.

- [x] **Z35 Uhr der Taskleiste öffnet den Kalender (20.12.)** – kurzer
  Tipp auf die Uhr startet den Kalender; ist er schon offen (auch
  minimiert), kommt dasselbe Fenster nach vorne. Langer Druck bleibt
  Bildschirmfoto (P6). Nachweis: Touch-Test `bildschirmfoto_per_uhr_und_menue`
  erweitert (Tipp → ein Kalender, kein Bildschirmfoto; minimiert, Tipp →
  wieder vorne und aktiv, weiter genau ein Kalender). Voller Lauf FEHLER=0;
  Firmware Waveshare 5 910 448, Guition 5 913 712 Bytes.

- [x] **Z36 Minenfeld: Fahnen nach dem Sieg (20.12.)** – ist ein Spiel
  gewonnen, tragen alle Minen eine Fahne (Leiste „Minen 0“). Nachweis:
  Test `gewonnen_setzt_fahnen` (Fahnen genau auf den Minen), Touch-Test
  `minenfeld_gewinnen_bestzeit` prüft „Fahnen 18“, Bild
  `minenfeld_bestzeit.png` erneuert. Nebenbei: NetSurf-Test `zwischenspeicher_grenze`
  lief im Gesamtlauf (i686, Volllast) einmal rot – 6 s reichten nicht für
  alle sechs Seiten; Laufzeit auf 12 s, einzeln und im Gesamtlauf grün. Voller
  Lauf FEHLER=0; Firmware Waveshare 5 910 576, Guition 5 913 712 Bytes.

- [x] **Z37 Befunde aus dem Review von Z29–Z36 (20.12.)** – Review-Subagent
  (nur Diff gegen PLAN und Abschnitt 9): nichts Hohes, behoben:
  Musik – mit Zufall vor dem ersten Titel startet „Spielen“/„Vor“ beim
  ersten der Reihenfolge (vorher Titel 0, dahinter Gemischtes übersprungen),
  Antippen eines Titels mischt ab ihm neu; „Wdh. alle“ mit Zufall mischt
  so, dass der eben gelaufene Titel nicht gleich wieder kommt; ein Titel
  unter 1 s (defekt) wird nie wiederholt (vorher endlos). Info – Laufzeit
  aus `zeit_ns` (u64; die u32-Hundertstel liefen nach 497 Tagen über).
  Uhr-Tipp – Kalender am Programm erkannt, nicht am Titel (nach
  Sprachwechsel öffnete sich ein zweiter). Tests: `nach_dem_ende`
  (Wiederholen, Neu-Mischen, defekte Titel), `laufzeit` mit 600 Tagen,
  `bildschirmfoto_per_uhr_und_menue` mit Sprachwechsel vor dem zweiten
  Tipp (weiter genau ein Kalender), `minenfeld_gewinnen_bestzeit` prüft
  „Rekord“ und gewinnt dasselbe Spiel danach langsamer (Bestzeit und ini
  bleiben). Voller Lauf FEHLER=0; Firmware Waveshare 5 914 000, Guition 5 917 152 Bytes.

- [x] **Z38 Dateimanager: freier Speicher (20.12.)** – oben neben der Zahl
  der Objekte steht der freie Speicher des Geräts („3 objects, 14.8 GB
  free“, Format wie Einstellungen → Speicher), bestimmt bei jedem Neulesen
  (Ordnerwechsel, jede Änderung), nicht bei jedem Zeichnen; ohne Angabe
  des Geräts wie bisher nur die Zahl. Nachweis: Touch-Test
  `dateimanager_per_touch` mit festen Werten je Gerät (SD „14.8 GB free“,
  nach Tipp auf „Internal“ „0 objects, 3072 KB free“), Bilder `p1_liste`,
  `p1_kontextmenue`, `p1_ergebnis`. Voller Lauf FEHLER=0; Firmware
  Waveshare 5 914 400, Guition 5 917 664 Bytes.

- [x] **Z39 Sudoku: Zurück (20.12.)** – „Zurück“ neben „Löschen“ (die Zeile
  ist geteilt) nimmt Einträge der Reihe nach zurück (Ziffern, Löschen,
  Hinweise) und wählt das Feld aus; Vorgaben bleiben fest, ein gelöstes
  Rätsel bleibt gelöst. Nachweis: Test `zurueck_der_reihe_nach`, Touch-Test
  `sudoku_tippen_ziffern_hinweis` erweitert (fünfmal Zurück bis zum
  Anfangszustand, Bild wie am Anfang, danach ändert Zurück nichts mehr),
  Bild `sudoku.png`. Voller Lauf FEHLER=0; Firmware Waveshare 5 915 312,
  Guition 5 918 576 Bytes.

- [x] **Z40 Bildbetrachter: Diashow (20.12.)** – neuer Knopf „Dias“
  rechts unter „Fit“: alle 5 s das nächste Bild des Ordners (am Ende von
  vorn), der Knopf wird blau „Stopp“ und beendet sie; Blättern von Hand
  beginnt die 5 s neu, GIF-Animationen laufen weiter. Nachweis: Touch-Test
  `bildbetrachter_per_touch` erweitert (Tipp „Dias“ → frühestens nach
  4,5 s das nächste, dann das übernächste Bild; „Stopp“ → 6 s kein Wechsel),
  Bild `p2_diashow` (übrige `p2_*` mit dem neuen Knopf erneuert). Voller
  Lauf FEHLER=0; Firmware Waveshare 5 926 144, Guition 5 929 424 Bytes.

- [x] **Z41 Notizen: Löschen (20.12.)** – Knopf „Löschen“ neben
  „Speichern“ (nur bei einer gespeicherten Notiz, nicht im Schreibmodus):
  erster Tipp färbt ihn rot und fragt in der Statuszeile nach, der zweite
  verschiebt die Notiz in den Papierkorb des Geräts (D4; ohne Papierkorb
  endgültig), danach eine leere neue Notiz. Nachweis: Touch-Test
  `notizen_oeffnen_bearbeiten_speichern` erweitert (erster Tipp: Datei
  bleibt, zweiter: Datei weg und in `ESP32-OS/Papierkorb`, Titel „neu“),
  Bild `z41_notiz_loeschen` (`a1_*`, `z16_*` mit dem neuen Knopf erneuert).
  Voller Lauf FEHLER=0; Firmware Waveshare 5 927 760, Guition 5 931 040 Bytes.

- [x] **Z42 Wetter: Stand der Messung (20.12.)** – unter „Ort“/„Neu
  laden“ steht, von wann die Messung ist („Stand 14:30“, Ortszeit aus
  `current.time` von Open-Meteo); ohne Zeit in den Daten entfällt die
  Zeile. Nachweis: Test `json_und_open_meteo` (Zeit gelesen, ohne Zeit
  None), Touch-Test `wetter_per_touch` mit Zeit in den Prüfdaten, Bild
  `q2_wetter` („As of 14:30“). Voller Lauf FEHLER=0; Firmware Waveshare
  5 928 544, Guition 5 931 680 Bytes.

- [x] **Z43 Zahlenschieber: Zug zurück (20.12.)** – Knopf „Zug zurück“
  unter „Neues Spiel“ nimmt den letzten Zug zurück (Feld, Punkte, „2048
  erreicht“; ein Schritt, wie bei diesem Spiel üblich); der Hinweis lautet
  jetzt „Wischen oder Pfeile“. Nachweis: Test `zug_zurueck`, Touch-Test
  `zahlenschieber_wischen` erweitert (Wisch → Zug, Tipp → Stand wie
  vorher samt Feld, zweiter Tipp ändert nichts), Bild `zahlenschieber.png`.
  Voller Lauf FEHLER=0; Firmware Waveshare 5 930 752, Guition 5 934 032 Bytes.

- [x] **Z44 Rechner: Ergebnis kopieren (20.12.)** – ein Tipp auf die
  Anzeige kopiert die Zahl in die Zwischenablage (unsichtbarer Knopf über
  der Anzeige); links steht dann grün „Kopiert“ statt der laufenden
  Rechnung. Bei „Fehler“ wird nichts kopiert. Nachweis: Touch-Test
  `rechner_12_mal_3_5` erweitert (Tipp → Zwischenablage „205“), Bild
  `z44_rechner_kopiert`. Voller Lauf FEHLER=0; Firmware Waveshare 5 931 680,
  Guition 5 934 944 Bytes.

- [x] **Z45 WLAN-Analyse (Nutzer 20.12.: „wifi und Bluetooth tools … wie
  meshtastic und espargos“)** – neues Programm „WLAN-Analyse“ (Startmenü),
  sendet selbst nichts, nutzt nur die Suche des Funkteils (neu
  `kern::wlan::suchen_alle`: alle Funde, auch versteckte Netze und jeder
  Zugangspunkt einzeln). Reiter „Kanäle“ (Trapez je Netz über ±2 Kanälen,
  Höhe in dBm, Tipp: ruhigster der Kanäle 1/6/11 nach Belegung ±4 Kanäle),
  „Liste“ (Name, Kanal, dBm, Balken, Sicherheit – unsichere rot –, Wi-Fi 6,
  verbundenes Netz markiert, ▲/▼ ab sieben Netzen), „Verlauf“ (Signal der
  sechs stärksten über die letzten 40 Suchen, Legende). Suche alle 5 s,
  Knopf hält an/startet sofort neu. Farben je Netz in der Reihenfolge des
  ersten Funds. Nachweis: Tests `kanaele_und_tipp`, `verlauf`, Touch-Test
  `wlananalyse_per_touch` (8 simulierte Funde inkl. versteckt/doppelt,
  Tipp 1, Liste blättern, ≥ 3 Suchen im Verlauf, Pause: 6 s keine Suche,
  wieder an: sucht sofort), Bilder `z45_kanaele`, `z45_liste`,
  `z45_verlauf`. Voller Lauf FEHLER=0; Firmware Waveshare 5 961 008, Guition 5 964 272
  Bytes.
  Board (Guition, `presse_lauf.ps1 -Szenen wlananalyse`): echte Netze
  über ihren Kanälen, Tipp, 0 Abstürze; Fotos nur lokal (fremde
  WLAN-Namen). Dabei gefunden und behoben: (1) gleich nach dem Start ist
  der Funkteil noch nicht bereit – die App meldete „Kein WLAN-Chip“ und
  gab auf; jetzt wartet sie und sucht, sobald er da ist (Touch-Test startet
  die App vor dem Funkteil). (2) `presse_lauf.ps1` gab das Board nicht
  weiter (baute immer für das Waveshare) – neu `-Board`; der Lauf am
  Guition-Port wurde vor dem Aufspielen abgebrochen. Voller Lauf FEHLER=0;
  Firmware Waveshare 5 961 024, Guition 5 964 288 Bytes (Waveshare-App-Partition
  6 225 920 Bytes: 96 % belegt – vor grösseren Teilen wie Z47 prüfen).
- [x] **Z46 Netzwerk-Werkzeuge (20.12.)** – Ping, Namen auflösen,
  Geräte im eigenen Netz, offene Ports eines eigenen Geräts, Geschwindigkeit.
  Entwurf: neues Programm `netzwerk` („Netzwerk-Werkzeuge“), Reiter
  „Info“ (IP, Maske, Gateway, DNS, MAC, Netz, Signal, Kanal; Internet
  erreichbar? = TCP 1.1.1.1:443 mit Zeit), „Ping“ (Ziel per Namensdialog,
  Standard Gateway; Name → IP über `kern::netz::aufloesen`; 10 Versuche
  TCP-Verbindungszeit auf Port 80, „abgelehnt“ zählt als erreichbar;
  min/Mittel/max, Verlust), „Geräte“ (eigenes /24: TCP 80 mit kurzer
  Wartezeit, abgelehnt = Gerät da; Fortschritt; gefundene Geräte dann
  Ports 22/443/445/8080 prüfen), „Ports“ (Liste üblicher Ports eines
  Ziels). Geräte- und Portsuche nur für private Adressen (10/8,
  172.16/12, 192.168/16, 127/8, 169.254/16) – keine fremden Rechner.
  lwIP-Aufrufe in `kern::geschuetzt`. Testhaken: Zusatzport und
  Suchbereich (127.0.0.x am PC, nie das echte Netz im Test).
  Abweichung: echter ICMP-Ping geht über `std::net` nicht (bräuchte
  `esp_ping` in der Firmware) – TCP-Verbindungszeit als Ersatz, so
  beschriftet. Geschwindigkeit: gibt es als „Download-Test“ (`netz_laden`).
  Umgesetzt wie entworfen; Nachweis: Test `auswertung_und_privat`,
  Touch-Test `netzwerk_per_touch` (eigener Dienst auf 127.0.0.1: Ping
  10/10, Gerätesuche 127.0.0.1–3 findet genau 127.0.0.1, Antippen → Ports
  mit dem eigenen Port offen), Bilder `z46_info`, `z46_ping`,
  `z46_geraete`, `z46_ports`. Dabei: „…“ und „ “ fehlen in der
  Systemschrift (Kästchen) – in WLAN-Analyse, Netzwerk und „Vier in einer
  Reihe“ durch „...“ ersetzt. Firmware-Bau fand `AtomicU64` (RISC-V-32
  hat keine 64-Bit-Atomics) – Testhaken auf zwei `AtomicU32`. Voller Lauf
  FEHLER=0; Firmware Waveshare 5 978 768, Guition 5 982 032 Bytes.
- [wartet] **Z47 Meshtastic mit LoRa-Modul (Nutzer 20.12.: „LoRa-Modul an
  Stiftleiste“)** – Planung, Pins, Modul und Protokoll in
  `docs/development/LORA.md`. Schritte: (a) Protokoll am PC (Kopf,
  AES-CTR mit Standardschlüssel, Kanal-Hash 0x08, Protobuf Data/User/
  Position, Weiterleiten, Sendezeit 10 %), (b) SX1262-Treiber gegen eine
  SPI-Nachbildung, (c) App „Meshtastic“ (Nachrichten, Knoten), (d) Funk am
  Board – erst mit dem Modul (Nutzer kauft es).
  **Stand 21.12. (Beta, a–c erledigt, d wartet auf das Modul):** Protokoll
  gegen Firmware/protobufs v2.7.26 geprüft (Hilfsagent, Quellen in
  LORA.md). Nachweise: Einheitstests `aes` (FIPS-197, SP 800-38A),
  `mesh` (Kopf, Kanal-Hash 0x08, Protobuf, **echtes LongFast-Paket**
  „TestingCLU1234“ entschlüsselt, CTR-Vektoren, Weiterleiten/Verzichten,
  Knoteninfo-Antwort, 10-%-Grenze ≈ 188 × 200 Byte/h), `sx1262`
  (Frequenzwort 869,525 MHz = 911 763 046, Sync 0x2B → 0x24/0xB4,
  Sendezeit nach AN1200.13); Touch-Test `tests/meshtastic.rs` gegen die
  Nachbildung (ohne Modul → Hinweis mit Verdrahtung, „Erneut prüfen“,
  Knoteninfo mit SF11/250 kHz/4/5/Präambel 16/22 dBm, drei Weiterleitungen
  mit hop_limit − 1 und relay 0x56, Nachricht über die Bildschirmtastatur,
  „weitergeleitet“, Name ändern, beim Schliessen SetSleep und Bus zu;
  z47_*). Firmware: `lora.rs` (Waveshare, SPI per GPIO). Board
  (Waveshare, Szene `meshtastic`, ohne Modul): „Stiftleiste eingerichtet“ →
  „freigegeben“ → „Funk Err(KeinModul)“, Hinweis mit Verdrahtung im Bild,
  0 Abstürze; Firmware 5 763 760 B (94,6 %). Guition: Desktop bereit 507 ms.
  Suite FEHLER=0 (64 desktop 209). Offen bleibt (d): Funk mit echtem Modul.
  25.12.: wartet auf das LoRa-Modul des Nutzers, der Rest ist fertig.

- [x] **Z48 Akkuanzeige Waveshare (20.12.)** – laut Schaltplan BAT
  (Akku direkt) → 200 kΩ/100 kΩ (Faktor 3,0, immer angeschlossen) →
  GPIO20 (BAT_ADC); `BATTERY` je Board (Waveshare an, Guition aus), am
  Board mit Akku nachmessen. Umgesetzt (`board/waveshare.rs`,
  `board/guition.rs`; der alte Vorschlag „eigener Teiler an GPIO21“
  entfällt); die Firmware schreibt den Wert jede Minute ins Log. Nachweis
  am Waveshare (Akku dran, USB): „Akku: Some(4200) mV, Some(100) %“ nach
  3 s und „4203 mV“ nach 21 s (Ladeschluss 4,2 V). Anzeige in der
  Taskleiste wie im Test `p5_leiste_akku`. Firmware Waveshare 5 984 896
  Bytes (96,1 % der App-Partition), Guition 5 982 432 (98,2 % von
  6 094 848 – auch dort knapp, Z49).
- [wartet] **Z49 Mehr Platz für die Firmware** – Waveshare-App-Partition zu 96 %
  voll (32 MB Flash); Partitionstabelle prüfen, ohne Spielstände/Daten zu
  verlieren.
  Teil (a) erledigt (21.12., ohne Datenrisiko): `opt-level = "s"` nur für
  das Crate `desktop` (firmware/Cargo.toml). Gemessen am Guition: 6 020 272
  → 5 616 224 Bytes (−404 KB, 92,1 % statt 98,8 %); Desktop bereit 502/505
  ms (vorher 507), @icon zeichnet in 74/75 statt 70 ms; Waveshare: Musik in
  Echtzeit (88 832 Frames nach 4 s wie vorher 88 576), PDF-Seite 122 ms.
  Teil (b) – doom/quake-Plätze verkleinern, Partitionstabelle ändern (OTA
  einmal über USB) – bleibt offen und braucht die Entscheidung des Nutzers.
  25.12.: Teil (b) wartet auf den Nutzer und eilt nicht: Das Abbild ist seit
  heute wieder 55 KB unter der Grenze (6 170 128 von 6 225 920), weitere rund
  90 KB sind im Arbeitsbaum gespart (2fbe1a08).
- [x] **Z50 Widgets auf dem Desktop** – Kachelspalte (232 px) rechts
  neben den Symbolen, nur wenn dort Platz ist (Guition 800×480, Waveshare
  1280×720; nicht im 640×360-Testbild): Uhr mit Datum, Wetter (Symbol,
  Temperatur, Ort, „Stand“; `@icon` holt es alle 30 min, nach Fehler nach
  5 min, nur mit WLAN und Ort; letzter Stand in der Konfiguration, auch
  von der Wetter-App), Akku (nur wenn gemessen), nächster Wecker (nur wenn
  an). Gezeichnet in den Desktop-Puffer (kein Flackern), `@icon` prüft jede
  Sekunde und zeichnet bei Änderung neu. Tipp öffnet Uhr/Wetter/
  Einstellungen (Akku). Einstellungen → Anzeige → „Widgets:“ je Kachel
  an/aus. Ladezustand („lädt“) nicht anzeigbar: STAT des Ladechips geht
  nur an einen Testpunkt (Abweichung). Test `widgets_per_touch` (800×480).
  Umgesetzt (`desktop/src/widgets.rs`, `shell.rs`, Einstellungen Anzeige;
  Wettersymbol der App über `symbol_mit` geteilt). Nachweis: Test
  `widgets_per_touch` grün – Bilder z50_widgets (14:35, „Sunday, December
  20“, −2° Schnee Bern „As of 14:30“, Akku 76 %, Wecker 06:45),
  z50_akku_seite (Tipp auf Akku öffnet Einstellungen/Akku), Tipp auf die
  Uhr öffnet die Uhr, z50_einstellungen (Schalter „Widgets:“),
  z50_ohne_wetter (Wetter aus, Akku rückt nach, `widgets=13` gespeichert);
  4 Einheitentests. Tests mit wenigen Symbolen (gesten, sprache) schalten
  die Widgets aus (echte Uhrzeit im Bild). Voller Lauf FEHLER=0 (Desktop
  64 Bit nach dem Abbruch an `gesten` vollständig wiederholt, 177 ok).
  Board: Waveshare 6 009 632 Bytes (96,5 %), Guition 6 006 928 (98,6 % von
  6 094 848 – Z49 wird dringend); beide gebootet, Desktop bereit 521/515
  ms, `@icon` zeichnet in 70/67 ms, 0 panic.
  **Nachtrag (Board-Foto):** Der Desktop ist am Board logisch 640×360
  (×2) – die Spalte (232 px) passte dort nie neben fünf Symbolspalten,
  die Widgets fehlten auf beiden Boards. Behoben: Spalte 180 px, Kacheln
  niedriger (88/72/44/36), mit Widgets Symbolraster 108×76 (vier Zeilen,
  vier Spalten), Datum kurz („Monday, Dec 21“ / „Montag, 21.12.“); Test
  jetzt in 640×360. Auf dem PC sind die Widgets standardmässig aus (sonst
  echte Uhrzeit in jedem Desktop-Bild der Tests), am Board an. Voller
  Lauf FEHLER=0. Board-Fotos (`presse_lauf.ps1 -Szenen desktop`, bleiben
  lokal): Waveshare mit Uhr, echtem Wetter über WLAN und Akku 100 %;
  Guition mit Uhr und „Tap: choose place“ (kein Ort gewählt). Firmware
  Waveshare 6 009 232, Guition 6 006 672 Bytes; beide wieder mit normaler Firmware.
- [x] **Z51 Sperrbildschirm mit Always-on und PIN** – Einstellungen →
  Energie: „Sperrbildschirm“, „Always-on“ (schaltet die Sperre mit ein),
  „PIN“ (4–8 Ziffern, zweimal eingeben; gespeichert nur als Prüfsumme).
  Die Firmware meldet den Schoner (neue Rahmen-Funktionen `schoner`,
  `schoner_helligkeit`): mit Sperre startet `@sperre` über allem; mit
  Always-on bleibt das Licht auf Stufe 1, Uhr/Datum/Akku/Wecker grau auf
  Schwarz, der Block wandert jede Minute; kein automatischer Ruhezustand.
  Erste Berührung weckt nur, dann Wisch oder „Entsperren“ (mit PIN:
  Ziffernfeld, nach 5 Fehlern 30 s warten). Standard: aus.
  Umgesetzt (`desktop/src/sperre.rs`, Einstellungen Energie, Rahmen in
  `konsole`, Firmware `main.rs`). Nachweis: Test `sperrbildschirm_per_touch`
  grün – ohne Sperre sperrt der Schoner nicht; Always-on per Touch
  (`lock=3`); Schoner → gesperrt, Helligkeit 1, kein Ruhezustand
  (z51_always_on), Aufwecken (z51_gesperrt), Tipp daneben entsperrt nicht,
  Wisch entsperrt; PIN 2580: 1111 abgewiesen (z51_pin_falsch), 2580
  entsperrt, in der Konfiguration nur die Prüfsumme; Sperre per Touch aus →
  Schoner sperrt nicht mehr, Licht 0. Voller Lauf FEHLER=0 (p5_energie neu).
  Board (Waveshare, `presse_lauf.ps1 -Szenen sperre`: Schoner nach 15 s,
  Sperre nur im Testbuild): Log „Bildschirmschoner: Hintergrundlicht aus“ →
  „Sperre: gesperrt“ → „aufgeweckt“ → „Sperre: entsperrt“; Fotos
  Always-on (Block verschoben) und Sperrbild. Erster Bau scheiterte:
  `konsole::Rahmen` reichte die neuen Funktionen nicht weiter – ergänzt.
  Firmware Waveshare 6 022 848 (96,7 %), Guition 6 020 272 (98,8 %, noch
  ~74 KB); beide mit normaler Firmware, Desktop bereit 500/507 ms.
- [x] **Z52 Befunde aus dem Review von Z38–Z51 behoben** – Review-Subagent
  (nur Diff, Korrektheit/Anforderungen), 11 Befunde:
  (1) Widgets: Wetter/Ort lagen als `String` aus dem Heap der Wetter-App
  in einem `static` (nach deren Ende freigegebener Speicher) → setzen im
  Kern-Abschnitt, lesen als Kopie wie `konfig::hintergrund`.
  (2) Sperre über einer offenen App: Wischen ging an die App darunter, das
  Sperrbild bekam nichts → Kern: Ebene 2 (Sperre) ist immer das aktive
  Fenster; die Sperre geht erst, wenn der Wisch zu Ende ist.
  (3) Wecker klingelt bei Sperre: „Wecker stoppen“ auf dem Sperrbild.
  (4) Neustart umging die PIN → mit PIN und Sperre an startet der Desktop
  gesperrt. (5) Meldungen (`@notify`, Ebene 1) lagen über dem Sperrbild →
  durch Ebene 2 behoben. (6) `GESPERRT` blieb nach einem Absturz von
  `@sperre` stehen → `sperren()` prüft, ob `@sperre` läuft.
  (7) Wartezeit nach Fehlversuchen als `Option` (kein Dauer-Warten nach
  248 Tagen). (8) Sperrbild zeichnet beim Aufwecken sofort neu und nach
  der Wartezeit wieder normal. (9) `@icon` prüft den Stand auch, wenn
  gerade keine Kachel sichtbar ist. (10) Wetterabruf der Kachel in einem
  eigenen Faden (ohne Internet hing `@icon` bis zum Zeitlimit).
  (11) WLAN-Analyse: verpasste Frist → sofort suchen statt 5 s warten.
  Nachweis: Test `sperrbildschirm_per_touch` erweitert und grün –
  Zahlenschieber offen, zwei Wische auf dem Sperrbild: entsperrt, Züge
  unverändert (vor der Korrektur: 1 Zug, Test rot); Wecker klingelt bei
  offener Uhr → „Wecker stoppen“ (Foto z51_wecker), bleibt gesperrt;
  `beim_start` mit PIN sperrt, PIN entsperrt; alte Marke `GESPERRT` ohne
  `@sperre` → `sperren()` sperrt neu. Voller Lauf FEHLER=0. Board: beide
  geflasht (mit Z49a), Desktop bereit 507/503 ms; Waveshare holt das Wetter
  der Kachel im eigenen Faden („Widget Wetter: Some((6.0, 61))“ 9 s nach
  dem Start). Firmware Waveshare 5 620 496 (90,3 %), Guition 5 618 032
  (92,2 %).
- [x] **Z53 Dunkles Design** – Einstellungen → Anzeige → „Dunkel“ (Standard
  aus, Schlüssel `dark`). Der Kern rechnet beim Zeichnen die Farben
  normaler Fenster (Ebene 0) um (`kern/src/dunkel.rs`): Grautöne werden in
  der Helligkeit umgekehrt (Farbstich bleibt), kräftige Farben und Bilder
  (Funktionen 7/65/73) bleiben; Text nimmt die Farbe, die sich vom Grund
  unter ihm am besten abhebt (weiss auf blauem Knopf bleibt weiss, dunkle
  Schrift wird hell, dunkelblaue aufgehellt). Titelleisten: Skin-Bilder und
  Rahmen umgerechnet. Gilt damit auch für die C-Programme aus KolibriOS.
  Programme mit festen Farben bleiben hell (`sys::hell_bleiben`, Solitär).
  Taskleiste, Desktop und Tastatur (Ebenen −2/1) sind schon dunkel bzw.
  bleiben unverändert; das Startmenü (Ebene 0) wird dunkel, Symbole werden
  mit dem dunklen Grund gemischt (`sys::dunkel_aktiv`, kein heller Saum).
  Nachweis: Unit-Tests `kern::dunkel` (Grau umgekehrt, Farben bleiben,
  Text hebt sich ab); Test `dunkles_design_per_touch` – Tipp auf „Dunkel“:
  mittlere Helligkeit der Einstellungen hell >150 → dunkel <90, `dark=1`;
  Dateimanager, Rechner, Notizen, Kalender, Task-Manager, Uhr, Umrechner
  dunkel (<110), Fotos z53_*; Startmenü (z53_menue), Spiele (Solitär bleibt
  hell, Minenfeld/Paare/Vier/Malen); Tipp wieder → hell, `dark=0`. Voller
  Lauf FEHLER=0 (p3_anzeige, z50_einstellungen mit neuem Knopf erneuert).
  Board: beide geflasht, Desktop bereit 507/500 ms; Guition-Foto im
  Testbuild (`presse_lauf.ps1 -Szenen dunkel`, nicht gespeichert):
  Einstellungen dunkel, Titelleiste dunkel, Knöpfe lesbar. Firmware
  Waveshare 5 631 152 (90,5 %), Guition 5 628 832 (92,4 %).
- [x] **Z54 Suche im Startmenü und zuletzt benutzt** – „Suchen...“ steht
  zuerst im Startmenü (eigenes Lupen-Symbol 131, an `icons32.png`
  angehängt; „Neustart“ steht dafür im Ordner „System...“, damit kein
  Programm aus dem Hauptmenü fällt – am Board sonst der Browser).
  `@suche` öffnet oben
  ein Suchfeld (78 px hoch, über der Bildschirmtastatur): ohne Eingabe die
  zuletzt gestarteten Programme (Schlüssel `recent`, höchstens 8, neueste
  zuerst; ergänzt mit Desktop-Programmen), mit Eingabe die passenden –
  englischer und deutscher Name, Anfang vor Wortanfang vor Teil; Eingabe-
  Taste startet den ersten Treffer, Tipp startet den Treffer.
  Nachweis: `tests/suche.rs` per Touch (Startmenü → Suchen, ohne Eingabe
  uhr,rechner zuerst, „kal“ über die Bildschirmtastatur → Kalender, Tipp
  startet ihn, `recent=kalender,uhr,rechner`; „rechn“ → Rechner, „…q“ →
  „Nothing found“, Schliessen), Bilder z54_*; Einheitstest
  `suche_nach_rang_und_sprachen`; Suite FEHLER=0 (64 desktop alle grün nach
  Erneuern von d1_menue); beide Boards geflasht, Start 503/504 ms, Grösse
  WS 5 641 888 (90,6 %), GU 5 639 552 (92,5 %).
- [x] **Z55 Desktop anordnen (wie bei Android)** – Langer Druck auf ein
  Symbol oder Widget → „Desktop anordnen“. Der Desktop ist dann ein Raster
  aus 6 × 4 Zellen (104 × 76; Widgets 2 Zellen breit): leere Zellen
  gestrichelt, Teile gerahmt, unten der Hinweis „Ziehen: verschieben –
  Tippen: fertig“. Der Finger zieht (ganzer Desktop ist Zeichenfläche,
  Gestenerkennung unverändert); Symbol auf Symbol tauscht die beiden, ein
  Widget auf Symbole schiebt sie in die nächsten freien Zellen – schon
  während des Ziehens (Vorschau). Über den Rand oder auf ein anderes Widget
  geht nicht. Lage in der Konfiguration (`layout`), neue Programme in freie
  Zellen; passen nicht alle Programme, fallen Widgets weg, nie Symbole.
  Ohne Widgets und ohne gespeicherte Lage bleibt der alte Desktop
  (108 × 84). Mit Widgets ersetzt das Raster die Widget-Spalte (Uhr-Kachel
  dafür 72 statt 88 hoch; Akku und Wecker senkrecht mittig).
  Nachweis: `tests/anordnen.rs` per Touch (langer Druck auf Info →
  Kontextmenü → „Desktop anordnen“; Info auf Rechner gezogen → getauscht;
  Uhr-Widget nach links unten → Notizen und Musik rücken in freie Zellen,
  keine Zelle doppelt; Widget an den rechten Rand bleibt in Spalten 4–5;
  Tippen beendet ohne Programmstart; `layout` mit `rechner@0,0`, `info@1,0`,
  `w:clock@4,3`, auch `@spiel_doom` richtig gelesen), Bilder z55_*;
  Einheitstests `anordnung::tests` (3); Suite FEHLER=0 (64 desktop 187);
  Board-Fotos (Szene desktop) Guition und Waveshare zeigen das Raster mit
  Widgets, Start 507/514 ms; Guition 5 652 128 Bytes (92,7 %).
- [x] **Z56 Sperrbildschirm schöner** (Nutzerwunsch 21.12.) – ganzes Bild
  in einem Puffer (`sperrbild.rs`): Hintergrund des Desktops abgedunkelt
  (Verlauf oder eigenes Bild), grosse Uhr in Segmentziffern mit Schatten
  statt vergrösserter 8×16-Schrift, Datum doppelt gross, Akku und Wecker
  als Symbolzeile in einer Pille oben, „Entsperren“ als halbdurchsichtige
  Pille mit Schloss. PIN: runde Tasten (Pillen), Ziffern doppelt gross,
  Punkte statt Sternen (gefüllt je Ziffer, Ringe bis 4). Always-on:
  Segmentuhr grau auf Schwarz, Symbolzeile. Klingelt der Wecker, rückt die
  Uhr unter den Stopp-Knopf. `@sperre` bekommt 1536 KB (Bild + Hintergrund).
  Nachweis: `tests/sperre.rs` unverändert grün (Wisch, PIN, Stopp per
  Touch), neue Bilder z51_*; Einheitstest `sperrbild::tests`; Waveshare
  Szene „sperre“: Always-on und Sperrbild fotografiert, gesperrt →
  entsperrt im Log, keine Abstürze; Guition 5 656 432 Bytes (92,8 %).
- [x] **Z57 Review Z53–Z55** – Befunde (nur Korrektheit/Anforderungen):
  1. Dunkles Design: Taskleiste und Sperre setzen ihre Ebene erst nach dem
     ersten Zeichnen – das erste Bild war umgefärbt. Der Kern verlangt beim
     Wechsel von/zu Ebene 0 (dunkel an) ein Neuzeichnen.
  2. Anordnen: Loslassen über der Taskleiste kam nie an, der nächste Tipp
     verschob das alte Teil. Ein neuer Druck schliesst den alten Zug ab.
  3. Anordnen: ein Finger, der aus einem Fenster herüberzog, griff Symbole.
     Nur ein neuer Druck beginnt einen Zug.
  4. Malen im dunklen Design: Farbfelder umgefärbt, Leinwand nicht –
     Malen bleibt hell (`hell_bleiben`).
  5. Suche zeichnete bei jedem Ereignis neu (und las die Konfiguration):
     gezeichneten Stand merken.
  Nachweis: neuer Kern-Test `dunkel_ebene` (ohne die Änderung kein
  zweites Bild, mit ihr Ebene-1-Fenster nicht umgefärbt); `tests/anordnen.rs`
  erweitert (Zug bis über die Taskleiste, nächster Tipp schliesst ab und
  beendet); Bild z53_malen hell; Suite FEHLER=0 (64 kern 65, desktop 188).
- [x] **Z58 Wake-on-LAN** – neues Programm „Wake-on-LAN“ (Mehr
  Programme, auch über die Suche): bis 5 Geräte mit Name und MAC
  (Schlüssel `wol`), „Neues Gerät“ fragt beides ab (MAC mit „:“, „-“ oder
  ohne Trenner), „Wecken“ schickt das Magic Packet (6 × FF + 16 × MAC) per
  UDP an Port 9 – an 255.255.255.255 und die Rundsendeadresse des eigenen
  Netzes; ohne WLAN eine Meldung. „Löschen“ will zwei Tipps.
  Netzwerk-Programme (WLAN-Analyse, Netzwerk-Werkzeuge, Wake-on-LAN,
  Netzwerk-/Download-Test) stehen jetzt im Unterordner „Netzwerk...“ von
  „Mehr Programme“ – sonst bekam der Ordner eine sechste Zeile und deckte
  den Bildschirm bis oben zu (i686-Test `browser_menue` schlug fehl).
  Nachweis: `tests/wol.rs` per Touch (Start → Mehr → Netzwerk → Wake-on-LAN,
  Gerät anlegen, Magic Packet kommt beim UDP-Empfänger an, falsche MAC
  abgelehnt, Löschen mit zwei Tipps; z58_*), Suite FEHLER=0 (64 desktop 190);
  Guition 5.664.384 B (92,9 %), Desktop bereit nach 509 ms.
- [x] **Z59 Nachrichten (RSS)** – neues Programm „Nachrichten (RSS)“ (Mehr
  Programme): bis 4 Feeds als Reiter (Schlüssel `rss`, ohne Eintrag
  Tagesschau, SRF News, heise), liest RSS 2.0 und Atom (CDATA, Entitäten,
  HTML im Text entfernt, Datum kurz), Liste mit Titel und Datum, Meldung
  mit umbrochenem Text, Blättern per Pfeil oder Wischen, „Im Browser“
  öffnet den Link. „+“ legt einen Feed an („https://“ wird ergänzt), Tipp
  auf den offenen Reiter: neu laden oder entfernen. Fehler in Worten (HTTP,
  kein WLAN).
  Firmware: relative Weiterleitungen (`Location: /pfad`) lehnt ESP-IDF 5.5
  bei HTTPS ab – Tagesschau leitet so um; `update.c` merkt sich das Ziel und
  setzt es selbst (http:// bleibt verboten). Zeichen ausserhalb der
  Systemschrift (Gedankenstrich, „“, …, €) werden ersetzt. Wetter und RSS
  prüfen „kein WLAN“ über den Zustand (das gemerkte Ziel fehlte nach dem
  Verbinden beim Start).
  Nachweis: `tests/rss.rs` per Touch (Start → Mehr → Nachrichten, 12
  Meldungen, blättern, Meldung + Text blättern, ohne Browser Meldung, HTTP
  404 als Fehler, Feed über Reiter-Menü entfernt, Atom-Feed über die
  Tastatur angelegt; z59_*), Suite FEHLER=0 (64 desktop 193); Guition mit
  echten Feeds (Szene `rss`): Tagesschau 40, SRF 60, heise 60 Meldungen,
  Meldung geöffnet, 0 Abstürze, Desktop bereit nach 518 ms.
- [x] **Z60 Kalender-Termine mit Erinnerung** – Tage mit Terminen tragen
  einen Punkt; Tipp auf einen Tag zeigt seine Termine (Zeit, Titel,
  Erinnerung), „+“ legt einen an (Titel, Uhrzeit „14:30“/„1430“/„9“,
  Erinnerung keine/zur Startzeit/15 min/1 h/1 Tag vorher), „X“ löscht nach
  einem zweiten Tipp. Gespeichert in `/sys/settings/termine.txt`. Die
  Taskleiste prüft je Minute einmal (verpasste Minuten bis 10 zurück), zeigt
  die Meldung (`@notify`) und hält den Bildschirm 20 s wach.
  Nachweis: `tests/termine.rs` per Touch (Tag 21 → „+“ → „zahnarzt“, „0845“,
  „15 Minuten vorher“ → Datei `2026-12-21;08:45;15;zahnarzt`, Punkte im
  Monat; Uhr auf 08:29:58 → Meldung „Termin – Heute 08:45“, einmal;
  Löschen mit zwei Tipps, anderer Termin bleibt; z60_*), `tests/kalender.rs`
  (Wischen über die Tage) grün, Suite FEHLER=0 (64 desktop 195); Guition
  5.705.424 B (93,6 % – der Platz wird knapp, siehe Z49b), Desktop bereit
  nach 519 ms.
- [x] **Z61 Dateien über WLAN** – Programm „Dateien über WLAN“ (Mehr →
  Netzwerk): solange das Fenster offen ist, Webserver auf Port 8080; die
  Adresse `http://IP:8080/schlüssel/` steht gross im Fenster (zufälliger
  Schlüssel aus 8 Zeichen, andere Pfade 403). Ordnerseite der SD-Karte,
  Herunterladen in 16-KB-Blöcken, Hochladen per Knopf auf der Seite (PUT,
  vorhandener Name → „ (1)“, Abbruch löscht den Rest). Nur SD-Karte, kein
  „..“, nie `/sys` (Einstellungen, WLAN-Passwörter); Löschen gibt es nicht.
  Nachweis: `tests/dateiserver.rs` (Start → Mehr → Netzwerk → Dateien über
  WLAN, Ordnerseite, 70-KB-Datei herunter, 2 × hoch mit „ (1)“, Abbruch
  hinterlässt nichts, 403/400/404/411, „Beenden“ schliesst den Port; z61_*);
  Waveshare mit SD (Szene `dateiserver`, Testbuild mit festem Schlüssel,
  `werkzeuge/board/dateiserver_pruefen.py` vom PC übers WLAN, nur lesend):
  Ordnerseite 200, 3,8 MB zweimal gleich mit 550 KB/s, falscher Schlüssel
  403, „..“ 400; Guition ohne SD: verständliche 404. 0 Abstürze.
- [x] **Z62 Review Z58–Z60** – Befunde des Review-Subagenten: RSS-Datum ohne
  Absturz bei Nicht-ASCII, „<“ im Text bleibt (nur echte Tags weg), Scroll
  und alte Fehlermeldung beim Reiterwechsel/Entfernen zurückgesetzt;
  Erinnerungen holen bis 10 verpasste Minuten nach, Gemeldetes wird je
  Termin gemerkt (neuer Termin in derselben Minute, Uhr zurückgestellt),
  ungültige Tage (30.2.) fallen weg; zu lange `Location` wird nicht
  abgeschnitten befolgt.
  Nachweis: neue Fälle in den Einheitstests (`rss`, `termine`), Touch-Tests
  rss/termine grün, Suite FEHLER=0 (64 desktop 197); Guition 5.728.128 B
  (94,0 %), Desktop bereit nach 506 ms.
- [x] **Z63 Schach** – Programm „Schach“ (Spiele): eigene Engine (Brett
  als 64 Felder, alle Regeln: Rochade, en passant, Umwandlung, Matt, Patt,
  50 Züge, dreifache Wiederholung, zu wenig Material), Alpha-Beta mit
  Ruhesuche, Tiefe für Tiefe mit Knotengrenze (die UI hängt nie lange);
  Stufen Leicht/Mittel/Schwer (Tiefe 1/2/3), Spielen als Weiss oder
  Schwarz (Brett gedreht), „Zurück“ nimmt eigenen Zug samt Antwort zurück,
  Umwandlung per Menü (Dame/Turm/Läufer/Springer), gewählte Figur grün mit
  Zielpunkten, letzter Zug gelb, König im Schach rot; die Partie bleibt in
  der Konfiguration (`schach=Stufe;Farbe;FEN`).
  Nachweis: Einheitstests (Perft Startstellung 20/400/8 902/197 281,
  Kiwipete 48/2 039/97 862, Stellung 3 bis 43 238, Stellung 5 bis 62 379;
  Schäfermatt auf allen Stufen gefunden, Patt, 50 Züge, Wiederholung,
  hängende Dame wird geschlagen), `tests/schach.rs` per Touch (Start →
  Spiele → Schach, gespeicherte Partie Dh5xf7# → „Matt“, danach keine
  Züge mehr; Neues Spiel, e2 grün mit Punkt auf e4, e2–e4 und
  Computer-Antwort, gespeichert; Zurück → Startstellung; Umwandlung a7–a8
  per Menü „Springer“; „Schwarz spielen“ dreht das Brett, der Computer
  eröffnet; z63_*). Zeit am PC: Tiefe 3 höchstens 5 ms (Kiwipete).
  Board (Guition, Szene `schach`, Testbuild ohne Speichern): Stufe
  Schwer, „Schwarz spielen“ → Computer Sb1–c3 in 30 ms, e7–e5 per
  Autopilot → Sg1–f3 in 60 ms, Bild mit gedrehtem Brett, 0 Abstürze.
  Suite FEHLER=0 (64 desktop 216); Guition 5 790 128 B (95,0 %), Desktop
  bereit nach 505 ms.
- [x] **Z64 Review Z61 + Z47** – Befunde des Review-Subagenten, alle
  behoben: SX1262 Datenblatt 15.1 war vertauscht (Bit 2 von 0x0889 jetzt
  nur bei 500 kHz aus; die Nachbildung prüft das bei jedem SetTx);
  Sperre des LoRa-Busses wurde am Guition (ohne `bus_setzen`) zuerst im
  Programm-Heap angelegt → jetzt im Kern-Abschnitt; Dateiserver über die
  Socket-Schicht des Kerns (Zwangsbeenden schliesst Port und
  Verbindungen), Frist 10 s für den Anfragekopf, 15 s ohne Fortschritt,
  „Beenden“/Schliessen wirken auch mitten in einer Übertragung (Test: eine
  Gegenstelle, die nur „GET /“ schickt, hält „Beenden“ nicht auf), ein
  Lesefehler beim Herunterladen zählt nicht als gesendet; Meshtastic:
  Sendeliste höchstens 32, Knoteninfo-Antwort je Knoten höchstens alle 5
  Minuten und nur mit freier Sendezeit, `next_hop` beachtet und beim
  Weiterleiten auf 0, Routing-ACK für Direktnachrichten mit `want_ack`,
  Namen in Bytes begrenzt (39/4, an Zeichengrenzen), nach Funkfehler
  hängt das Senden nicht mehr; Firmware wartet nach NSS hoch 1 µs auf
  BUSY. Nachweis: neuer Einheitstest `mesh::regeln_aus_dem_review`,
  Touch-Tests meshtastic und dateiserver grün (Suite FEHLER=0, s. Z63).
- [x] **Z65 Review Z63 (Schach)** – Befunde des Review-Subagenten, alle
  behoben: eine Taste liess das Programm hängen (Tastenereignis nie
  abgeholt) → Tasten werden gelesen; Matt am Suchhorizont übersehen (Stufe
  Mittel schlug eine Dame und wurde matt gesetzt) → die Ruhesuche spielt im
  Schach alle Ausweichzüge und erkennt Matt; Knotengrenze schon in Tiefe 1
  → der halb gesuchte Zug zählt nicht; kaputte gespeicherte Stellungen
  (Gegner im Schach, Bauer auf Reihe 1/8, falsches e.p.-Feld, Rochade ohne
  Turm, kein ASCII) werden abgelehnt; „Zurück“ ohne eigenen Zug meldet
  „Nichts zurückzunehmen“ (sonst spielte der Computer denselben Zug
  wieder); e.p. zählt bei der Wiederholung nur, wenn der Schlag möglich
  ist; gleichfarbige Läufer sind Remis; der Verlauf wird mitgespeichert
  (`Stufe;Farbe;FEN;Anfang;Züge`, nachgespielt und gegen die FEN
  geprüft), „Zurück“ und Wiederholungen gelten auch nach dem Neustart.
  Nachweis: Einheitstest `schach::regeln_aus_dem_review`, Touch-Test
  erweitert (Schliessen/Öffnen mit Verlauf, „Zurück“ ohne eigenen Zug,
  e7–e5 auf dem gedrehten Brett getippt, Umwandlung zum Springer → Remis
  wegen Material); Suite FEHLER=0 (64 desktop 217); Guition 5 792 832 B
  (95,0 %), Desktop bereit nach 506 ms.
- [x] **Z66 Fortschritt beim Hochladen über WLAN (Nutzer 21.12.)** –
  „Dateien über WLAN“: im Fenster am Gerät Balken mit Prozent, Bytes und
  Tempo während Hoch- und Herunterladen; auf der Webseite im Browser ein
  Fortschrittsbalken je Datei (XHR `upload.onprogress`, „Datei i von n“).
  Nachweis: `tests/dateiserver.rs` – Seite enthält Balken und
  `upload.onprogress`; 400 KB langsam in 20 Stücken hochgeladen, der
  Fortschritt steht zwischendurch bei 30–80 % (Bild z66_fortschritt:
  „Receiving: gross.bin“, Balken, „49 % - 191.8 KB / 390.6 KB - 166 KB/s“),
  Datei danach vollständig, Anzeige wieder weg.
- [x] **Z67 Sperre wie bei Windows (Nutzer 21.12.: „nach z. B. 3 min
  ausgeloggt, nach 5 min Always-on, konfigurierbar“)** – Einstellungen →
  Energie: „Sperren nach“ (Aus, 1, 3, 5, 10, 30 min ohne Berührung; der
  Bildschirm bleibt dabei an und zeigt den Sperrbildschirm), „Bildschirm
  aus / Always-on nach“ (wie bisher), Ruhezustand; Always-on und PIN wie
  bisher. Dazu „Sperren“ im Startmenü (System...), damit man jederzeit in
  den Sperrbildschirm kommt. Die Firmware meldet die Zeit ohne Eingabe
  (`leerlauf`), der Desktop sperrt.
  Nachweis: `tests/energie.rs` – „3 min“ getippt → ini `lock_after=180`,
  `lock=1`; `leerlauf(179)` nicht gesperrt, `leerlauf(180)` gesperrt (Bild
  z67_gesperrt), Entsperren getippt; „Jetzt sperren“ getippt → gesperrt;
  „Aus“ → `lock=0`, `leerlauf(10000)` sperrt nicht; Startmenü → System... →
  „Lock“ (neues Schloss-Symbol 132) getippt → gesperrt (Bilder z67_energie,
  z67_menue, p5_energie, z51_einstellungen neu: drei Zeilen mit
  Beschriftung, Ruhezustand blass bei Always-on). Guition, Szene
  `sperre_zeit` (sperren nach 20 s, Always-on nach 45 s, nur Testbuild):
  „20 s ohne Berührung – gesperrt“ bei 22,2 s, Hintergrundlicht aus /
  Always-on bei 47,2 s, Bilder gesperrt + Always-on, 0 Abstürze; danach
  normale Firmware, Desktop bereit 518 ms. Suite FEHLER=0 (desktop 217).
- [x] **Z69 Review Z66 + Z67** – Subagent prüfte den Diff (nur Korrektheit
  und Anforderungen): keine blockierenden Fehler. Behoben: Leerlauf-Sperre
  versucht nur einmal je Leerlauf-Phase (kein Wiederholen jedes Bild,
  wenn `@sperre` nicht startet) und sperrt auch nach einem Absturz von
  `@sperre` wieder (prüft, ob es läuft, statt nur `GESPERRT`);
  Fortschrittsfeld überdeckt den Stop-Knopf nicht mehr und räumt die alte
  Fehlerzeile weg; Prozent höchstens 100, wenn eine Datei beim Senden
  wächst; Browser: kein NaN bei 0-Byte-Dateien, Hochladen-Knopf während
  des Hochladens gesperrt, Text „Datei i/n“ sofort. Nachweis: Tests
  dateiserver, energie, sperre grün, Bild z66_fortschritt neu
  (Stop-Knopf frei).
- [x] **Z70 QR-Code für „Dateien über WLAN“ (Idee aus der Liste vom
  21.12., „logischste Wahl“ laut Nutzer-Ziel)** – Knopf „QR-Code“ neben
  „Beenden“ (nur mit WLAN): grosser QR-Code der Adresse zum Scannen mit
  der Handy-Kamera, daneben Adresse und Zähler; „Adresse“ schaltet
  zurück. Eigener Encoder `desktop/src/qr.rs` (ISO/IEC 18004, Byte-Modus,
  Fehlerkorrektur L, Versionen 1–5, Maske nach Strafpunkten), keine neue
  Abhängigkeit. Nachweis: Unit-Tests – Formatbits = Normtabelle (L, Masken
  0/1/4/6/7), Reed-Solomon = bekanntes Beispiel „HELLO WORLD“ 1-M,
  Aufbau und Versionsgrenzen (17/18/106/107 Byte); `tests/dateiserver.rs`
  tippt „QR-Code“ und vergleicht jedes Modul samt Ruhezone im
  Bildschirmfoto mit dem Encoder. Unabhängig geprüft: Im Review schrieb
  ein Prüfer nur nach der Norm einen Decoder in Python; er liest aus den
  Bildschirmfotos (hell, dunkles Design, während einer Übertragung) die
  richtige Adresse. Scan mit einer echten Handy-Kamera: steht aus.
- [x] **Z71 Benachrichtigungen lagen aufeinander** – beim Lauf für Z70 fiel
  `tests/notify_plaetze.rs` einmal durch. Nachgestellt (300 statt 3
  Durchgänge): dreimal rot nach 0,06–0,45 s, beide Meldungen bei y = 256.
  Ursache: `kern::liste()` führt beendete Programme weiter, bis der Kern
  sie aufräumt; `@notify` hielt ihre Plätze deshalb für belegt, neue
  Meldungen rutschten bis an den unteren Rand und lagen dort aufeinander.
  Ausserdem las es die Liste vor der Sperre (eine eben belegte Meldung
  konnte ihren Platz verlieren). Behoben: `endet` zählt als frei, Liste
  erst unter der Sperre. Nachweis: Test mit 300 Durchgängen (prüft auch,
  dass es die obersten beiden Plätze sind) fünfmal grün.
- [x] **Z72 Internetradio (Idee aus der Liste vom 21.12.)** – MP3-Sender
  (Icecast/Shoutcast) über HTTP mit Titelanzeige aus dem Strom, Puffer,
  automatischem Neuverbinden; Sender hinzufügen/entfernen, Lautstärke;
  läuft minimiert und bei dunklem Bildschirm weiter. Der Umrechner auf die
  Ausgaberate ist mit dem Musikplayer gemeinsam (`musik::Wandler`).
  Nachweis: Unit-Tests (Adressen, Umleitung, Senderlisten, Antwortkopf,
  Titel in UTF-8/Latin-1, Metadaten und HTTP-Stücke in jeder Häppchengrösse,
  Versuche); `tests/radio.rs` per Touch gegen einen eigenen Sender:
  Startmenü → Netzwerk → Radio, Umleitung, Titel, Ton gemessen, Abriss
  und neu verbunden, .m3u, Fehler (AAC, MP2, 404, Umleitung im Kreis, Kopf
  ohne Ton), Sender entfernen und hinzufügen, Fenster zu (Bilder z72_*).
  Guition, Szene `radio` (SRF 3, WLAN mit einem Balken): erster Lauf mit
  zwei Aussetzern (Vorrat zu knapp), nach grösserem Vorlauf 85 s ohne
  Aussetzer, 22 051 Frames/s (Soll 22 050), Vorrat 89–111 KB auch bei
  dunklem Bildschirm, 0 Abstürze. Firmware Guition 5 851 904 B (96,01 %).
- [x] **Z73 Review Z70–Z72** – Subagent, nur Korrektheit und Anforderungen.
  Behoben: QR-Code war im dunklen Design hell auf dunkel (jetzt als Bild
  gezeichnet); der Fortschritt aus Z66 übermalte QR-Code und Knopf (steht
  jetzt daneben), der Knopf wirkt nach der Übertragung; Fehlerzeile lag
  unter den Knöpfen. Radio: MP2-Sender pufferten endlos (jetzt Fehler);
  Server, die nur kurz Ton schicken, wurden ohne Ende neu verbunden (jetzt
  fünf Versuche mit 0/2/4/8/16 s, zurückgesetzt erst nach 10 s Ton); ohne
  WLAN wartet das Radio, statt aufzugeben; Senderliste blättert per
  Wischen; „Abbrechen“ beim Namen bricht ab (auch bei den Nachrichten);
  Senderliste eines Servers, der offen hält; Umleitung mit Adresse in der
  Abfrage; Längengrenze für Adressen. Dabei gefundene ältere Fehler im
  Musikplayer: Wischen über der Titelliste tat nichts (Ereignismaske
  fehlte, `tests/musik_blaettern.rs` vorher rot), WAV mit 96/192 kHz
  konnte abstürzen (Unit-Test `wandler_alle_raten`).
  Suite Z70–Z73: FEHLER=0 (64 Bit: kern 65, kolibri 24, desktop 229,
  pudding-core 56, netsurf 74; i686: kern 65, kolibri 29, desktop 14,
  netsurf 84).
- [x] **Z74 Platz im Abbild ohne neue Partitionen** – die OS-Plätze sind zu
  96 % voll (Guition 5 851 904 von 6 094 848 B), Z49b (neu partitionieren)
  braucht den Nutzer. Gemessen mit `nm` am fertigen Abbild: `utf8proc`
  295 KB (nur für internationale Domains; QuickJS hat dieselben
  Unicode-Tabellen), Zeichennamen von HTML 232 KB (Knoten zu 20 statt 10
  Byte), JS-Vorspann 82 KB als Klartext. Umbau: `utils/idna.c` über QuickJS
  (`c/qjs/quickjs-amalgam.c`; Gegenprobe zu utf8proc für jedes Zeichen am
  PC), Zeichentabelle gepackt, Vorspann mit zlib.
  Nachweis: Guition 5 851 904 → 5 366 032 B (−485 872 B, 96,01 % →
  88,04 %). Gegenproben am PC: Virama, Kategorie M und Normalform C für
  jedes in utf8proc zugeteilte Zeichen gleich, dazu 300 000 Zufallsfolgen
  (`unicode_wie_utf8proc`); alle Namen, Anfänge und falschen Zeichen der
  Zeichentabelle gleich (`zeichennamen_wie_original`); Domains mit
  zerlegten Umlauten, Hangul, Kyrillisch (`urls_wie_im_browser`). netsurf
  77 (64 Bit) und 87 (i686) grün. Board: en.m.wikipedia.org in 11,3 s,
  0 Abstürze; Szene `browser_js` zeigt „JS/7/14/21/x/1“ (Vorspann und
  normalize() am Gerät), Hacker News mit JavaScript 6,4 s. Suite
  FEHLER=0. Weitere Reserve, nicht genutzt: `-Os` für die übrigen
  NetSurf-Dateien (gemessen an 479 davon: −110 KB).
- [x] **Z75 Fernbedienung (Idee, 22.12.)** – Programm unter Netzwerk:
  Solange es läuft (auch minimiert), zeigt ein Browser im selben WLAN den
  Bildschirm des Geräts und bedient ihn mit Maus, Finger und Tastatur.
  Adresse mit Zufallsschlüssel und QR-Code wie „Dateien über WLAN“, neu bei
  jedem Start; Sperrbildschirm und PIN gelten auch dort. WebSocket,
  übertragen werden nur geänderte Streifen (`desktop/src/fern.rs`,
  `fern.html`); ferne Tipps laufen durch dieselbe Gestenerkennung.
  Nachweis: Unit-Tests (Handschlag und Rahmen nach RFC 6455, 400
  Zufallsänderungen kodiert und dekodiert, Klick kürzer als ein Bild);
  `tests/fern.rs` spielt den Browser (Bild gleich dem Bildschirm, Startmenü
  und Rechner per Fernklick und Ferntastatur, zweiter Browser löst ab,
  Abriss mit gehaltenem Finger, falscher Schlüssel 403, Beenden). Mit einem
  echten Browser (Chromium) am PC: Fenster minimiert und verschoben,
  „Hallo vom PC! Grüezi äöü“ in die Notizen getippt, Handy-Ansicht; dabei
  gefunden: Text aus IME, toten Tasten und Handy-Tastaturen kam nicht an
  (jetzt über ein Eingabefeld). Guition (Szene `fern`, `fern_pruefen.py`):
  ganzer Bildschirm 14 KB, Startmenü 18 KB, Klick bis Bild im Mittel
  387 ms, höchstens 457 ms (davon je Bild lesen 27, vergleichen 29, senden
  26 ms), in Ruhe 0 Bytes, 0 Abstürze; Firmware 5 383 792 B (88,33 %).
  Waveshare: Klick bis Bild 475 ms, 0 Abstürze, 5 391 952 B (86,60 %);
  Radio dort ohne Aussetzer (Pausen nur, während das Bildschirmfoto über
  die serielle Leitung geht).
- [x] **Z76 Review Z75** – Subagent mit Schwerpunkt Sicherheit: Zugriff nur
  mit Schlüssel, Handschlag, Rahmen und Bildformat (Seitencode gegen 1560
  Zufallsbilder) in Ordnung. Behoben: Verschwand der Browser mit
  gehaltenem Finger (WLAN weg, Programm beendet), blieb der Finger liegen
  und das Gerät war per Touch nicht mehr bedienbar (jetzt Lebenszeichen
  alle 0,5 s, nach 2,5 s losgelassen; wer am Gerät tippt, hat Vorrang);
  Heap reichte beim Browserwechsel mit Foto nicht sicher; langer
  eingefügter Text verlor Zeichen; Fernklicks im Touchpad-Modus trafen
  daneben; halb gezeichnete Fenster; stumme Verbindungen hielten das Bild
  3 s auf; kleine Pakete verzögert (Nagle); Rad und zweiter Finger;
  Löschen auf Handy-Tastaturen. Dazu älter, auch „Dateien über WLAN“:
  „Beenden“ wirkte während einer Übertragung nicht, solange ein
  Neuzeichnen anstand. Alle Fälle in `tests/fern.rs`. Suite FEHLER=0
  (64 Bit: kern 65, kolibri 24, desktop 234, pudding-core 56, netsurf 77;
  i686: kern 65, kolibri 29, desktop 14, netsurf 87).
- [x] **Z77 Interner Speicher übersteht Reset und Stromausfall** – am
  22.12. war auf dem Waveshare die Ersteinrichtung wieder offen. Abbild der
  Partition `daten` ausgewertet (nur gelesen): Ordner `SETTINGS` und beide
  FAT-Kopien bestehen aus gelöschten Sektoren (0xFF), 16 gültige alte
  Fassungen der Einstellungen liegen noch im Flash (neueste kurz vor einem
  Flash-Vorgang). Ursache: FATFS überschreibt einen 4-KB-Sektor durch
  Löschen und Schreiben; ein Reset dazwischen (espflash, Stecker) lässt ihn
  leer. FATFS liest nur FAT 1 und spiegelt sie nach FAT 2 – eine leere FAT 1
  zerstört so auch die zweite. Meldung „No space left“ im Log war die Folge.
  (a) Gerät reparieren (FAT und Ordner am PC aus dem Abbild
  rekonstruieren, nur diese Sektoren schreiben, Sicherung liegt lokal) –
  **erledigt 22.12.**: 5 Sektoren geschrieben und zurückgelesen, alle
  Dateien heil (Doom-WAD mit bekannter SHA-1, Einstellungen mit gültiger
  Prüfsumme), 11,9 MB frei statt 0; Log „Ersteinrichtung: schon erledigt“,
  Lautstärke 10 wie vorher.
  (b) Jeder einzelne Sektor wird über ein Journal geschrieben (freie
  Sektoren zwischen `otadata` und `esp32os_a`), beim Start nachgeholt;
  Logik als Rust-Modul mit PC-Test, der nach jedem Schritt den Strom
  abschaltet. (c) leere FAT-1-Sektoren beim Start aus FAT 2 holen.
  (d) Uhrzeit alle 10 min ins NVS statt in die Einstellungsdatei (weniger
  Schreiben). (e) Board-Lauf mit harten Resets während des Speicherns
  (Testbau `ESP32OS_SCHREIBLAST`, `werkzeuge/board/reset_lauf.py`).
  **Stand 22.12.:** (b) `kern/src/journal.rs` + `daten_journal.c`; PC-Test
  mit Stromausfall nach jedem Schritt, auch ein zweites Mal beim Nachholen,
  Gegenprobe ohne Journal geht kaputt. (c), (d) umgesetzt.
  (e) Guition, harte Resets zu zufälligen Zeiten, laufendes Speichern:

  | Lauf | Resets | Journal nachgeholt | Fehler |
  |---|---|---|---|
  | vor den Korrekturen | 6 + 75 + 75 | 6 + 41 + 38 | 2 (Stand um 1 zurück) |
  | libini korrigiert | 90 + 90 | 43 + 38 | 0 |
  | mit Freigabe verlorener Cluster | 60 | 30 | 0 |

  | nach der Prüfung überarbeitet, 29 davon beim Start | 150 | 43 | 0 |
  | endgültiger Code, 21 davon beim Start | 120 | 41 | 0 |

  Danach beide FATs gleich, alle Dateien heil, Ersteinrichtung blieb
  erledigt. Zwei Funde daraus: (f) Brach der Strom zwischen den beiden
  Umbenennungen ab, überschrieb das nächste Speichern die neueste Fassung
  (`.neu`) zuerst – jetzt wird die Umbenennung nachgeholt (Test in
  `kolibri/tests/libini.rs`). (g) Abbrüche liessen Cluster belegt zurück,
  die zu keiner Datei gehören (nach 156 Resets 36 von 181, nach 336 dann
  114) – `kern/src/fat_verlorene.rs` gibt sie beim Start frei, bei jeder
  Unstimmigkeit ändert es nichts (am Guition 86 freigegeben; Abbilder
  gegengeprüft: gleiche Zahl wie `fat_lesen.py`, das beschädigte Abbild
  des Waveshare bleibt unberührt).
  (h) Zwei Prüfungen durch Subagenten. Behoben, erste: `freigeben` hätte bei
  einer nur halb geschriebenen Dateitabelle Cluster echter Dateien
  freigegeben (jetzt: Kette gegen Dateigrösse, beide Kopien gleich, Ordner
  beginnt mit „.“, nichts hinter dem Ordnerende; Test bricht das Schreiben
  der Tabelle an 512 Stellen ab); ein offener Satz konnte nach einem
  Zwischenspiel einer älteren Version über Neueres geschrieben werden
  (jetzt mit dem Umzugszähler des Verschleissausgleichs, nur der neueste
  Satz je Ziel, Journal vor dem Umschalten zu Doom/Quake nachgeholt, beim
  Aufspielen von `daten` gelöscht); Heilen und Freigeben selbst über das
  Journal; Plätze werden gegengelesen und bleiben, solange ihr Satz offen
  ist; nur noch Dateitabelle 1 und Ordner über das Journal (Verschleiss);
  Uhr im NVS vor dem alten Wert, Speicherfehler gemeldet. Zweite: Heilen
  prüft die Übereinstimmung mit der Kopie. Dabei gefunden:
  `build_flash.sh` schrieb Doom und Quake am Guition an Adressen der alten
  Partitionstabelle (behoben).
  Verschleiss: gemessen rund 7,6 Journal-Sektoren je Speichern einer
  Einstellung (2293 bei 303 Ständen und 150 Resets), danach die Datei in
  einem Zug statt in zwei Hälften geschrieben. 13 Plätze zu 100 000
  Löschungen reichen so für über 170 000 Speichervorgänge; ein abgenutzter
  Platz fällt beim Gegenlesen auf und wird übersprungen.
- [x] **Z78 Sicherung auf die SD-Karte** (22.12., Folge aus Z77: gegen
  Verlust hilft nur eine Kopie ausserhalb des Geräts) – Einstellungen →
  Speicher: „Jetzt sichern“, „Zurückholen...“ (zweiter Tipp bestätigt, dann
  Neustart), „Automatisch“ (Standard aus; nur bei Änderungen, alle 6 h);
  die Ersteinrichtung bietet eine vorhandene Sicherung an. Eine Datei
  `ESP32-OS/Sicherung/einstellungen.esb` mit Prüfsummen, die vorige als
  `.alt`. Drin: Einstellungen, Termine, Hintergrund, Lesezeichen,
  Spielstände. Nicht drin: WLAN-Passwörter, PIN, Cookies, Verlauf. Dazu
  gilt eine gelöschte (0xFF) Einstellungsdatei nicht mehr als „alte Datei
  ohne Prüfzeile“ (verdeckte die heile `.bak`).
  Nachweis: `desktop/tests/sicherung.rs` (Touch, Sicherung an jeder 997.
  Stelle beschädigt, PIN bleibt, gescheiterte Datei, zu wenig Platz,
  ärmere Fassung verdrängt die gute nicht); Guition-Szene `sicherung`
  22.12.: gesichert, zurückgeholt, Neustart, 0 Abstürze (keine SD-Karte im
  Gerät – ein Ordner im internen Speicher spielt die Karte).
- [x] **Z79 Bilderrahmen** (22.12.) – Always-on hat drei Stufen: aus, Uhr,
  Fotos. Fotos: jede Minute das nächste Bild aus `ESP32-OS/Fotos` (sonst
  `Fotos`, `Bilder`, `Pictures`, `DCIM`) der SD-Karte, Uhr klein unten
  links, Licht auf halber Helligkeit; ohne Bilder bleibt die Uhr auf
  Schwarz. Laden in einem eigenen Programm (`@fotos`), damit das Sperrbild
  klein bleibt. Nachweis: `desktop/tests/fotorahmen.rs`; Guition-Szene
  `bilderrahmen` 22.12.: zwei Fotos im Minutenwechsel, Aufwecken zeigt das
  Sperrbild, 2,8 MB PSRAM frei, 0 Abstürze.
- [x] **Z80 Sperrbild mit Wetter und nächstem Termin** (22.12.; der Wunsch
  vom 20.12. nannte „nächster Wecker/Termin“, der Termin fehlte noch) –
  Termin von heute oder morgen unter Uhr und Datum, auch im Always-on und im
  Bilderrahmen; mit PIN nur die Uhrzeit, ohne Titel. Wetter in der
  Statuszeile, wenn das Widget an ist. Nachweis: `termine.rs`
  (`naechster_fuers_sperrbild`), Bilder `z51_*`, `z79_*`.
- [x] **Z82 Browser: „Lädt …“ blieb stehen** (22.12., gefunden durch einen
  wackligen Test, 1 von 90 Läufen) – Baute ein Skript die Seite um, während
  ein Bild noch auf die erste Antwort seines Servers wartete, zählte das
  alte Bild für immer als offen: Die Seite wurde nie fertig gemeldet, die
  Leiste oben blieb (`c/neu_layout.c`, `objekte_freigeben`). Jetzt zählt
  alles ausser fertigen Bildern ab, und nach dem Umbau wird geprüft, ob die
  Seite damit fertig ist. Nachweis: `umbau_mit_wartendem_bild` und
  `umbau_entfernt_wartendes_bild` (ohne Behebung schlägt der erste jedes
  Mal fehl), NetSurf-Suiten 79 (64 Bit) und 89 (i686) grün.
- [x] **Z81 Neue Oberfläche (Nutzer 22.12.: „Setze mehr Fokus auf das UI.
  Ich möchte wirklich ein sehr gutes UI haben.“)** – Verlauf der
  Entscheide: drei erste Entwürfe „zu vibecoded“ → **Liquid Glass**;
  Symbole „Klarglas“ verworfen → einfache Formen (Material Icons) auf dünner
  klarer Kachel; alles soll frei wählbar sein, auch „oldschool, so wie es
  früher war“; und am Schluss klar getrennt: der alte Stil heisst
  **„KolibriOS“** (Kolibri, Name, alte Symbole, Vorgabe am Gerät), alle
  anderen Stile tragen Logo und Namen von **ESP32-OS**.
  - Kern: geglättete Schrift (Inter, JetBrains Mono; `glatt.rs`,
    `packen.rs`, `werkzeuge/schrift_bauen.py`), Glas mit Brechung am Rand
    (`glas.rs`), Farben je Stil und Design (`thema.rs`), runde Fenster mit
    Schatten, Aufleuchten beim Antippen, Einblenden neuer Fenster
    (abschaltbar), Schwung beim Wischen.
  - Desktop: Startmenü als Raster mit Ordnern, schwebende Taskleiste,
    Schnelleinstellungen (`schnell.rs`), Sperrbild, Tastatur, Einstellungen
    mit Seitenleiste und „Personalisieren“ (Stil, Design, Glas,
    Animationen, 9 Akzentfarben, 7 Symbolsätze, 5 neue Hintergründe je hell
    und dunkel, Verläufe, eigenes Bild, Widgets).
  - Alle Programme auf gemeinsame Bausteine umgestellt (`kolibri/src/ui.rs`),
    auch PasswordGen und TinyHashView. Minenfeld hat neu die Stufe „Leicht“.
  - Stil „KolibriOS“: `desktop/src/alt.rs`, `alt/` – Oberfläche, Fenster,
    Dialoge, Einstellungen, Sperrbild wie in 11b3ca2; nur das
    Wetter-Symbol ist neu.
  - Umfang: Bilder und Schriften gepackt, NetSurf mit -Os übersetzt (Layout,
    Zeichnen und Zerleger bleiben -O2), Zeichennamen (116 → 27 KB) und
    IDNA-Tabellen (40 → 5 KB) dichter gepackt.
  - Nachweis: alle Tests (787 ok, FEHLER=0), rund 240 erneuerte
    Erwartungsbilder einzeln angesehen; Guition 36 + 16 min durch alle fünf
    Aussehen und alle Programme, 591 Programmstarts, kein Neustart
    (`docs/nachweise/z81/guition_dauerlauf.txt`). **Berichtigung 23.12.:**
    Hier stand „0 Abstürze“, das war falsch. Die Auswertung suchte
    „abgestürzt“, im Protokoll steht „ABSTURZ: Programm …“: In den beiden
    Läufen endeten 23 Programme mit vollem Speicher (Einstellungen 11,
    Taskleiste 9, Rechner 2, Kalender 1) – behoben in Z112. Fotos vom Gerät
    `docs/nachweise/z81/guition_stile.jpg`. Umfang: Waveshare 5.932.800 B,
    Guition 5.928.112 B (97,3 % seines Platzes).
  - Übergänge (Nutzer 22.12.: „animationen hatt es keine oder ?“,
    `kern/src/abgang.rs`): Das alte Bild liegt über dem neuen und blendet
    aus – beim Schliessen, Minimieren, nach einem Tipp, der die Seite ändert
    (halb gezeichnete Seiten sind nie zu sehen), und beim Wechsel von Stil,
    Design oder Hintergrund über den ganzen Schirm. Die Programme selbst
    kennen das nicht. Am Guition 3–15 Stufen je Übergang, im Mittel 46
    Bilder/s (vor dem Beschränken auf den geänderten Teil 40). Schneller
    gezeichnet: Fensterschatten 13,7 → 3,7 ms, Fenstergrund 44 → 29 ms.
- [x] **Z85 Glas-Insel** (Idee nach „meh, finde ich nicht so cool“ zur
  ersten Liste: Game Boy, zweiter Bildschirm usw.) – Musik, Radio, Timer
  und Übertragungen im Hintergrund als Pille in der Taskleiste; ein
  Tipp öffnet eine Karte mit Tasten (Wischen zeigt auch hier die
  Übersicht; am Gerät ging je nach Fingerlage mal das eine, mal das andere auf) (`desktop/src/insel.rs`,
  `kern::fenster::knopf_druecken`). Test `desktop/tests/insel.rs`.
  Nachweis Board (Guition, 22.12.): Timer als Pille, Karte per Tipp, Pause
  hält den Timer an (`docs/nachweise/z81/guition_insel_uebersicht_karte.jpg`,
  `guition_neu_log.txt`).
- [x] **Z86 App-Übersicht** – Wischen von der Taskleiste nach oben oder „+N“:
  alle Fenster als Karten, antippen, wegwischen, alle schliessen
  (`desktop/src/uebersicht.rs`, `kern/src/vorschau.rs`). Test
  `desktop/tests/uebersicht.rs`. Nachweis Board: fünf Fenster als Karten,
  Karte angetippt, alle geschlossen (dieselben Dateien).
- [x] **Z87 Musik und Radio auf dem Sperrbildschirm** bedienen
  (`sperre.rs`). Test in `insel.rs`. Nachweis Board (Szene
  `sperrradio`): SRF 3 spielt gesperrt, Pause, weiter, nächster Sender,
  nach dem Entsperren läuft es weiter; 0 Abstürze
  (`docs/nachweise/z81/guition_sperre_radio.jpg`).
- [x] **Z88 WLAN-Karte** – Reiter „Karte“ der WLAN-Analyse: Wände mit dem
  Finger, Tipp misst das Signal an der Stelle, Farben dazwischen, gespeichert
  (`desktop/src/wlankarte.rs`). Während der Messung fragt der Treiber den C6
  alle 0,35 s statt alle 3 s. Test `desktop/tests/wlananalyse.rs`.
  Nachweis Board: zwei Messungen mit −73 dBm eingezeichnet, danach
  zurückgenommen (dieselben Dateien).
- [x] **Z89 Widget „Nächster Termin“** auf dem Desktop (heute oder morgen,
  Tipp öffnet den Kalender) und einmaliger Hinweis auf die App-Übersicht
  beim zweiten Fenster. Tests `widgets.rs`, `uebersicht.rs`. Die
  Glas-Insel lässt sich unter „Personalisieren“ abschalten.
- [x] **Z90 Mitteilungen** – Meldungen verschwanden nach 4 s für immer. Die
  letzten 20 stehen jetzt in den Schnelleinstellungen (blättern, löschen),
  ein Punkt bei der Uhr zeigt Ungelesenes (`notify.rs`, `schnell.rs`).
  Test `desktop/tests/mitteilungen.rs`. Nachweis Board: Meldung und Punkt
  bei der Uhr (dieselben Dateien).
- [x] **Z91 Uhren für den Sperrbildschirm** – sechs zur Wahl (Sperre &
  Energie): Kräftig (wie bisher), Schlank, Zeiger, Ring, Gestapelt, In
  Worten; auch in der Always-on-Anzeige. Die runden und gestapelten stehen
  gross links, Datum, Karte und Knopf rechts daneben
  (`desktop/src/uhrstile.rs`, ini `lock_clock`). Test `uhrstile.rs`.
  Nachweis Board: `docs/nachweise/z81/guition_uhren_monatsblatt.jpg`
  (Auswahl, Zeiger, Ring, Gestapelt, In Worten; 0 Abstürze).
- [x] **Z92 Monatsblatt als Widget** – zwei Zeilen hoch, heute hinterlegt,
  Tage mit Terminen farbig, Tipp öffnet den Kalender; aus, bis man es
  einschaltet (`widgets.rs`, `anordnung.rs`). Test `widgets.rs`,
  `monatsblatt_zwei_zeilen`. Nachweis Board: dieselbe Datei (einschalten,
  Desktop, Tipp öffnet den Kalender).
- [x] **Z93 Platz auf dem Guition** – das Abbild füllte 97,3 % seines
  Platzes. Versucht: Desktop-Programme mit `opt-level = "z"` (−250 KB) –
  verworfen, das Auspacken der Symbole dauerte 598 statt 323 ms. Stattdessen
  steht der gemeinsame Teil der Zeichenaufrufe nur noch einmal im Abbild
  (`mit_fenster_dyn`, `mit_faden_dyn`, `malen_dyn` in `kern/src/sys.rs`).
  Nachweis: 5.813.088 B = 95,4 % mit Z91–Z95 und den Messhilfen.
- [x] **Z94 Akzentfarbe automatisch** – die der neun festen Farben, die am
  besten zum Hintergrund passt, auch zum eigenen Bild
  (`desktop/src/akzent.rs`, ini `accent=auto`); Vorgabe in den neuen
  Stilen, solange niemand eine Farbe gewählt hat. Tests `farbe_zum_bild`,
  `motive`, `einstellungen.rs`. Nachweis Board:
  `docs/nachweise/z81/guition_akzent.jpg` (drei Bilder, hell und dunkel).
- [x] **Z95 Tempo** (Nutzer 22.12.: „es fühlt sich sehr laggy an, kannst
  du das noch optimieren?“) – gemessen am Guition mit der Szene `bedienen`
  und neu `oeffnen` (Autopilot `!zeiten`: Dauer je Fenster, je Zeile im
  Quelltext, und wer auf wen wartet).
  - Ursachen: Jeder Rollschritt zeichnete das ganze Fenster in Sprüngen von
    12 Punkten; jeder Tipp Titelleiste und Taskleiste; ein Tipp wartete
    80 ms aufs Loslassen; Glas und Symbole entstanden jedes Mal neu; und
    solange ein Programm zeichnete, war die ganze Fensterwelt gesperrt –
    Bild und Finger standen still.
  - Behoben: Rollen punktgenau und nur im rollenden Teil (`sys::rollen`),
    Fensterglas, Glasflächen, Fensterrahmen, Symbole und Startmenü fertig
    gemerkt (`kern/src/glas.rs`), kürzere Übergänge. Jedes Fensterbild hat
    seine eigene Sperre (`Fenster::buf`): `malen` und das Anlegen eines
    Fensters laufen ohne die der Welt. Die Netzsuche läuft nebenher, die
    Einstellungen bleiben bedienbar. Ausgegeben werden nur die geänderten
    Spalten jedes Streifens (`present::Geaendert`), vorher die ganze Breite.
  - Messfalle: Drei Läufe waren mit den Testeinstellungen der Shell
    (`CARGO_PROFILE_RELEASE_OPT_LEVEL=1`) gebaut, die Bildausgabe brauchte
    30 statt 12 ms; ihre Werte zählen nicht. `bauen_flashen.ps1` entfernt
    diese Variablen jetzt selbst.
  - Tests: `kern/tests/eigene_sperre.rs` (mit der alten Sperre wartete der
    Finger 397 ms, jetzt nicht mehr), `desktop/tests/wlan_suche.rs`,
    `game/tests/cpu_drehen.rs` (nur geänderte Spalten = ganzes Bild).
  - Review-Subagent über den Diff: keine gegenseitige Blockade, keine
    vertauschte Reihenfolge der Sperren, keine Bildfehler; zehn kleinere
    Befunde, alle behoben (Raster der Pixelschrift in Notizen, Speicher der
    Netzsuche, aufgeschobene Titelleiste in der App-Übersicht, verdecktes
    Klangbild, Kante der runden Marke, Schreibmarke bei Fernbedienung,
    verlorener Bereich des Pinsels, Leeren der Verzögerung, Semaphor,
    Glasspeicher frei, bevor ein Programm abgelehnt wird).
  - Nachweis Guition (je Schritt im Mittel, vorher → jetzt): Einstellungen
    rollen 164 → 28 ms, Seite wechseln 151 → 20 ms, Rechnertaste 68 → 1 ms,
    Startmenü wieder öffnen rund 380 → 65–71 ms, Dateiliste rollen 21 →
    5–9 ms, Einstellungen öffnen 363 → 97 ms, Dateien öffnen 332 → 150 ms.
    Nur die eigene Sperre je Fenster: Bild wartet zusammen 2383 → 665 ms,
    längster Stillstand 69 → 35 ms; ein ganz neues Bild 15,7 → 13,6 ms.
    0 Abstürze in allen Läufen. Das erste (kalte) Öffnen eines Programms
    dauert weiter 125–140 ms.
  - Nachtrag 23.12.: Malen zeichnete bei jedem Tipp auf Farbe oder Werkzeug
    das ganze Fenster samt Bild neu; jetzt nur die Leiste, 243 → 4 ms.
    Farbbilder werden zeilenweise statt punktweise gemalt
    (`grafik::Zeichner::bild`).
- [x] **Z96 Klangbild** – in Musik und Radio laufen Wellen vom Startknopf
  nach aussen, aus dem echten Ton: `kern::ton::lauschen` liest, was gleich
  gespielt wird, 1024 Werte, schnelle Fourier-Transformation, 12 Bänder von
  60 Hz bis 9 kHz, höchstens 25 Bilder je Sekunde und nur, solange man das
  Fenster sieht (`desktop/src/klangbild.rs`). In der Glas-Insel bewegt sich
  statt der Note die Marke. Aus, wenn Animationen aus sind, und im Stil
  „KolibriOS“. Test `ton_im_richtigen_band`. Nachweis Board:
  `docs/nachweise/z81/guition_klangbild.jpg` (Radio, Insel, Karte).
- [x] **Z97 Schreiben in glatter Schrift** – Notizen: glatte Schrift,
  Umbruch an Wortgrenzen, ein Tipp setzt die Schreibmarke dorthin (vorher
  stand sie immer am Ende), Wischen rollt lange Texte (vorher ging das gar
  nicht) (`desktop/src/textsatz.rs`). Suche, Namen und Passwörter ebenso
  (`boxlib.rs`, hohe Felder); ein Passwort verrät auch seine Breite nicht.
  Zeichen, die die glatte Schrift nicht hat (Kyrillisch), und der Stil
  „KolibriOS“ behalten die Pixelschrift. Tests `umbruch_und_stelle`,
  `feld_glatt.rs`, `notizen.rs`. Nachweis Board: Notiz über die
  Bildschirmtastatur getippt und gespeichert
  (`docs/nachweise/z81/guition_schreiben_zurueck_menue.jpg`).
- [x] **Z98 Waveshare: geglättetes Verdoppeln** – das Bild (640 × 360) kam
  hart verdoppelt aufs Panel (1280 × 720), Schrift und Rundungen treppig.
  `present::drehen_verdoppelt_glatt` mischt nur schräge Kanten, gerade
  Kanten und Flächen bleiben scharf; im Stil „KolibriOS“ wie bisher. Test
  `glatt_verdoppelt`. Nachweis: Zeit je halbes Bild gemessen, hart 9,1 ms,
  glatt 19,6 ms auf einem Kern (beide Kerne teilen sich das Bild, und nur
  geänderte Streifen werden gerechnet), nach einer schnelleren Kantensuche
  18,8 ms bei gleichem Ergebnis. Auf dem Waveshare seit 23.12.;
  Bild am Gerät: der Nutzer sieht es sich an.
  25.12.: ersetzt durch H4: Der Kern zeichnet jetzt selbst mit 1280 × 720,
  verdoppelt wird nichts mehr.
- [x] **Z99 Aussehen, Kleinigkeiten** – gewählte Zeilen als helle Pille wie
  bei den Reitern (der dunkle Schleier wirkte über warmen Stellen des
  Hintergrunds schmutzig), Knöpfe mit einem Hauch der Akzentfarbe statt
  Grau (`thema::HELL_JE`); Dateien: lesbarer Weg („SD-Karte / ESP32-OS“)
  statt des Pfads im Titel, Einträge im gewählten Symbolsatz.
- [x] **Z100 Zurück-Geste** – vom linken Rand hereinwischen führt eine Ebene
  zurück wie bei Android: Eine Glasblase folgt dem Finger und wird blau,
  sobald Loslassen etwas auslöst (`gesten.rs`, `fenster::ZURUECK_WEG`,
  `sys::zurueck_setzen`). In Dateien, Dialogen, Nachrichten, Wetter,
  Kalender, Startmenü, Ersteinrichtung und im Browser; ganz vorn schliesst
  sie nichts. Einmaliger Hinweis und ein Tipp in der Ersteinrichtung. Nicht
  im Stil „KolibriOS“. Tests `zurueck.rs`, `browser_zurueck.rs` (der echte
  Browser: Link antippen, zurückwischen, die vorige Seite steht wieder da;
  ohne Verlauf geschieht nichts). Nachweis Board: Dateien, vom Rand zurück
  aus „Zeichnungen“, samt einmaligem Hinweis (dieselbe Datei wie Z97).
- [x] **Z101 Weiche Kanten beim Rollen** – was oben oder unten weitergeht,
  läuft über 12 Punkte in den Grund aus, statt mitten in der Zeile
  abgeschnitten zu sein (`ui::Kanten`): Einstellungen samt Seitenleiste,
  Dateien, App-Store, Musik, Radio, Nachrichten, Notizen, Meshtastic,
  Dateidialog. Dazu endet die Lichtbrechung der Titelleiste am Fensterrand
  nicht mehr mit einer Stufe (`fenster::kopf_auslauf`). Test
  `weiche_kanten`. Nachweis Board: Einstellungen und Seitenleiste in
  `docs/nachweise/z81/guition_akzent.jpg`.
- [x] **Z102 Grosse Fenster füllen den Schirm** – zehn Programme waren 600
  oder 620 von 640 Punkten breit, daneben standen Reste der
  Desktop-Beschriftung. Jetzt füllt das Fenster die Arbeitsfläche, der Inhalt
  bleibt an seiner Stelle (`sys::fenster_fuellend`, Innenrand im Kern); der
  vorgerechnete Rahmen passt damit für alle. Im Stil „KolibriOS“ wie bisher.
  Danach auch zehn weitere (Spiele, Malen, Umrechner, Task-Manager, Dateien
  über WLAN, Fernbedienung). Nachweis Board: Malen und Sudoku in
  `docs/nachweise/z81/guition_schreiben_zurueck_menue.jpg`.
- [x] **Z103 Notiz und Foto als Widget** – zwei grosse Kacheln: Die eine
  zeigt den Anfang der zuletzt benutzten Notiz (`notizkachel.rs`), die
  andere ein Foto, alle zehn Minuten ein neues (`fotorahmen.rs`, eigener
  kurzer Dienst `@fotokachel`; auch aus dem internen Speicher und
  „Zeichnungen“). Ein Tipp öffnet genau diese Notiz oder dieses Bild. Aus,
  bis man sie einschaltet; nicht im Stil „KolibriOS“. Test
  `notiz_foto_widget.rs` (alles per Touch). Nachweis Board: beide Kacheln
  in `docs/nachweise/z81/guition_stapel_galerie.jpg`.
- [x] **Z104 Menü auf freier Stelle** – langer Druck auf eine freie Stelle
  des Desktops tat nichts; jetzt: Hintergrund ändern, Widgets wählen (beide
  rollen in den Einstellungen gleich zur richtigen Stelle), Desktop
  anordnen. Test `desktop_menue.rs` (per Touch). Nachweis Board: Menü und
  „Widgets wählen“ (dieselbe Datei wie Z97).
- [x] **Z105 Task-Manager** – neu gestaltet: Symbol und Name wie im
  Startmenü, Speicher als Balken, Liste rollt unter dem Finger, das Ende
  eines Programms steht als Satz da (`taskmanager.rs`). Im Stil „KolibriOS“
  wie bisher. Test `taskmanager.rs`.
- [x] **Z106 Dateidialog und Info-Fenster** – der Dialog steht mittig auf
  der Arbeitsfläche, nennt den Ort in Worten („SD-Karte / Fotos“) und zeigt
  nur passende Dateien (Bilder, PDF); ohne Karte beginnt er im internen
  Speicher (`kolibri/src/dialog.rs`). Tests `weg_statt_geraetepfad`,
  `nur_passende_dateien`, `shell.rs`.
- [x] **Z107 Hinweise** – die Meldung ist so breit wie ihr Text, wächst aus
  dem Zeichen auf, trägt „Öffnen“, wo es etwas zu öffnen gibt (empfangene
  Dateien, Bildschirmfoto, Zeichnung, Termin), und lässt sich zur Seite
  wegwischen; auch die Liste in den Schnelleinstellungen öffnet das Ziel.
  „Zeichnung gespeichert“ ist kein Fenster mit OK mehr (`notify.rs`,
  `schnell.rs`). Tests `mitteilungen.rs`, `bildschirmfoto.rs`,
  `dateiserver.rs`. Nachweis Board: Szene `kacheln`, 11 Fotos, 0 Abstürze –
  die Meldung verdeckt die folgenden Programme nicht mehr.
- [x] **Z108 Lange Dateinamen** – in der Mitte gekürzt
  („Zeichnung_2026-…38-46.png“): Der unterscheidende Teil bleibt lesbar
  (`glatt::kuerzen_mitte`, Dateien und Dateidialog). Test `kuerzen_mitte`.
- [x] **Z109 Galerie** – der Bildbetrachter ohne Datei zeigte nur einen
  Dateidialog. Jetzt: Vorschaubilder aus allen üblichen Ordnern (Fotos,
  Kamera, Zeichnungen, Bildschirmfotos), die neusten zuerst; Tipp öffnet,
  Blättern geht durch die ganze Galerie, der Knopf mit den vier Kacheln und
  die Zurück-Geste führen an dieselbe Stelle zurück (`galerie.rs`). Ein
  eigener Faden sucht und lädt, zuerst das Sichtbare; Handyfotos bringen ihr
  kleines Bild im EXIF-Kopf mit (`dekoder::exif_vorschau`). Die Vorschau
  liegt an einem Stück (48 Bilder, 1,3 MB) und schrumpft, solange ein Bild
  offen ist. Im Stil „KolibriOS“ bleibt der Dialog. Tests `galerie.rs` (per
  Touch, mit kaputter Datei und ohne Bilder), `exif_vorschau.rs`
  (beschädigte Köpfe, alle acht Lagen). Nachweis Board: Szene `stapel`
  zweimal, 19 Fotos, 0 Abstürze (dieselbe Datei wie Z103); offen nach
  162 ms, Rollen 15 ms je Schritt, Bild öffnen 71 ms.
- [x] **Z110 Widget-Stapel** – die Spalte fasst vier Zeilen; ein Widget, das
  keinen Platz fand, war „an“ und nirgends zu sehen. Jetzt liegt es hinter
  dem letzten gleich grossen: Punkte am Rand, Wischen nach oben oder unten
  blättert (je Wisch eines, im Kreis), ein Tipp öffnet, was oben liegt
  (`shell.rs`, `anordnung.rs`; `sys::wisch_nr`). Ausserdem füllt ein kleines
  Widget die Lücke, die für ein grosses nicht reicht. Satz in den
  Einstellungen und einmaliger Hinweis. Im Stil „KolibriOS“ wie bisher.
  Tests `widget_stapel.rs` (per Touch), `kleines_widget_fuellt_die_luecke`.
  Nachweis Board: Monat → Notiz → Foto geblättert (dieselbe Datei wie Z103),
  4 ms je Bild. Auf Fotos stehen die Punkte auf einer dunklen Pille.
- [x] **Z111 Vorschaubilder in „Dateien“** – vor Fotos, Zeichnungen und
  Bildschirmfotos steht in der Liste ein kleines Bild statt des Zeichens
  (`kleinbild.rs`, gemeinsam mit der Galerie; geladen wird im Hintergrund, nur
  was zu sehen ist). Im Stil „KolibriOS“ wie bisher. Test
  `dateien_vorschau.rs` (auch: gleich grosse, neuere Datei bekommt ein neues
  Bild). Dazu merkt sich der Widget-Stapel über einen Neustart, was oben
  liegt (`widget_top`, Test `widget_stapel.rs`).
  Nachweis Board (Guition 23.12., Szene `bilder`): kleine Bilder in der
  Liste, „Dateien“ offen nach 103 ms, Rollen 9 ms je Bild; Foto
  `docs/nachweise/z81/guition_bilder_menue.jpg`.
- [x] **Z112 Speicher im Dauerbetrieb** – Fund des Dauerlaufs vom 23.12.: Nach
  rund 35 verschiedenen Programmen stürzte die Taskleiste ab und startete neu
  (sie hob jedes Programmsymbol auf), und neben drei offenen Fenstern bekam
  „Einstellungen“ oft keines mehr. Jetzt behält die Leiste höchstens zwölf
  Symbole, und fehlt Speicher für ein Fenster oder einen Start, weichen
  zuerst das fertige Glas und dann die gemerkten Symbole
  (`kern::glas::speicher_schaffen`). Tests `speicher_dauer.rs` (ohne die
  Korrektur 163 statt 38 KB), `kern/tests/speicher_knapp.rs`. Alle
  Auswertungen der Board-Läufe zählen jetzt auch „ABSTURZ: Programm …“,
  „zu wenig Systemspeicher“ und „kein Start“. Nachweis: Dauerlauf bei Z119.
- [x] **Z113 Eigenes Hintergrundbild in voller Schärfe** – gespeichert wurde
  ein Rohbild in halber Auflösung (115 KB), auf dem Schirm sah das weich aus.
  Jetzt liegt es als JPEG in Schirmgrösse da (eigener kleiner Schreiber,
  `kolibri/src/jpegschreiber.rs`, das Testfoto 14 KB), und Handyfotos
  werden halb so stark verkleinert. Ein altes Rohbild bleibt lesbar. Tests
  `jpegschreiber`, `einstellungen.rs`, `hintergrund_gross.rs`. Nachweis
  Board: dasselbe Foto, viertes Bild (Hintergrund aus dem Bildbetrachter).
- [x] **Z114 Menü zum Bild** – im Bildbetrachter oben rechts auf dem Bild ein
  Knopf mit drei Punkten: „Als Hintergrund“ (gleich übernommen, Glas und
  Akzentfarbe ziehen mit) und „Löschen“ (Rückfrage, Papierkorb, das nächste
  Bild rückt nach, die Galerie stimmt danach). Ein kaputtes Bild lässt sich
  nur löschen. Nicht im Stil „KolibriOS“. Test `bild_menue.rs` (per Touch).
  Nachweis Board: dasselbe Foto (Menü, neuer Hintergrund, Rückfrage, danach
  „1 von 13“ und der Hinweis).
- [x] **Z115 Einstellungen wirken sofort** – jeder Schalter schrieb gleich in
  den Flash, und das Programm wartete darauf (rund 0,6 s je Wert; ein
  Stilwechsel schreibt fünf Werte).
  Jetzt gilt eine Änderung sofort, geschrieben wird gesammelt, sobald 1,2 s
  Ruhe ist, spätestens nach 8 s, und vor Neustart, Spielstart und Sicherung
  (`konfig.rs`: `sichern_wenn_ruhig`, `sichern`). Wechselt das Aussehen,
  zeichnet zuerst das Fenster vorn und danach der verdeckte Schreibtisch, und
  hinter dem Vorhang setzt die Anzeige nichts mehr zusammen. Nachweis Board
  (Guition 23.12., Szene `stil_tipp`, Tipp bis zum fertigen Bild, vorher →
  nachher): zu „KolibriOS“ 4,6 → 0,5 s, zu Liquid Glass rund 5,0 → 0,7 s, zu
  Dunkel 1,6–1,8 → 0,7 s, zu Hell rund 1,1 → 0,7 s. Geschrieben wird
  einmal (rund 0,6 s, im Hintergrund, ohne Ruckler). Tests
  `einstellungen_sammeln.rs`, `vorne_zuerst.rs`.
  Bekannt: Geht der Strom in den ersten Sekunden nach einer Änderung weg,
  gilt nach dem Start die alte Einstellung (die Datei selbst bleibt heil).
- [x] **Z116 Ein Eintrag je Programm** – eine Rückfrage („Löschen?“) stand als
  zweites Fenster in Taskleiste und Übersicht. Jetzt hat ein Programm einen
  Eintrag; Antippen minimiert und holt beide Fenster, Wegwischen in der
  Übersicht schliesst erst die Rückfrage, dann das Programm. Rückfragen haben
  keinen Knopf zum Minimieren mehr (er liess das Programm dahinter ohne
  Antwort stehen). Im Stil „KolibriOS“ wie bisher. Test
  `taskleiste_dialog.rs`. Nachweis am Guition 23.12., Szene `frage`: ein
  Eintrag, Tipp neben die Rückfrage ändert nichts, Verkleinern und Zurück
  nehmen beide mit, Schliessen beantwortet zuerst die Rückfrage
  (`docs/nachweise/z81/guition_frage_schnell_wetter.jpg`).
- [x] **Z117 Schnelleinstellungen auf einer Glasplatte** – Kacheln und Regler
  schwebten einzeln über dem Schreibtisch und waren über Widgets oder einem
  Fenster schlecht zu lesen. Jetzt liegen sie auf einer Platte wie die
  Mitteilungen daneben. Behoben: Nach dem Wechsel auf „Dunkel“ blieb ein
  heller Rand stehen. Listen, die zu einem Eintrag springen
  (Einstellungen, Store, Musik, Radio), zeigen vom Nachbarn ein Stück, statt
  den gewählten am Rand auszublenden. Schieberegler tragen jetzt die gewählte
  Akzentfarbe. Test `schnell_platte.rs`. Nachweis: selbes Foto.
- [x] **Z118 Wetter: Verlauf eines Tages** – Tipp auf einen Tag der Vorschau:
  Temperatur als Kurve mit den Werten, Regenwahrscheinlichkeit als Balken,
  alle drei Stunden ein Symbol (nachts der Mond), heute ein Punkt bei jetzt.
  Blättern mit den Pfeilen oder durch Wischen. Die Stunden kommen mit
  derselben Abfrage von Open-Meteo. Nicht im Stil „KolibriOS“. Test
  `wetter.rs` (per Touch, auch ein Tag ohne Stunden). Nachweis am Guition
  23.12., Szene `verlauf` mit echten Werten: Tipp, Pfeil, Wischen (selbes
  Foto); eine Seite in 32 ms gezeichnet.
- [x] **Z119 Zerstückelter Speicher sperrt nichts mehr** – Fund des zweiten
  Dauerlaufs vom 23.12. (Guition, acht Minuten): 2,6 MB frei, aber in
  Stücken bis 488 KB; ab da lehnte das System jeden Start ab („kein Start“),
  bis zum Neustart. Gleichzeitig standen im Bereich für Programme 14 MB leer.
  Jetzt weichen grosse Blöcke des Systems (Fensterbilder, Glas) dorthin aus,
  sobald sein eigener Speicher knapp oder zerstückelt ist, und kommen beim
  Schliessen zurück (`kern::bereichspool::gross_holen`, `kern/src/alloc.rs`).
  Test `kern/tests/gross_im_pool.rs` mit den Werten aus dem Lauf (ohne die
  Korrektur kein Start), auch mit acht Fäden zugleich. Nachweis: Dauerlauf
  am Guition 23.12., 40 min, 475 Programmstarts in allen fünf Aussehen: kein
  Absturz, kein „Speicher voll“, kein abgelehnter Start, Speicher am Ende jeder
  Runde wieder gleich (`docs/nachweise/z81/guition_dauerlauf_z119.txt`).
  Derselbe Lauf mit Z120–Z123 am gleichen Tag: wieder 475 Starts, kein Absturz
  (`docs/nachweise/z81/guition_dauerlauf_z123.txt`).
- [x] **Z120 PDF: Text ohne eigene Schrift** – Rechnungen und Formulare nennen
  oft nur „Helvetica“ oder „Times“, ohne die Schrift mitzuliefern. Dieser
  Text erschien in der Pixelschrift, und fehlten auch die Breiten, war jeder
  Buchstabe gleich breit. Jetzt zeichnet der Betrachter ihn mit der glatten
  Systemschrift (fett, wenn der Name es sagt; Courier mit fester Breite) auf
  die Breiten der 14 Standardschriften. Am PC mit MuPDF verglichen: die
  Zeilen enden an derselben Stelle. Im Stil „KolibriOS“ bleibt die
  Pixelschrift, die Breiten stimmen auch dort. Tests in `pdf.rs`,
  `pdfbetrachter.rs`. Nachweis am Guition 23.12., Szene `pdf_wlan`, zwei
  PDFs ohne eigene Schrift (`docs/nachweise/z81/guition_pdf_schrift.jpg`).
- [x] **Z121 WLAN-Liste rollt** – die Netze standen auf Seiten mit
  zwei Pfeilen; jetzt rollt die Liste unter dem Finger wie alle anderen, in
  den Einstellungen und bei der Ersteinrichtung. Bekannte Netze stehen nach
  einer Suche oben, eine Meldung deckt keine halbe Zeile mehr an. Im
  Startmenü stehen lange Namen in zwei Zeilen, statt mit „…“ zu enden. Im
  Stil „KolibriOS“ bleiben die Pfeile. Tests `wlan.rs`,
  `ersteinrichtung.rs`, `wlan_suche.rs` (mit dem Finger gerollt, fünftes Netz
  gewählt), `wol.rs`. Am Guition 23.12. geprüft: Seite, Suche und
  Zustandszeile. Das Rollen selbst nur am PC mit eingespielten Berührungen:
  Am Standort findet das Gerät ein einziges Netz.
- [x] **Z122 Startmenü liegt bereit** – das fertige Bild des Menüs (Z95) passte
  nur bis zur nächsten Minute, weil die Uhr des Schreibtischs unter dem Glas
  liegt: Im Alltag rechnete es fast jedes Öffnen neu, am Guition 190–415 ms.
  Jetzt zeichnet ein kurzer Dienst (`@menubild`) es vor, sobald 0,4 s lang
  nichts geschieht und sich darunter etwas geändert hat (Schreibtisch mit
  Uhr, Fenster, Aussehen, ein Tipp); nicht gesperrt, nicht bei dunklem
  Bildschirm, nicht wenn der Speicher knapp ist, und ein Tipp bricht es ab.
  Test `menue_vorab.rs`: Bild Punkt für Punkt gleich dem selbst gezeichneten,
  auch nach der Minute, über einem Fenster und nach dem Wechsel auf dunkel.
  Nachweis am Guition 23.12., Szene `tempo`: erstes Öffnen nach dem Start
  und nach anderen Programmen 30–64 ms (vorher 190–415 ms). Öffnet man es
  schneller, als das Vorzeichnen braucht, zeichnet es wie bisher selbst.
- [x] **Z123 Übergänge flüssiger** – ein Übergang über den ganzen Schirm
  zeigte am Guition nur drei Bilder in 99 ms. Jeder Punkt wurde dabei in zwei
  Durchgängen aus dem langsamen Speicher geholt (Fenster einsetzen, altes
  Bild darüber mischen). Jetzt in Streifen, die in den Zwischenspeicher
  passen, zwei Punkte in einem Zug, grosse Flächen in Viertelstufen (ohne
  Multiplikation); und er beginnt gleich mit der ersten Stufe, statt das alte
  Bild noch einmal ganz zu zeigen. Tests: Streifen und ganzes Bild stimmen
  überein (`kern/tests/abgang.rs`), Mischen wie Punkt für Punkt
  (`grafik.rs`). Am Guition 23.12.: Mischen einer Fensterfläche (640 × 312)
  10–12 ms statt rund 17 ms, Fenster erscheinen in 112–129 ms (vorher
  157–181 ms), Seitenwechsel 80–102 ms (vorher 99–125 ms). Schneller geht es
  dort kaum: Die Ausgabe eines ganzen Bilds braucht selbst rund 26 ms.
  Nebenbei: Eingabefelder folgen dem Design, wenn es bei offenem Dialog
  wechselt, und die Zustandszeile des WLAN kürzt an den Kommas.
- [x] **Z124 Wetter und Nachrichten ohne WLAN** – das Wetter zeigt beim Öffnen
  sofort den letzten Stand (Zeile „Stand 14:30 · Kein WLAN“ in Orange) statt
  einer leeren Seite; ohne Daten und ohne WLAN führt ein Knopf zu den
  Einstellungen. Kommt das WLAN, laden Wetter und Nachrichten von selbst.
  Tests `wetter.rs`, `rss.rs` (Tipp auf den Knopf, Nachladen).
- [x] **Z125 Ordner auf dem Desktop** – beim Anordnen ein Symbol mitten auf ein
  anderes ziehen ergibt einen Ordner (blau hinterlegt, Hinweis „Loslassen legt
  es in den Ordner“); am Rand der Zelle tauschen die beiden wie bisher. Er
  heisst nach dem Inhalt (Spiele, Netzwerk, Medien, Werkzeuge), bis man ihn
  umbenennt, und öffnet sich als Glasfeld über seiner Stelle. Langer Druck:
  umbenennen, auflösen, ein Programm herausnehmen. Im Startmenü legt ein langer
  Druck ein Programm auf den Desktop oder nimmt es weg. Ein Tipp neben ein
  offenes Menü (Startmenü, Kontextmenü, Ordner, Karte, Schnelleinstellungen)
  schliesst jetzt nur dieses: Bisher ging er auch an das darunter – ein
  Programm startete, oder „Malen“ bekam einen Punkt. Reicht der Platz nicht,
  sagt es ein Hinweis, statt dass ein Widget still verschwindet. Im Stil
  „KolibriOS“ bleibt alles wie früher, ohne Ordner. Test `ordner.rs`. Fund am
  Guition: Ein Ordner am linken Rand hatte einen schwarzen Streifen und
  verschobene Symbole an der Kante – sein Fenster ragte mit dem Schatten über
  den Bildschirm hinaus; jetzt passt auch der Schatten. Nachweis: am Guition
  per Touch angelegt, geöffnet, Programm gestartet, Menü, aufgelöst, kein
  Absturz (`docs/nachweise/z81/guition_ordner.jpg`).
- [x] **Z126 Tempotest** – fünfter Reiter der Netzwerk-Werkzeuge: Laden, Senden
  und Reaktionszeit der Internet-Verbindung mit Bogen und Verlauf, gemessen
  gegen den offenen Messdienst von Cloudflare (7 s je Richtung, höchstens
  60 MB). Übertragen werden nur Nullen, nichts vom Nutzer. „Stopp“ bricht ab.
  Test `tempo.rs` mit eigenem Messdienst am PC (ganze Messung, Stopp,
  Ablehnung, Kreuz mittendrin). Nachweis: am Guition im echten WLAN gemessen
  (`docs/nachweise/z81/guition_tempotest.jpg`, Werte bei Z127).
- [x] **Z127 Schneller laden** – Fund des Tempotests: 4,0 Mbit/s laden und
  senden, obwohl das WLAN mehr als 20 schafft (W8). Grund: lwIP lässt je
  Verbindung nur 5,6 KB unterwegs sein. Empfangsfenster jetzt 32 KB im PSRAM
  (`sdkconfig.defaults`), freier Speicher gleich. Beim Senden verwirft die
  Firmware des C6 zu grosse Stösse, darum dort 14 KB. Nachweis: je zwei
  Messungen mit dem Tempotest am Guition, vorher 4,0 laden und 4,0 senden,
  jetzt 13,5 und 8,9 Mbit/s (`docs/nachweise/z81/guition_tempotest.txt`).
- [x] **Z128 Wettersymbol bewegt sich** – Regen und Schnee fallen, Wolken und
  Nebel ziehen, die Sonne dreht sich, bei Gewitter blitzt es; nachts Mond und
  Sterne (Tag oder Nacht am Ort sagt der Wetterdienst). Gezeichnet wird nur
  das Symbol, 20-mal je Sekunde; ohne Animationen steht es still, im Stil
  „KolibriOS“ bleibt das alte. Test `wetter.rs` (Bewegung nur im Symbol,
  Stillstand ohne Animationen, Bild `z128_arten`). Nachweis: Guition, 0
  Abstürze, 2 ms je Bild (`docs/nachweise/z81/guition_wetter_glas.jpg`).
- [x] **Z129 Bildschirmtastatur für zwei Daumen** – Fund: Wer den nächsten
  Buchstaben drückte, bevor der vorige Finger weg war, bekam gar keinen (zwei
  Finger galten als Zoom), und „Löschen“ wiederholte beim Halten nicht. Die
  Tastatur bekommt jeden Finger jetzt einzeln: Der nächste Druck schreibt den
  vorigen Buchstaben, ein Tipp in die Lücke gilt der näheren Taste. Halten
  wiederholt „Löschen“ und die Pfeile (nur so schnell, wie das Programm
  mitkommt), Halten auf einem Buchstaben zeigt Akzente, Wischen auf der
  Leertaste bewegt die Schreibmarke, zweimal Umschalten stellt fest. Test
  `tastatur_finger.rs` (schlägt mit dem alten Code fehl: kein einziger
  Buchstabe). Nachweis: am Guition eingespielt – „schnell mit zwei daumen“ mit
  überlappenden Fingern, Akzent gewählt, durch Halten alles gelöscht
  (`docs/nachweise/z81/guition_tastatur.jpg`).
- [x] **Z130 Tipps mit zwei Fingern** – dieselbe Ursache bei allen anderen
  Knöpfen: Zwei Tipps, die sich überlappen (Rechner, Spiele), gingen beide
  verloren. Zwei ruhende Finger sind jetzt zwei Tipps in ihrer Reihenfolge,
  erst Bewegung macht daraus einen Zoom; ein ruhender Daumen am Rand hindert
  den anderen Finger nicht. Test in `gesten.rs` (schlägt mit dem alten Code
  fehl). Nachweis: Guition, „123 + 456 =“ mit überlappenden Fingern ergibt
  579, zwei schnelle Tipps decken bei „Paare“ beide Karten auf, 0 Abstürze
  (`docs/nachweise/z81/guition_zweifinger.jpg`).
- [x] **Z131 Wettersymbol auf dem Sperrbildschirm** – neben Temperatur und
  Wort, in hellen Farben für Fotos und Glas, im Always-on-Bild gedämpft. Test
  `sperre.rs`. Nachweis: Guition (dasselbe Bild wie Z130, rechts).
- [x] **Z132 Timer mit Ring** – läuft der Timer, zeigt ein Ring den Rest,
  darin die Zeit und wann er endet; daneben „−1 min“ und „+1 min“. Vor dem
  Start Schnellwahl von 1 bis 30 Minuten, nach dem Ende „Nochmal“. Bisher
  standen auch im Lauf die Pfeile zum Stellen da. Neu gezeichnet wird nur der
  Ring, wenn er um einen Punkt kürzer ist. Im Stil „KolibriOS“ unverändert.
  Test `uhr.rs`. Nachweis: Guition, Schnellwahl, +1 min und Pause bedient, 12
  ms je Bild, 0 Abstürze (`docs/nachweise/z81/guition_uhr.jpg`).
- [x] **Z133 Wecker mit Wochentagen** – bisher klingelte er jeden Tag. Jetzt
  wählbar (`alarm_days` in der Einstellungsdatei; fehlt es, wie bisher jeden
  Tag); ohne Tag klingelt er einmal und geht dann aus. Darunter steht, wann er
  das nächste Mal klingelt, das Widget nennt den Tag, der Sperrbildschirm zeigt
  ihn nur, wenn es in den nächsten 24 Stunden ist. Test `uhr.rs` (Sonntag
  still, einmal, danach aus). Nachweis: Guition, Samstag und Sonntag
  abgewählt (dasselbe Bild).
- [x] **Z135 Solitär: Karten fliegen** – Beim Ziehen, Ablegen, Zurücknehmen und
  beim Abräumen am Schluss fliegen die Karten an ihren Platz (0,17 s, beim
  Abräumen 0,08 s je Karte und damit nicht langsamer als vorher). Neu
  gezeichnet wird je Bild nur, was die Karte verdeckt hat. Ohne Animationen und
  im Stil „KolibriOS“ wie bisher. Tests `solitaer.rs`, `solitaer_abraeumen.rs`,
  `fluege_je_zug`. Nachweis: Guition, sechsmal gezogen, Ass per Doppeltipp
  abgelegt, 1 ms je Bild, höchstens 15, 0 Abstürze
  (`docs/nachweise/z81/guition_solitaer.jpg`).
- [x] **Z134 Bewegung in Spielen** – „Vier in einer Reihe“: Der Stein fällt
  hinter dem Brett (zu sehen nur durch die Löcher) und springt einmal kurz.
  Zahlenschieber: Die Steine gleiten, verschmolzene blähen sich kurz auf, der
  neue wächst. Schach: Die Figur gleitet an ihren Platz (bei der Rochade auch
  der Turm), eine geschlagene steht, bis sie da ist. Paare: Die Karten drehen
  sich um. Ohne Animationen und im Stil „KolibriOS“ wie bisher. Schnelles
  Spielen leidet nicht: Ein neuer Wisch bricht das Gleiten ab, ein Tipp
  während der Bewegung gilt danach. Dabei gefunden: Der Zahlenschieber verlor
  Wische, die weniger als 0,3 s auseinander lagen; jetzt zählt jeder neu
  aufgesetzte Finger. Tests `vier.rs`, `zahlenschieber.rs`, `schach.rs`,
  `paare.rs` (unterwegs sichtbar, danach Punkt für Punkt dasselbe Bild wie
  ohne Bewegung). Nachweis: Guition, 0 Abstürze; je Bild 2 ms (Stein fällt),
  11 ms (Steine gleiten), 2 ms (Schach), 1,4 ms (Karten drehen)
  (`docs/nachweise/z81/guition_spiele.jpg`, `guition_zweifinger.jpg`).
- [x] **Z136 Platz im Abbild** – Levels von „Pudding Panic“ und die Texte des
  Browsers gepackt abgelegt (das Abbild des Guition war zu 99,5 % voll).
  Nachweis: Guition, Startseite, Lizenzseite und Spiel mit 60 FPS
  (`nachweise/z81/guition_gepackt.jpg`), Abbild 5 936 512 Byte = 97,4 %.
- [x] **Z137 Musik mit Titel, Interpret und Cover** – aus ID3 und Ogg gelesen,
  auch auf Insel und Sperrbildschirm; Radio mit demselben Kopf. Behebt: Bei
  Dateien mit grossem Cover fehlte die Länge. Nachweis: Guition, Szene
  `cover` (`nachweise/z81/guition_musik.jpg`: Player, Insel-Karte, Sperrbildschirm).
- [x] **Z138 Im Titel spulen** – am Balken ziehen, für MP3, WAV, Ogg und MIDI;
  Ogg bekommt eine Länge. Nachweis: Test `musik_spulen`; Guition: am Balken
  gezogen, Log „gespult nach 0:24“, Vorrat dabei nie unter 510 ms.
- [x] **Z139 Titelliste und „Dateien“ mit Angaben** – Liste mit Titel und
  Interpret, Cover als kleine Vorschau. Nachweis: wie Z137 (Titelliste links
  im Player); „Dateien“ auf dem PC (`musik_cover`).
- [x] **Z140 Seite „Ton“** – Weckton wählen (Klassisch, Glocken, Harfe,
  Digital) und anhören, leise beginnen, Tastatur klickt, Ton bei Mitteilungen
  (alles ausser dem Weckton zuerst aus; Stil „KolibriOS“ unverändert). PC:
  Tests `toene`, `einstellungen`, `uhr`, `tastatur_finger` grün. Nachweis:
  Guition, Harfe gewählt (`nachweise/z81/guition_musik.jpg`, unten rechts).
- Sechstes Review (23.12., Subagent, Z127–Z131): acht Befunde, alle im Code
  nachgeprüft und behoben. (1) Schwer: `main.rs` rückte den zweiten Finger auf
  den ersten Platz, sobald der erste losliess – mit zwei Daumen wäre aus „abc“
  am Gerät „abb“ geworden, und die Korrektur Z21 (Steuerknüppel in „Pudding
  Panic“) war damit wirkungslos. Weder Tests noch Autopilot gehen durch diese
  Stelle; der Test bildet jetzt den Weg vom Touch-Chip an nach und schlägt mit
  dem alten Aufrücken fehl („abbdem“ statt „abcdem“). (2) Wechselte zwischen
  zwei Bildern der Finger, ging ein Tipp verloren (`Fingerstand`, Test in
  `input.rs`). (3) Zwei ruhende Finger, einer hebt ab: Es öffnete sich ein
  Menü. (4) Übernahm das Touchpad mitten im Halten, löschte die Tastatur
  weiter. (5) „Löschen“ 0,42 s gehalten tat nichts. (6) Lag noch ein Finger auf
  der Tastatur, ging ein Tipp daneben (etwa „OK“) verloren. (7) Das Rollen der
  Fernbedienung über der Tastatur kam nicht an. (8) Tippen zählte nicht als
  Berührung (Vorzeichnen des Startmenüs).
- Fünftes Review (23.12., Subagent, Z124–Z126): neun Befunde, alle im Code
  nachgeprüft und behoben. (1) Schwer, seit Z116: Ein langer Druck ins Textfeld
  eines Dialogs (Umbenennen, WLAN-Passwort) öffnete das Menü mit „Einfügen“,
  das keinen Tipp annahm; das Programm hing. Test in `ordner.rs` (schlägt mit
  dem alten Code fehl), am Guition per Touch geprüft
  (`docs/nachweise/z81/guition_textfeld_menue.jpg`). (2) Das Wetter lud nach einem Ausfall des WLANs nicht
  von selbst, wenn es mit WLAN geöffnet worden war (`wetter.rs`). (3) Der offene
  Ordner blieb hinter einem anderen Fenster stehen und schluckte dort einen
  Tipp; ein Doppeltipp öffnete zwei. (4) Ein langer Druck neben ein Menü tat
  nichts, jetzt schliesst er es. (5) Kontextmenü neben offener Insel-Karte war
  tot. (6) Stil „KolibriOS“: Mit mehr als 15 Programmen lagen die letzten
  ausserhalb des Bildschirms. (7) Titelleiste ziehen und Wischen wirkten unter
  einem offenen Menü. (8) Im Stil „KolibriOS“ sind Wetter und Nachrichten wieder
  genau wie früher. (9) Ein Ordner behält seine Stelle, wenn eines seiner zwei
  Programme im App-Store entfernt wird.
- Viertes Review (23.12., Subagent, Z111–Z119): sieben Befunde, alle im Code
  nachgeprüft und behoben, vor der Auslieferung. (1, 2) Schwer: Ein Programm
  mit vollem Speicher konnte enden, während es eine Sperre des Systems hielt
  (Symbolspeicher, Einstellungen) – danach wartete alles auf sie. Jetzt endet
  es erst nach dem Kern-Abschnitt; `kern/tests/ende_im_kern.rs` schlägt mit
  dem alten Code fehl. (3) Beim Wechsel des Hintergrunds lag das alte
  Ersatzbild noch im Speicher, während das neue entpackt wurde. (4)
  Zwischenspeicher im Pool wichen einem Programm nicht, dem dort der Platz
  fehlte. (5) Ein Start rechnete den Block als frei, den das Programm selbst
  bekam; zu 4 und 5 `kern/tests/start_im_pool.rs` (schlägt mit dem alten Code
  fehl). (6) Ein Tipp neben eine Rückfrage legte das Programm über sie,
  Verkleinern liess sie allein stehen: Sie bleibt jetzt vorn, Tipps daneben
  gelten nicht, Schliessen beantwortet zuerst sie
  (`taskleiste_dialog.rs`). (7) Einstellungen wurden bei dauernder Bedienung
  erst spät gesichert, und nach einem Neustart des Schreibtischs gar nicht im
  Hintergrund.
- Drittes Review (23.12., Subagent, Z99–Z110): zehn Befunde, alle im Code
  nachgeprüft und behoben. Schwer: Nach dem Rollen in Galerie und
  Task-Manager waren ×, Verkleinern und „Beenden“ tot (12.1 nimmt alle Knöpfe
  weg; jetzt nur die des gerollten Teils) – die neuen Tests schlagen mit dem
  alten Code fehl. Dazu: Foto-Widget prüft den System-Heap und fragt ohne
  Bilder immer seltener nach; ein halb geladenes Vorschaubild gilt nicht als
  fertig; in der Liste der Mitteilungen öffnet eine Zeile immer das Ihre, und
  eine neue erscheint gleich; der Tipp aufs Notiz-Widget holt offene Notizen
  nach vorn, statt ein zweites Fenster auf dieselbe Datei zu öffnen; im Stil
  „KolibriOS“ wieder wie früher: kein Menü auf freier Stelle, Tipp auf einen
  Hinweis schliesst nur, Dateidialog zeigt alles; lange Dateinamen in der
  Mitteilung gekürzt.
- Review Z85–Z88 (22.12., Subagent): elf Befunde, alle behoben – u. a. lief
  die Pille leer, solange das Programm vorn war; ein Tipp auf die
  Taskleiste verdeckte sie; die Übersicht bemerkte „Start“ nicht.
- Zweites Review Z85–Z90 (22.12., Subagent): vier Befunde, alle behoben und
  mit Test. (1) Schwer: „Entsperren“ liegt genau über „Alle schliessen“ der
  Übersicht darunter, der Tipp schloss alle Programme; jetzt erfährt sie nur
  noch Drücke auf die Taskleiste und endet mit der Sperre. (2) Die
  Schnelleinstellungen blieben hinter dem Kalender stehen. (3) Mehrere
  empfangene Dateien ergeben eine Mitteilung statt je eine. (4) Lange
  Dateinamen stehen in der Liste an einem Stück.
  Dabei gefunden: Mitteilungen lagen nie über den anderen Fenstern, weil sie
  das verlangten, bevor es ihr Fenster gab; und ein sehr kurzer Tipp
  schloss sie nicht. Beides behoben (`notify.rs`).
- Startmenü beim ersten Öffnen: 100–120 ms gingen fürs Auspacken der Symbole
  weg. Die Taskleiste holt sie jetzt vorab (`startmenue::vorrat`), und das
  Menü malt seine Zellen reihenweise statt einzeln (jedes `sys::malen`
  wartet auf die Fensterwelt). Am Guition erstes Öffnen 468 → 330 ms, im
  Mittel über drei 383 → 331 ms.
- [x] **Z83 Browser im neuen Aussehen** – Werkzeugleiste (Zurück, Vor,
  Neu laden/Anhalten, Adresse, Stern, Tabs, Menü), schmale Bildlaufleisten,
  geglättete Schrift, neue Startseite, kurze deutsche Fehlermeldungen; im
  Stil „KolibriOS“ die Pixelschrift. Nachweis: NetSurf-Suiten (64 Bit und
  i686) grün, `browser_menue`; in jeder Runde der Dauerläufe zu Z81 offen.
- [x] **Z84 Absturz nach zwei WLAN-Suchen** (22.12., steckt auch in 1.2) –
  Die Liste der Netznamen im WLAN-Treiber (`firmware/src/wlan.rs`,
  `ROH_NAMEN`) legte ihr Sperrobjekt im Heap des Programms an, das zuerst
  sucht. Nach dessen Ende griff die nächste Suche ins Leere: Einstellungen →
  WLAN, schliessen, WLAN-Analyse öffnen → ganzes System neu gestartet (nur,
  wenn beim Start kein bekanntes Netz da war). Jetzt im Kern-Abschnitt.
  Dieselbe Falle beim Puffer für die Logausgabe während eines
  Bildschirmfotos (`hw.rs`). Nachweis: Die Dauerprobe
  stürzte vorher an dieser Stelle ab, danach nicht mehr; Dauerlauf zu 1.3
  (R13) mit beiden Programmen in jeder Runde, 0 Abstürze.
- [x] **R13 Release 1.3** (Nutzer 22.12.: „Mache auch mal einen Github
  Release, … einfach mit denen sachen die sicher schonmal fehlerfrei
  laufen“) – der gepushte Stand (Z12–Z80, Z82) und Z84, ohne die neue
  Oberfläche (Z81, Z83 in Arbeit). Gebaut in einem
  eigenen Arbeitsbaum mit eigener Kopie der NetSurf-Quellen. Nachweis: alle
  683 Tests (FEHLER=0); Paket `docs/nachweise/v13/release_paket_v1.3.txt`;
  Dauerlauf am Guition 40 und 35 min, 26 Runden über 34 Programme,
  928 Programmstarts, 0 Abstürze, interner RAM 197 → 204 KB
  (`dauerlauf_guition_v1.3.txt`); Starttest beider Boards
  (`starttest_release_v1.3.txt`); Update über WLAN 1.2 → 1.3 am Guition mit
  der Release-Datei, bitgleich (`update_guition_1.2_auf_1.3.txt`).
  Fund des ersten Dauerlaufs: Radio und Fernbedienung starteten am Gerät
  nicht mehr – die Programmtabelle für 32 Bit zählte `SHELL[0]…[43]` von
  Hand auf und war seit Z78/Z79 zu kurz. Jetzt zusammengesetzt; Test
  `jeder_eintrag_hat_sein_programm` (i686).
- [x] **Z68 Antwort auf die Pull Requests von erni4711 (Nutzer 21.12.)** –
  er hat den grossen PR wie vorgeschlagen aufgeteilt (#6 Board, #7 native
  Auflösung, #8 FTP, #9 Quellen-Downloader, #10 SHT3x, #11
  Speicheranzeige, #12 Speicher-Apps, #13 Doku/Lizenzen, #14 ESPHome-OTA)
  und fragt in #6 nach der Lizenz seiner Bilder und Ständer-Dateien
  (Apache 2.0). Antwort entwerfen, mit dem Nutzer abstimmen, posten.
  Stand 21.12.: alle neun PRs gelesen (zwei Prüfer, schwere Befunde selbst
  nachgesehen), neun Antworten entworfen, noch nichts gepostet. Reihenfolge:
  #9 (nur Kommentare), #6 (Rebase, `LORA`), dann #11, #10, #7; #13
  auf die anderen aufteilen. Entscheid des Nutzers nötig: #8 (FTP neben
  „Dateien über WLAN“?), #12 (nativer Code von der SD-Karte?), #14
  (Firmware ohne Prüfung der Herkunft übers WLAN?). #14 nimmt ausserdem die
  Z21-Absicherung in `libini.rs` zurück, #12 baut für das Board nicht
  (`natives_abbild_setzen` fehlt).
  Stand 24.12. („arbeite alle Pull Requests durch“): übernommen #9, #11
  (Z161), #6 (Z162), #10 (Z163); für #8 gibt es Z164. #7 wartet auf eine
  Fassung über dem neuen `main`, #13 ist erledigt (Texte gehören zu #14 bzw.
  #12), Entscheid des Nutzers zu #12 und #14. Antworten angepasst, nichts
  gepostet.
  Nachweis: neun Antworten mit OK des Nutzers gepostet, fünf Pull Requests
  geschlossen (6, 9, 10, 11, 13); 7, 8, 12 und 14 warten auf erni4711.
- Nutzerwünsche 20.12. (Reihenfolge nach Rücksprache): **Widgets auf dem
  Desktop** (Uhr, Wetter, Akku), **Sperrbildschirm** mit Always-on-Anzeige
  (gedimmt: Uhr, Datum, Akku, nächster Wecker/Termin) und **PIN**,
  **dunkles Design**, **Suche im Startmenü** und zuletzt benutzte
  Programme, **Wake-on-LAN**, **Nachrichtenleser (RSS)**, **Termine im
  Kalender** mit Erinnerung, **Dateien über WLAN** (Browser am PC/Handy),
  **Meshtastic als Beta** (Z47, ohne Modul am PC getestet), **Schach**.
  Nicht gewünscht: Stimmgerät, Lautstärkemesser.
  Nachträge 21.12.: **Widgets und Apps auf dem Desktop verschieben** (wie
  Android: Raster, Widgets über mehrere Zellen, Apps rücken nach; eigener
  Modus „Anordnen“ aus dem Kontextmenü, damit die Touch-Erkennung bleibt)
  – nach der Startmenü-Suche. **Sperrbildschirm schöner gestalten**
  (Nutzer: „sieht nicht so schön aus, wie ich es erwartet habe“) – in der
  Reihenfolge, nicht dringend.
- [x] **Z141 Notizen auf Glas** – Liste mit Name und Textanfang, runder
  Plus-Knopf, höheres Textfeld auf klarem Glas; beim Tippen fast die ganze
  Breite und nur ein Haken. Eigene Notizen speichern sich von selbst (Tastatur
  zu, andere Notiz, Schliessen, 4 s Pause); Dateien anderer Ordner behalten
  „Speichern“ und die Warnung. Stil „KolibriOS“ unverändert. PC:
  `notizen.rs` (64 Bit), `extrem`, `fps_lauf` (32 Bit) grün, Bilder
  `z141_*.png` angesehen. Nachweis: Guition, getippt, Haken, Log „gespeichert
  …/iruo (Copy 2).txt“ (`nachweise/z81/guition_notizen_suche.jpg`).
- [x] **Z142 Zeichen in den Kontextmenüs** – alle Menüs des Systems (Dateien,
  Desktop, Ordner, Textfelder, Browser) mit Zeichen, „Löschen“ und „Entfernen“
  rot. PC: `ablage`, `bild_menue`, `desktop_menue`, `ordner`, `radio`, `rss`
  grün, Bilder angesehen. Nachweis: Guition, langer Druck auf ein Symbol
  (wie Z141, unten rechts).
- [x] **Z143 Suche findet auch Inhalte** – im Startmenü ab zwei Buchstaben
  Notizen (Name, ab drei Buchstaben auch der Text), Termine ab heute und
  Dateien der Karte, die sich öffnen lassen; ein Termin öffnet den Kalender am
  richtigen Tag. Ein eigener Faden liest einmal beim Öffnen der Suche. Eine
  offene Notiz zeigt den neuen Stand, wenn ein anderes Fenster sie geändert
  hat. Suchfeld in glatter Schrift mit Hinweis. Stil „KolibriOS“ unverändert.
  PC: `suche.rs` (64 und 32 Bit) grün, `z143_*.png` angesehen. Nachweis:
  Guition, „iru“ findet drei Notizen (wie Z141).
- [x] **Z144 Musik-Widget** – zwei Zeilen hoch: Cover, Titel, Interpret und
  drei Tasten; dieselbe Kachel zeigt das Radio. Die Tasten wirken, ohne das
  Programm zu öffnen, ein Tipp daneben holt es nach vorn. Aus, bis man es in
  den Einstellungen einschaltet (neuntes Widget, `AN` darum 16 Bit). Stil
  „KolibriOS“ unverändert. PC: `musik_cover`, `notiz_foto_widget`,
  `widget_stapel` (64 und 32 Bit) grün, `z144_*.png` angesehen. Nachweis:
  Guition, spielt / Pause / nächster Titel
  (`nachweise/z81/guition_musikwidget.jpg`).
- [x] **Z145 Hinweis „Speicher fast voll“** – unter 24 KB freiem internem
  Speicher kommt einmal eine Mitteilung, ein Tipp öffnet die Seite
  „Speicher“. Anlass: Beim Lauf am Guition waren nur noch 8 KB frei, der
  Browser konnte Verlauf und Cookies nicht speichern, und man merkte nichts.
  PC: `tests/platz.rs` grün, `z145_platz.png` angesehen. Dazu drei kleine
  Verbesserungen: „100 %“ im Player wird nicht mehr gekürzt, das Klangbild
  zeigt in Ruhe keine Punktreihe mehr, und der Titel einer Mitteilung bleibt
  auch über zwei Zeilen ein Titel. Nachweis: Guition (wie Z141, oben links).
- [x] **Z146 Spiele in der Sprache des Systems** – „Pudding Panic“ und die
  Blocknamen der Würfelwelt waren immer deutsch. Jetzt englisch oder deutsch
  wie der Desktop (er merkt die Sprache beim Wechsel ins Spiel im NVS): Menüs,
  Geschichte, Meldungen und alle Tipps der acht Kapitel. Der neue Test
  `texte_passen_in_beiden_sprachen` fand zwei deutsche Tipps in Kapitel 8, die
  breiter als das Bild waren – gekürzt. Nachweis: Guition, Kapitel 1 auf
  Englisch mit 60 FPS (`nachweise/z81/guition_gepackt.jpg`, unten).
- [x] **Z147 Schliessen und Minimieren gehen nach dem Blättern wieder** –
  Musik, Radio und Nachrichten malen beim Blättern nur die Liste neu
  (Funktion 12.1 ohne Funktion 0). Der Kern warf dabei auch die Knöpfe der
  Titelleiste weg: Man sah sie, aber ein Tipp tat nichts, bis das Fenster ganz
  neu gezeichnet wurde. Der Fehler steckt schon in 7721a0f. Gefunden am
  Guition (Szene `cover`: das Musikfenster liess sich nicht minimieren), mit
  einem Messlauf belegt (Knopfliste des Fensters ohne Systemknöpfe). Der Kern
  behält sie jetzt; Tests in `kern_grenzen`, `radio` und `rss` waren vorher
  rot. Nachweis: Guition, dieselbe Szene minimiert das Fenster, die Karte der
  Insel erscheint (`nachweise/z81/guition_musik.jpg`, oben rechts).
- [x] **Z148 Neue Notizen und Ordner mit Zahl** – eine neue Notiz mit gleichem
  Anfang hiess „iruo (Copy 2)“, obwohl sie keine Kopie ist (am Guition
  gesehen). Jetzt „iruo 2“, neue Ordner ebenso; echte Kopien heissen weiter
  „(Copy)“. Nachweis: neuer Schritt in `tests/notizen.rs`, grün.
- [x] **Z149 Riesige Bildbreite aus einem C-Programm** – Funktion 65 mit z. B.
  0x40000001 Punkten Breite: Auf 32 Bit lief „Breite mal 4“ über und wurde
  klein, der Griff in die Zeile ging daneben (Panik im Kern). Gerechnet wird
  jetzt sättigend. Nachweis: `riesige_masse_nur_sichtbarer_teil` auf i686
  ohne Überlaufprüfung (wie am Gerät) vorher rot, jetzt grün. Dazu laufen
  `rss` und `radio` in der Testreihe auch auf 32 Bit.
- [x] **Z150 Offene Menüs gehen mit** – Startmenü, Schnelleinstellungen und
  Ordner merken sich beim Öffnen, was unter ihrem Glas liegt, samt dem
  Schatten rings um die Platte. Änderte sich dahinter ein Widget (neue Minute,
  neuer Titel), blieb dort ein Streifen mit dem alten Text stehen (auf dem
  README-Bild gesehen). Jetzt holen sie es neu, sobald kein Finger aufliegt.
  Nachweis: `tests/menue_vorab.rs` vergleicht Punkt für Punkt mit einem frisch
  geöffneten Menü; vorher rot, für beide Fenster einzeln geprüft. Dazu zeigt
  das Klangbild einen einzelnen Ton als Hügel statt als Pfahl hinter den
  Tasten (Test `ein_ton_ist_ein_huegel`).
- [x] **Z151 Lesbar auf jedem Hintergrund** – Der Kontrast jedes Textes gegen
  seinen echten Untergrund, gemessen über alle Hintergründe in Hell und Dunkel
  (31 Ansichten je Hintergrund, rund 10 000 Texte): Im hellen Design stand
  über den dunklen Verläufen dunkle Schrift auf dunklem Glas, in Widgets,
  Taskleiste, Seitenleisten und bei den Kalenderwochen bis 1,2 : 1. Mit einem
  eigenen dunklen Foto ebenso.
  - Widgets, Taskleiste, Insel und App-Übersicht nehmen über einer dunklen
    Stelle dunkles Glas mit heller Schrift, auch im hellen Design. Weisses
    Glas müsste dort so stark decken, dass es milchig würde.
  - Fenster, Menüs und Seitenleisten decken örtlich nur so viel mehr, wie die
    Schrift braucht (`Material::lesbar`). Über den mitgelieferten hellen
    Bildern bleibt das Glas so klar wie bisher.
  - Nebentext etwas kräftiger, nicht gewählte Reiter, Kalenderwochen und
    Rechenzeichen des Taschenrechners auch. Sperrbildschirm: über hellen
    Bildern dunkler, die Farben bleiben.
  - Namen unter den Symbolen haben einen dunklen Saum, wenn darunter Hell und
    Dunkel aneinanderstossen.
  - Symbole auf dem Desktop wählen Kachel und Zeichen nach ihrer Stelle:
    „Glas, schlicht“ und „Einfarbig“ standen dunkel auf dunkel.
  - Der Sperrbildschirm zeigt Wetter nur noch mit gewähltem Ort, wie das
    Widget (am Guition gesehen).
  - Nachweis: `tests/glas_lesbar.rs` (Widget, Leiste, Symbol und Name über
    hellem, dunklem und gestreiftem Bild; ohne den Saum rot) und
    `schrift_auf_glas_hat_kontrast` im Kern (216 Farben: Text ab 6,5 : 1,
    Nebentext ab 3,7 : 1, über Grau ab 4,3 : 1). Guition, Szene `lesbar`:
    `nachweise/z81/guition_lesbar.jpg`. Das Tempo blieb (Startmenü 53 ms,
    Dateien 105 ms bis zum fertigen Bild).
  - Dabei geprüft, ohne Befund: abgeschnittene oder gekürzte Texte in allen
    Programmen (rund 6000 Texte) und Tippflächen unter 34 Punkten (nur die
    Kalendertage mit 62 × 32).
- [x] **Z152 Beim Malen nie nach der Fensterwelt fragen** – Fund der Prüfung
  zu Z151: Die Insel fragte beim Zeichnen nach der Bildschirmgrösse. Wer
  malt, hält das Bild seines Fensters; wer den Bildschirm zusammensetzt, hält
  die Fensterwelt und wartet auf dieses Bild. Beide zugleich: Das ganze
  System steht. Sehr selten, aber ohne Ausweg; an einer zweiten Stelle (Karte
  der Insel) schon länger so. Beide behoben. Am PC bricht jetzt jeder Test
  ab, der beim Malen nach der Fensterwelt fragt. Nachweis: Die Testreihe
  läuft mit dieser Prüfung durch, keine dritte Stelle. Auch fünf weitere
  Funde sind behoben: dunkle Symbole in der Taskleiste, Punkte gestapelter
  Widgets, rote Akkuanzeige, Logo und Karte der Insel auf dunklem Glas.
- **Achtes Review (23.12., Z141–Z144):** acht Befunde, alle behoben.
  Notizen: Schreiben ohne Tipp in den Text (Tastatur aus der Taskleiste,
  Fernbedienung) speichert jetzt auch, eine einzeilige Notiz nach einer
  langen Pause; geht Speichern nicht, bleibt der alte Stand (erst daneben
  schreiben, dann umbenennen) und die Tastatur gibt die Meldung einmal frei;
  hat ein anderes Fenster dieselbe Notiz geändert, bleiben beide Stände; ein
  Tipp in die Liste öffnet auch dann die angetippte Notiz, wenn das Speichern
  sie neu ordnet; der Haken schreibt fremde Dateien nur bei Änderungen.
  Widget: „Öffnen“ aus dem Menü löst keine Musiktaste aus. Suche: ein Ordner
  wird in einem Zug gelesen, Treffer wechseln nicht unter dem Finger, und die
  Tastatur liegt richtig, während die Suche noch endet. Neue Schritte in
  `tests/notizen.rs` und `tests/musik_cover.rs`, PC grün.
- **Siebtes Review (23.12., Musik-Runde Z136–Z140):** 21 Befunde, alle
  bestätigt und behoben, zwei davon schwer: Ein grosses Cover konnte
  „Dateien“ wegen Speichermangel beenden (jetzt liest der Leser nur, was er
  braucht, und nimmt ein Cover nur, wenn es passt). Ein Tipp in einem anderen
  Fenster spulte die Musik dahinter. Derselbe Fehler steckte seit längerem im
  Lautstärkeregler des Radios und in den Reglern der Einstellungen; er ist
  überall behoben. Jeder der drei neuen Testschritte (`musik_spulen`,
  `einstellungen`) ist ohne die Korrektur rot.
- [x] **Z153 Automatisch dunkel ohne halb gewechselte Fenster:** Schaltet das
  Design abends um, während ein Programm auf eine Antwort wartet („Datei
  öffnen“, „Löschen?“), konnte sich dessen Fenster erst nach der Antwort neu
  zeichnen. Der Wechsel wartet jetzt so lange. Nachweis: `tests/dunkel.rs`
  (vorher rot).
- [x] **Z154 Ein Fenster je Programm:** Ein Doppeltipp auf ein Symbol öffnete
  das Programm zweimal, und ein Tipp auf ein schon offenes Programm noch
  einmal; auf dem kleinen Bildschirm verdeckte das zweite nur das erste. Jetzt
  kommt das offene nach vorn, auch verkleinert, vom Desktop, aus Startmenü,
  Ordner und Suche. Ein weiteres Fenster öffnet „Neues Fenster“ im Menü des
  langen Drucks. Im Stil „KolibriOS“ wie früher. Schliesst sich das Programm
  gerade noch (es speichert), öffnet der Tipp es neu, statt das verschwindende
  Fenster zu holen. Nachweis: `tests/einmal_offen.rs` (vorher rot).
- [x] **Z155 Affentest:** tippt, wischt, hält, zieht und trommelt zufällig in
  allen Programmen, Menüs, Einstellungen und auf der Tastatur
  (`tests/affe.rs`, 64 und 32 Bit, bei jeder Testreihe 250 Schritte). Zum
  Einstand 32 Läufe mit verschiedener Saat in allen drei Stilen, hell und
  dunkel, 31 800 Schritte: kein Absturz, kein Hänger; Bilder daraus
  durchgesehen (Z154 und Z157 fielen dabei auf).
- [x] **Z156 Menü in der Taskleiste:** Langer Druck auf ein Programm in der
  Taskleiste zeigt seinen Namen, „Neues Fenster“ und „Schliessen“ (vorher wie
  ein Tipp; die Symbole stehen dort ohne Namen). Im Stil „KolibriOS“ wie
  früher. Nachweis: `tests/einmal_offen.rs`, Bild `z156_leistenmenue`;
  Z154 und Z156 am Guition getippt: `nachweise/z81/guition_einmal.jpg`.
- [x] **Z157 Name der Notiz folgt der ersten Zeile:** Eine neue Notiz speichert
  sich in einer Pause oder beim Zuklappen der Tastatur; war das mitten im
  Wort, hiess sie danach für immer „Ein“ statt „Einkauf“. Jetzt benennt das
  Speichern die Datei mit um, solange ihr Name aus der ersten Zeile stammt
  (auch „Einkauf 2“). Wer der Datei selbst einen Namen gibt, behält ihn. Im
  Stil „KolibriOS“ wie früher. Nachweis: `tests/notizen.rs` (vorher rot); am
  Guition im internen Speicher getippt, Log: `gespeichert …/zei.txt (3 Byte)`,
  dann `…/zeit.txt (4 Byte)`, sieben Notizen vorher und nachher.
- [x] **Z158 Offene Notiz in der Liste:** Bei mehr als vier Notizen stand die
  eben geschriebene oder über Widget und Suche geöffnete Notiz oft ausserhalb
  der Liste. Die Liste rollt jetzt zu ihr. Nachweis: `tests/notizen.rs`
  (vorher rot), Bild `z158_liste`.
- [x] **Z159 Offene Fenster wechseln ganz mit:** Nach einem Wechsel der Sprache
  behielten 19 von 23 Programmen den alten Titel („Clock“ über deutschem
  Inhalt): Der Kern nahm einen Titel nur an, solange das Fenster keinen hatte.
  Jetzt gilt ein neuer Titel; einer aus Funktion 71 bleibt. Der App-Store
  zeigte seine Symbole nach einem Wechsel der Akzentfarbe weiter in der alten.
  Nachweis: `tests/umschalten.rs` vergleicht jedes Programm nach dem Wechsel
  von Sprache, Design, Akzentfarbe und Symbolen mit einem frisch geöffneten
  (beides vorher rot). Offen: Die Meldung vom letzten Laden in Nachrichten
  und WLAN-Analyse bleibt bis zum nächsten Laden in der alten Sprache (behoben mit Z165).
- [x] **Z160 Warnungen im dunklen Stil „KolibriOS“ lesbar:** „Nicht
  gespeichert“ stand dunkelrot auf Dunkelgrau (Kontrast 2,5); jetzt hellrot
  (6,3). Sonst ist der Stil unverändert.
- [x] **Z161 Freier Speicher in der Taskleiste (PR 11, geändert):** Schalter
  in Personalisieren, zuerst aus; zwei Zeilen „5.0 MB / frei“ zwischen
  Tastatur und WLAN, ein Tipp öffnet den Task-Manager, nie im Stil
  „KolibriOS“. Nicht übernommen: zwei Zahlen SYS und POOL. Nachweis:
  `tests/speicheranzeige.rs` (Finger), Bild `z161_speicher`.
- [x] **Z162 Drittes Board, Waveshare 10.1 Zoll (PR 6):** auf den heutigen
  Stand gebracht (Akku und LoRa je Board, alle Komponenten fest in
  `components_lcd_x.lock`), Ständer mit Lizenzangabe in
  `esp32/gehaeuse/lcd-x-stand/`. Nur aus dem Quelltext, keine Release-Dateien.
  Nachweis: baut, 5 968 096 von 6 225 920 Byte; die beiden anderen Boards
  bauen weiter (Waveshare 5 984 080, Guition 5 975 312 von 6 094 848 Byte);
  Tests zu Bildlage und Touch in `pudding-core`. Nicht am Gerät geprüft: das
  Board ist nicht hier, erni4711 soll es nachsehen.
- [x] **Z163 Temperatur und Feuchte im Raum (PR 10):** Fühler SHT3x am
  I²C-Bus, einmal beim Start gesucht; ohne ihn läuft kein Faden. Das Wetter
  zeigt die Werte rechts neben dem Wetter von draussen, auch ohne Ort und
  WLAN. Nachweis: Prüfsumme und Umrechnung mit den Werten des Datenblatts,
  `tests/wetter.rs`, `tests/wetter_raum.rs`, Bilder `z163_*`. Mit einem
  echten Fühler nicht geprüft (keiner da).
- [x] **Z164 Dateien über WLAN: Ordner anlegen, umbenennen, löschen (statt
  FTP, PR 8):** Umbenennen und Löschen erst nach dem Schalter am Gerät, beim
  nächsten Öffnen wieder aus; Gelöschtes liegt im Papierkorb der Karte, der
  von aussen gesperrt ist. Nachweis: `tests/dateiserver_aendern.rs`, Seite im
  Browser bedient (Rückfrage, Fehlertext), Bilder `z164_*`. Am Board nicht
  geprüft (keine SD-Karte da).
- Review (24.12., Subagent, Z161–Z164): sechs Befunde, alle im Code
  nachgesehen und behoben. Der Papierkorb war von aussen noch zu füllen und
  liess sich durch eine Datei ersetzen; eine gefälschte Herkunftsliste auf der
  Karte konnte beim Wiederherstellen in den internen Speicher führen (jetzt
  nie von der Karte dorthin); der Schalter verlor Tipps, solange ein Browser
  eine Verbindung auf Vorrat offen hielt (Test vorher rot); das dritte Board
  trug die Kennung des ersten (jetzt `esp32os-lcd-x`); das Quellen-Skript
  brach mit Entwicklermodus an einem Link im Link ab; die Schnelleinstellungen
  blieben offen, wenn man auf den rechten Teil der Speicheranzeige tippte.
- [x] **Z165 Freier Speicher überall gleich:** Am Guition stand in der
  Taskleiste „15 MB free“ und daneben im Task-Manager „PSRAM free: 1.3 MB“:
  Er zählte den Pool der Programme nicht mit. Dazu folgen die Meldungen in
  den Nachrichten und im WLAN-Analyzer jetzt einem Sprachwechsel. Nachweis:
  Tests vorher rot, jetzt grün (`taskmanager_speicher`, `rss`; `umschalten`
  prüft beide Programme mit).

- [x] **Z166 Passwörter und Prüfsummen wie der Rest:** Beide schrieben noch in
  der Pixelschrift, immer englisch, mit Titeln wie „/rd/1/x.bin - thashview
  2.6.2“. Jetzt glatte Schrift, die Sprache des Systems (auch im offenen
  Fenster) und Titel wie im Startmenü. Im Stil „KolibriOS“ bleibt jeder
  Bildpunkt wie vorher (Bilder mit altem und neuem Code verglichen: nur die
  Uhr anders). Dabei gefunden: „Einfügen“ in den Prüfsummen kopierte einen
  Puffer auf sich selbst (im Debug-Bau ein Abbruch, behoben). Nachweis:
  `thashview`, `c_programme`, `umschalten` (jetzt auch in 32 Bit in der
  Testreihe), Bild `z166_pruefsummen`.
- [x] **Z167 Paare mit den neuen Symbolen:** Mit neuen Symbolen zeigen auch die
  Karten zwanzig farbige Formen statt der alten KolibriOS-Bilder. Nachweis:
  Test `formen_verschieden`, Bild `paare_gewonnen`.
- [x] **Z168 Vorschaubilder in „Datei öffnen“:** Bilder zeigen, was darin ist,
  im Hintergrund geladen wie in „Dateien“. Der Titel des Dialogs folgt jetzt
  einem Sprachwechsel. Nachweis: Test `einstellungen` (alle drei sichtbaren
  Bilder haben eine Vorschau), Bild `z81_dateidialog`.

- [x] **Z169 Fenster heissen wie ihr Symbol:** Fünf Programme hiessen im
  Fenster anders als im Startmenü („Vier in einer Reihe“ statt „Viererreihe“,
  „Nachrichten (RSS)“, „Internetradio“, „Netzwerk-Werkzeuge“, die Konsole
  „SHELL 0.8.4“; diese im Stil „KolibriOS“ weiterhin). Nachweis: `umschalten`
  prüft den Namen aller Programme in beiden Sprachen (vorher rot).

- [x] **Z170 Konsole: Eingabezeile bleibt sichtbar:** Nach einer längeren
  Ausgabe stand die Eingabe hinter der Bildschirmtastatur, man tippte blind.
  Ursache: Die Tastatur ist höher als der halbe Schirm; eine Zeile im
  mittleren Streifen kommt weder oben noch unten an ihr vorbei. Jetzt rückt
  die Konsole ihre Zeilen darüber und zeigt ohne Tastatur wieder alles. In
  allen Stilen. Nachweis: Test `konsole_sicht` (vorher rot: Zeile bei 205,
  Tastatur ab 126), Bilder `z170_konsole`, `z170_konsole_ganz`. Alle anderen
  Textfelder in 29 Tests mit Eingaben nachgemessen: Nur ein Beispielprogramm
  (4 Punkte) liegt noch teilweise dahinter.
  Beim Ansehen am Guition gefunden: Nach der Ausgabe rutschte die Tastatur
  48 Punkte tiefer, der nächste Buchstabe traf die falsche Taste („u3p“ statt
  „help“). Die Konsole meldet jetzt wie die Notizen den ganzen Bereich über
  der Tastatur; sie steht von Anfang an fest. Test vorher rot (78 → 126).

- [x] **Z171 Beenden mitten im Dialog (nur PC):** Der Affentest brach etwa in
  einem von zwanzig Läufen ab. Am PC beendet der Kern ein Programm, indem er
  dessen Stapel zurückrollt; die C-Schnittstellen von Dialogen, Feldern,
  Dateien, Netz und Browser liessen das nicht durch. Am Gerät endet ein
  Programm anders, dort trat es nicht auf. Nachweis: Test `c_beenden`
  (Prüfsummen im Datei-Dialog und Browser mit offenem Menü beenden; vorher
  rot), Affentest 32 Läufe grün.

  Gemeinsamer Nachweis Z166–Z171 (24.12.): volle Testreihe, 1195 Tests grün
  (die beiden Kern-Teile nach einer Korrektur an einem Kern-Test einzeln
  wiederholt), drei Boards gebaut (5 983 808 von 6 094 848 Byte am Guition),
  Szenen `c_programme` und `konsole` am Guition: 8 Bilder, 0 Abstürze.

## Prüfung von 1.4 (24.12.; auf Wunsch des Nutzers vorerst kein Release)

- [x] **Z172 Prüfung vor dem Release:** Fünf unabhängige Prüfer lasen den
  Unterschied zu 1.3 (Update und Einstellungen, Kern, Netz und fremde Dateien,
  Daten und Sperre, Texte), ein zweiter Durchgang zweifelte jeden Befund an.
  Behoben:
  - Stopp und Schlummern auf dem Sperrbild liessen die Uhr weiter klingeln,
    bis zu eine Minute; für einen Timer stand dort „Schlummern“, das nichts
    tat (jetzt nur ein breites „Stoppen“). Test `sperre`, vorher rot.
  - Zwei Kalenderfenster überschrieben sich gegenseitig die Termine; jetzt
    liest der Kalender vor jeder Änderung frisch und zeigt fremde sofort. Ein
    Lesefehler überschreibt die Datei nicht mehr. Test `termine`.
  - Die eingebettete Vorschau mancher Handyfotos (512 × 384) sprengte den
    Speicher von „Dateien“; sie wird jetzt schon beim Dekodieren verkleinert.
    Test `dateien_vorschau`, vorher rot.
  - „Dateien über WLAN“ baute die Seite am Stück; ab etwa 350 Dateien mit
    erlaubtem Löschen endete das Programm. Jetzt geht sie in Stücken hinaus.
    Test mit 1500 Dateien in `dateiserver_aendern`, vorher rot.
  - Titel in einer Schrift, die fehlt (Japanisch …), standen leer in der
    Musikliste; jetzt steht der Dateiname da.
  - Fehlte beim Wechsel aus „KolibriOS“ der Speicher für die glatte Schrift,
    startete das Gerät neu; jetzt zeichnet bis dahin die alte Schrift.
  - Texte: Hinweis, dass das meiste Neue „Liquid Glass“ oder „Schlicht“
    braucht; Papierkorb nur mit Ordner `ESP32-OS`; was nur am PC geprüft ist.
  Bekannt und selten: Zwei Fenster von Radio, Nachrichten, Wake-on-LAN oder
  WLAN-Karte (nur über „Neues Fenster“) speichern ihre Liste noch jeweils
  ganz; das zuletzt gespeicherte gilt.
  Nachweis: volle Testreihe, 1197 Tests grün (das Bild des Info-Fensters mit
  der neuen Versionsnummer danach erneuert und wiederholt); Release-Dateien
  beider Boards gebaut und geprüft (`docs/nachweise/v14/`), Update 1.3 → 1.4
  über WLAN am Guition, bitgleich. Der Text für das Release liegt lokal.

## Höchstleistung (Ziel des Nutzers vom 24.12. abends)

Beide Boards fühlen sich an wie ein High-End-Gerät: alles in der nativen
Auflösung des Displays gezeichnet, höchste Bildrate des Displays, kein
ausgelassenes Bild, Reaktion auf eine Berührung in zwei Bildern. Kein Release,
keine C6-Firmware, keine eFuses; weder Auflösung, Funktionen, Effekte noch
Tests kürzen. Reihenfolge: messen, suchen, beheben, nachprüfen.

- [x] **H1 Displays:** native Auflösung und höchste erlaubte Bildrate je
  Board aus Datenblatt, Treiber und Pixeltakt; am echten Bildwechsel messen.
  Gemessen (24.12., Messprogramm `panelmess`, 300 Bildwechsel): Waveshare
  66,060 Hz (vorher 55,0), Guition 60,463 Hz (jetzt mit den erlaubten 550
  statt 750 Mbit/s je Leitung), Fehlerzähler beider Panels 0. Quellen,
  Messwerte und Entwurf: `docs/development/NATIV.md`, Protokolle
  `docs/nachweise/h1/`. Offen: Nachweis im normalen System.
  Nachweis: im normalen System 66,1 Bilder/s am Waveshare und 60,5 am
  Guition; Messprogramm 66,060 und 60,463 Hz. (waveshare_k39, guition_k39
  board_log.txt; docs/nachweise/h1)
- [x] **H2 Messwerkzeug:** je Ablauf Zahl der Bilder, ausgelassene Bilder,
  längste Bildzeit, Verzögerung vom Touch bis zum Bild; abschaltbar.
  Fertig im Arbeitsbaum (`flussmesser.rs`, Zeilen `MESSUNG …`).
  Nachweis: `flussmesser.rs` liefert je Ablauf Bilder, ausgelassene Bilder,
  längste Bildarbeit und Reaktion in Bildwechseln; gemessen wird nur auf den
  Befehl `!mess`, sonst ist es aus. (waveshare_k40/tabelle.md: 151 Abläufe)
- [x] **H3 Ausgangswerte** beider Boards: alle Programme öffnen, scrollen,
  schliessen; Start, Speicher; auch unter Last (Download, Browser).
  Gemessen: Guition 159 Abläufe, 3173 Bilder, 1299 ausgelassen, 1962
  Berührungen zu spät; Waveshare Fenster ziehen 29 Bilder, 60 ausgelassen,
  längste Bildzeit 56 ms. Offen: unter Last, Startzeiten.
  Nachweis: Ausgangswerte in `docs/nachweise/h3/`; unter Download Waveshare
  590 von 753 und Guition 82 von 934 Bildern ausgelassen (k15); Desktop
  bereit: Waveshare 1440 ms, heute 625 ms, Guition 583 ms, heute 509 ms.
  (waveshare_k40, guition_k40 board_log.txt)
- [x] **H4 Native Auflösung:** Heute zeichnet der Kern 640 × 360 Punkte und
  rechnet das Bild auf 1280 × 720 (Waveshare) bzw. 800 × 480 (Guition) hoch.
  Künftig zeichnet er jeden Punkt des Displays selbst: Glas, Schrift,
  Symbole, Bilder, auch während Animationen.
  Im Arbeitsbaum fertig für beide Massstäbe (Oberfläche, alle Stile,
  Bildprogramme, Browser, Konsole, Fernbedienung, Bildschirmfoto); Guition
  läuft so, Waveshare folgt.
  Nachweis: Der Bildspeicher hat 720 × 1280 (Waveshare) und 480 × 800 Punkte
  (Guition), Fotos aller Bildschirme; Tests schau_5, schau_8, kacheln,
  nativ_bilder grün. (waveshare_fo26, guition_fo26)
- [x] **H5 Bildrate:** jedes Bild rechtzeitig fertig, kein Tearing.
  **Endstand (28.12.):** Bei gewöhnlicher Bedienung (rund 150 Bewegungen, am
  echten Bildwechsel gemessen) Guition 0 von 4938 Bildern ausgelassen, vorher
  1299; Waveshare 7 von 6762, vorher 2676. Rollen auf beiden 0. Die 7 fallen
  beim Ziehen eines grossen Fensters an: Grenze des Speichers, siehe K109,
  K146, K159. Tabellen in `docs/nachweise/h3/`.
  Guition: 1299 → 4 ausgelassene Bilder in 161 Abläufen (25.12., Stand k4);
  mit dem Kern-Rollen und Antippen (k5, längerer Ablauf) 80 in 158, alle
  beim Rollen und in Nachrichten. Waveshare: 2696 → 1264 → 572 (k5): Fenster
  ziehen je 10 von 90, Öffnen 1–3, Rollen 33 ms je Bild. Ab k6 derselbe
  Ablauf mit Antippen (rund 155 Abläufe je Board): Guition 5, dann **3**
  (k7, alle beim Öffnen des Wetters); Waveshare 312, dann **153** (k7). Dort
  übrig: Fenster ziehen 1–3 von 90, Seitenwechsel bei grossen Fenstern,
  Schliessen, App-Store rollen. k8 (längere Übergänge auf grossen Flächen):
  Öffnen 0 statt 15, aber Schliessen 62 statt 35, zusammen 169. k9 (143 statt
  178 Stücke beim Ziehen): **109** von 5333 Bildern in 151 Abläufen, längste
  Bildarbeit 28,7 ms; Titel ziehen 7 statt 61. Guition k9: 4 von 4486 (Wetter
  öffnen, Browser). k10 (Schliessen, Minimieren und Seitenwechsel zeichnen nur
  noch, was sich ändert; Browser und zwölf weitere Programme rollen im Kern):
  Waveshare **28** in 153 Abläufen, davon 13 App-Store rollen und 6 Kalender
  ziehen; Öffnen, Schliessen, Menüs und Seitenwechsel 0. Guition 3, alle beim
  Öffnen des Wetters: Die Bildschirmtastatur legte ihr Fenster als gewöhnliches
  Fenster an, der Rahmen des vorderen wurde zweimal gezeichnet (31 ms).
  Behoben: Systemfenster wählen ihre Ebene vor dem Entstehen, Rahmen
  entstehen ohne Sperre der Fensterwelt. k11 (`f4425ac1`): **Guition 0** von
  4558 Bildern in 159 Abläufen, längste Bildarbeit 20,1 ms; Waveshare **23**
  von 5701 in 151, längste 24,9 ms, davon App-Store rollen 6 (16,6 ms je Bild,
  Zeit bis zum nächsten Bild 15,1), Wetter ziehen 3, je eines beim Ziehen von
  14 Fenstern (14,4 ms im Mittel). k12: Guition wieder **0** von 4378 in 155
  Abläufen, längste Bildarbeit 20,0 ms, 0 Abstürze, erster Lauf mit dem
  Flash-Takt 80 MHz (Bootmeldung „clock div:1“). Das Waveshare-Abbild war mit
  6 250 096 Bytes grösser als sein Platz (6 225 920) und liess sich nicht
  aufspielen; am Board änderte sich nichts. Platz schaffen: Dialoge,
  Standardbibliothek und Startarbeiten auf Grösse übersetzt, TLS nur noch als
  Aufrufer. k13 passte auf keines der Boards. Seit dem Schalter `+relax` (der
  Linker kürzt Aufrufe aus Rust, 25 515 Stück) ist das Waveshare-Abbild 110 KB
  kleiner: 6 179 664 Byte. k15 am Waveshare: 205 von 5760 ausgelassen in 153
  Abläufen, längste Bildarbeit 79,8 ms, 0 Abstürze, der Browser startet dort
  zum ersten Mal. Es sind neue Fälle dabei (Kalender am Finger 75, PDF,
  Bildbetrachter und Browser bei Speichernot 120); zwei Ursachen sind im Stand
  k16 behoben (`gepackt.rs`, `jpeg.c`), der Kalender ist offen.
  App-Store ziehen am Waveshare braucht 16,9 ms je Bild (erlaubt 15,1), davon
  „Rollen“ rund 10 ms über beide Kerne. Vermutung, noch nicht gemessen: Die
  weichen Ränder oben und unten (`Laeufer::zeichnen`, `mischen_zeile_genau`)
  mischt die CPU einzeln, weil jede Zeile einen anderen Anteil hat; alles
  andere geht schon mit Vektorbefehlen. Nächster Schritt: ein Vektorbefehl
  „mischen mit a von 32“ (je Farbanteil (u·(32−a) + f·a) >> 5; Grün geht an
  seinem Platz, 63·32·32 passt in 16 Bit), bitgleich mit `mischen565`, geprüft
  beim Start wie die übrigen (`firmware/src/glas.rs`). Gebaut (7aae7955 im
  Arbeitsbaum), Messung steht aus.
  k15 am Guition: 30 von 4496 ausgelassen in 151 Abläufen, alle im Kalender.
  Zweiter Ablauf (Fensterwechsel, Übersicht, Tastatur, Spiele): 10 von 818,
  alle beim Wechseln, Minimieren und in der Übersicht.
  - [x] **Während eines WLAN-Downloads ruckelt es stark** (k15): Waveshare 590
    von 753 Bildern ausgelassen in 32 Abläufen, längste Bildarbeit 170,9 ms;
    Guition 82 von 934 in 31, längste 139,6 ms. Ursache: Die Aufgaben von
    WLAN-Treiber und TCP/IP (Priorität 22 und 18) verdrängten das Zeichnen (5).
    Jetzt 4 (000e2ce9). k18: Waveshare 126 von 1082, Rollen 0; übrig sind
    grosse Fensterzüge (18 von 73). Die Messhilfe `durchsatz` lief selbst mit
    5 und störte mit (7d561d3a behoben), neue Messung k19 läuft, dazu derselbe
    Ablauf ohne Download zum Vergleich. **p3 bei 22 Mbit/s:** Waveshare 35 von 1435 ausgelassen (k15: 590 von 753), Rest: PSRAM, siehe unten. Guition 16 von 1176: Der Grund unter der Liste fand keinen Speicher, behoben in 3db72097.
  - [x] **Fensterwechsel hält die Anzeige bis 75 ms an** (Waveshare 180 ms;
    behoben, k17: höchstens 33,8 ms und 5 von 727 ausgelassen, vorher 45 von
    701; Guition 22,7 ms und 2 von 800, vorher 87,7 ms)**:** `Welt::aktivieren`
    zeichnet Rahmen und Kopf des alten und des neuen aktiven Fensters, während
    die Fensterwelt gesperrt ist (Protokoll: „Ausgabe auf @taskbar in
    sys.rs:1970: 8x, 348 ms, längstens 75 ms“). Lösung: wie beim neuen
    Fenster nur vormerken (`rahmen_offen`) und ohne Sperre nachziehen
    (`rahmen_nachziehen`), am besten im Faden des betroffenen Programms, wenn
    es ohnehin auf Ereignisse wartet (`warten_auf`); ist es beschäftigt, nach
    rund 150 ms wie bisher. Betrifft auch `minimieren`, Tippen auf ein
    Fenster dahinter und `maximieren_umschalten`.
  Für die Fensterzüge (25.12., im Arbeitsbaum, am Board noch zu messen):
  - Ursache nachgerechnet: Ein grosses Fenster kostet fast einen ganzen
    Bildwechsel. Fängt das erste Bild irgendwo dazwischen an, bleibt für das
    zweite kein Vorrat; es fehlt in jedem dritten bis vierten Zug. Jetzt
    beginnt das erste genau mit dem Bildwechsel und legt einen Wechsel Vorrat
    an (`pudding_core::bildfolge`): in 200 nachgestellten Zügen 0 Aussetzer,
    jede Berührung nach höchstens zwei Bildern.
  - Verworfen: einfarbige Flächen beim Ziehen stehen lassen. An den 53 Fotos
    vom Waveshare gemessen blieben 0 bis 1 % der Fläche gleich (Glas hat
    überall einen feinen Verlauf), nur in „Malen“ 52 %.
  Für das Rollen: Kacheln, in denen vorher und nachher nichts steht, bleiben
  unberührt (Test `rollen_leer`).
  **Netz und Anzeige, weiterer Ansatz verworfen (26.12.):** Mengen je Bild
  begrenzt (4, 8, 16 KB) statt gewartet: App-Store-Listen unter Download 0 bis
  1 ausgelassen und 3 bis 5 spät, ohne Grenze 0 bis 1 und 5 bis 7. Kein klarer
  Gewinn; der Sprung gegenüber früher (22 bis 27) kam von geraden Bildern (K166). **Stand p3 (26.12.):** Guition 5905 Bilder in 183 Abläufen, 0 ausgelassen (vorher 1299); Waveshare 7344 Bilder, 12 ausgelassen (vorher 2676). **Grenze der Hardware, belegt (26.12., Messbau mit Zeiten je Bildstück):** Beim Ziehen eines grossen Fensters ändern sich 217 600 von 230 400 Punkten. Von zweimal 13,6 ms rechnen die Kerne 5,4 ms, 2,7 ms kosten Cache und Aufträge, 13 ms warten sie auf die DMA. Der ganze Schirm braucht allein 12,3 ms (gerade) bis 17 ms (krumm) bei 15,14 ms je Bild. Die DMA überträgt schon 128 Byte am Stück, und 250 MHz für den PSRAM gibt es erst ab Chip-Revision 3 (hier 1.3). Versucht: acht Reihen zugleich, ein Bild Vorlauf, nur das Kartenbild für verdeckte Kacheln, Kopieren mit der CPU (K159), Mengen je Bild fürs Netz.
- [x] **H6 Berührung:** sichtbare Reaktion nach höchstens zwei Bildern;
  Inhalte kleben am Finger, jede Animation lässt sich unterbrechen.
  **Endstand (28.12.):** Zu späte Reaktionen in denselben Abläufen Guition
  1823 → 0, Waveshare 1212 → 8. Im ganzen Ablauf mit allen Programmen zählt
  die Messung am Waveshare 13, am Guition 4. Davon am Waveshare sieben mit
  drei statt zwei Bildwechseln (15 ms mehr, meist beim Ziehen grosser
  Fenster, siehe H5), am Guition eine. Die übrigen sind keine: Uhr, Wetter,
  Radio und WLAN-Analyse änderten nach der letzten Berührung nichts
  Sichtbares, und im PDF-Betrachter hatte sich der Finger noch keine 8 Punkte
  bewegt (darunter gilt er als Tipp).
  Gemessen (k10, 25.12.): Waveshare 168 von 3612 Berührungen später als zwei
  Bilder, Guition 57 von 3691. Fensterzüge und Listen im Mittel 2,0 bzw.
  1,1 Bildwechsel. k11: 109 von 3751 und 59 von 3683. Davon noch offen:
  - [x] Antippen: Nach dem Loslassen vergehen 4 bis 14 Bildwechsel, bis die
    neue Seite kommt (Einstellungen, Netzwerk, WLAN-Karte, Uhr, Kalender). **p3:** Alle Abläufe „tippen“ antworten nach höchstens zwei Bildwechseln.
  - [x] Blättern folgt dem Finger nicht (Kalender, PDF-Betrachter,
    Bildbetrachter, Zurück vom Rand): Es geschieht erst beim Loslassen
    etwas, bis 41 Bildwechsel nach dem Aufsetzen. **p3:** Kalender 1 bis 3 Bildwechsel statt bis 41; Test `blaettern`.
  - [x] Nachrichten und Wetter stehen still, solange sie laden (Abruf im
    selben Faden): Tippen und Rollen wirken erst danach, bis 57 Bildwechsel.
    Dasselbe im Radio beim Verbinden. (behoben im Arbeitsbaum: eigener Faden,
    `kern::abruf::Nebenher`)
    Nachweis: 6b91c2fe, 2fafb44c; Tests rss, wetter, radio grün. k17 Waveshare: Wetter ziehen, Schwung, zurück je 1 Bild, 0 zu spät
- [x] **H7 Durchgang** durch jedes Programm und jede Einstellung (Abstände,
  Schrift, Farben, Texte, Ladezustände, Fehlermeldungen); Funde hier darunter.
  Erster Durchgang fertig: Systemoberfläche (34 Funde) und Programme (23),
  behoben im Arbeitsbaum.
  **Endstand (28.12.):** Letzte Suchrunde mit dem Endstand: 59 Fotos je Gerät
  aus jedem Programm und jeder Einstellung, dazu 39 aus Browser, Konsole und
  Radio, kein neuer Fund und kein Absturz. Davon noch offen:
  - [x] **Waveshare: Browser und Bildbetrachter starten nicht** („zu wenig
    Speicher“), der PDF-Betrachter nur mit 6,4 statt 8 MB. Seit alles in
    voller Auflösung gezeichnet wird, belegt das System dort 8,8 MB; nach dem
    Bereich des Programms bleibt kein Platz für sein Fenster (1,8 MB).
    Nachweis: f4425ac1, f37bcb50, 2796e3c9; k15 bis k17 am Waveshare: Browser, Bild- und PDF-Betrachter öffnen im Messablauf jedes Mal
  - [x] Wetter: Regen und Wolken laufen nur mit rund 12 Bildern je Sekunde,
    ebenso Klangbilder und andere Bewegung mit festem Takt.
    Nachweis: de7aad44, 0e8fdc22, 6d906adc; k17 Waveshare: Wetter auf 64 Bilder, 0 ausgelassen; Musik 0
  - [x] Glas-Menüs halten die Anzeige beim Öffnen bis 34 ms auf (Waveshare;
    behoben im Arbeitsbaum: Untergrund in Streifen; am Board zu prüfen).
    Nachweis: k17 am Board: Startmenü auf/zu und Schnelleinstellungen auf/zu 0 ausgelassen, höchstens 12,2 ms (Waveshare) und 8,2 ms (Guition)
  - [x] Die Bildschirmtastatur verdeckt Felder in der Bildschirmmitte
    (behoben im Arbeitsbaum: das Fenster rückt hoch; am Board zu prüfen).
    Nachweis: 589216ca; Test tastatur_feld (Fenster rückt hoch und zurück)
  - [x] Rechner und Umrechner zeigen auch auf Englisch ein Dezimalkomma
    (behoben im Arbeitsbaum, am Board zu prüfen).
    Nachweis: 5b7e9f2c; Tests rechner, umrechner; Foto fo17 am Waveshare zeigt den Punkt
  - [x] Rechner: Tasten 35 Punkte hoch; Umrechner: Tauschknopf dicht an den
    Ziffern (behoben im Arbeitsbaum: 40 bzw. 44 Punkte, Tauschknopf zwischen
    den Einheiten).
    Nachweis: Tests rechner, umrechner; Fotos fo17 beider Boards
  - [x] Reiter sind je nach Programm 40, 44 oder 46 Punkte hoch (behoben im
    Arbeitsbaum: überall 44).
    Nachweis: d7df6bb8, 1cd8f250 (ui::REITER_H); Fotos fo17
  - [x] Galerie: „Datei öffnen“ nur 32 Punkte hoch.
    Nachweis: c11e3674: 40 hoch
  - [x] Dateien: Zurück-Knopf eckig; Seitenleiste und Liste auf fester Höhe
    258, am Guition bleiben unten 24 Punkte leer.
    Nachweis: c11e3674, 9ea9dba3; Fotos fo17 am Guition
  - [x] Dialog „Datei öffnen“: ein leerer Ordner ist nur ein Text.
    Nachweis: c11e3674
  - [x] Browser: Seiten bleiben im dunklen Design weiss (Entscheidung).
    Nachweis: da258932: Seiten mit eigenem dunklem Design werden dunkel, alle anderen bleiben hell (wie Safari); Test browser_rollen, Teil „design“
  - [x] Kalender: Tage 32 Punkte hoch (behoben im Arbeitsbaum: mindestens 40).
    Nachweis: aff93cca; Test kalender, Foto fo17
  - [x] Meldungen beim Aktualisieren („Prüfsumme stimmt nicht“) klingen
    technisch (behoben im Arbeitsbaum).
    Nachweis: Test wlan (Update-Abschnitt); Bilder u1_* angesehen
  - [x] `z81_ansicht` und `z82_system` lassen sich nicht mit `--release` bauen
    (behoben im Arbeitsbaum).
    Nachweis: 297901d3
  Zweite Runde: Fotos aller 59 Bildschirme auf beiden Boards (25.12., kein
  Absturz), daraus:
  - [x] Start dauert am Waveshare 1440 statt 892 ms (behoben im Arbeitsbaum:
    kein Speichertest, Panel startet nebenher, Desktop rechnet neben dem
    Startbild; gemessen in k11: 720 ms, Guition 518 statt 583). Der Flash lief
    dabei nur mit 40 statt 80 MHz (behoben im Arbeitsbaum, zu messen).
    Nachweis: k17: Waveshare 795 ms, Guition 505 ms; `bauen_flashen.ps1` schreibt das Abbild mit 80 MHz
  - [x] Ein Programm, das nicht starten kann, meldet nichts.
    Nachweis: d712e875; Meldung nennt, was zu schliessen ist
  - [x] WLAN steht in der Übersicht als „nicht verbunden“, obwohl verbunden:
    Der Funkteil verbindet sich mit seinem eigenen Speicher, das System kennt
    den Namen nicht (behoben im Arbeitsbaum; in k11 kommt der Name auf beiden
    Boards aus dem Funkteil, das Bild der Übersicht fehlt noch).
    Nachweis: Foto fo17 am Waveshare: Übersicht nennt das verbundene Netz (Bild nicht im Repo, der Name ist privat)
  - [x] Wetter-Widget schneidet den Ort ab (behoben im Arbeitsbaum).
    Nachweis: 3835a8f8; Foto fo17: nur die Stadt
  - [x] Dateien: „Intern“ öffnet das technische Wurzelverzeichnis, ohne
    Überschrift; Systemordner stehen zwischen den eigenen; „Papierkorb“ und
    „Notizen“ auch auf Englisch deutsch.
    Nachweis: 5c22790f; Test dateien_intern, Foto fo17: Überschrift, Ordner des Systems blass am Ende
  - [x] Dateien über WLAN ohne SD-Karte: QR-Code, aber nichts zu teilen.
    Nachweis: b2fa034f; Test dateiserver
  - [x] Speicher-Seite ohne SD-Karte: leerer Balken, „Sichern“ wirkt bedienbar.
    Nachweis: fc779924, b3feeb84; Test einstellungen, Foto fo17: Knöpfe blass, Text sagt, was zu tun ist
  - [x] Guition: Trennlinien mal ein, mal zwei Displaypunkte dick.
    Nachweis: dbaa3574; Test kern:mass
  - [x] Guition: Viele Programme lassen unten 24 Punkte leer (Fenster ist dort
    384 statt 360 hoch).
    Nachweis: 9ea9dba3, c11e3674; Fotos fo17 am Guition. Uhr und Zahlenschieber sind bewusst kleine Fenster
  - [x] Browser: Adresszeile zeigt „file:///…“ für die Startseite; Streifen
    neben und unter der Seite; Startseite rollt ein wenig.
    Nachweis: 6f84ecbe; Test browser_rollen
  - [x] Passwörter: Felder nur 22 Punkte hoch, Pixelschrift, leeres Ergebnis.
    Nachweis: 258e581e
  - [x] Widgets: „Akku“ wird auch ohne Ladestandsmessung angeboten.
    Nachweis: 8492ff29
  - [x] WLAN-Analyse: „1 networks“.
    Nachweis: Einzahl und Mehrzahl getrennt (`anzahl`)
  - [x] Spiele: auf 55 Hz abgestimmt, das Waveshare läuft jetzt mit 66 Hz;
    Auflösung, Takt und Bildzeiten je Spiel und Board neu messen. **Erledigt:** Die Stufen richten sich nach der gemessenen Bildrate des Displays (66,06 und 60,46 Hz), gemessen mit p3 und p5 (K158).
  - [x] Zwei Fenster von Radio, Nachrichten, Wake-on-LAN oder WLAN-Karte
    speichern je ihre ganze Liste: Das spätere überschreibt das frühere
    (behoben im Arbeitsbaum: gespeichert wird nur die eigene Änderung auf dem
    neuesten Stand; zwei Fenster bleiben erlaubt).
    Nachweis: cb7194c3; Test zwei_fenster
  - [x] Kommt ein anderes Fenster nach vorn, bleibt die Bildschirmtastatur
    offen und das Fenster mit dem Textfeld angehoben.
    Nachweis: 0bbe2b36; Test tastatur_feld
  - [x] Browser am Waveshare startet nicht („zu wenig Speicher“): Es fehlten
    8 KB am Stück (verlangt 1832, da 1824). Behoben im Arbeitsbaum: Das Bild
    des Schreibtischs wird bei Bedarf gepackt (0,4 statt 1,8 MB, Punkt für
    Punkt gleich), Fensterbilder rücken beiseite.
    Nachweis: wie oben: k15 bis k17 startet er
  - [x] Dateien: Lässt sich ein Ordner nicht lesen, steht unter der
    Fehlermeldung trotzdem „Leerer Ordner“.
    Nachweis: 57573e8c; Test dateien_intern
  - [x] Task-Manager: Zeilen 34 Punkte hoch; „Dateien über WLAN“: ein Knopf 32.
    Nachweis: 8c22fbc4, 8e902cec: 40
- [x] **H8 Abschluss:** Tabelle vorher/nachher, Bilder aller Bildschirme beider
  Boards, zwei Suchrunden ohne Fund, Dauerlauf, Daten auf beiden Boards da.
  **Nachweis (28.12.):** Tabellen vorher und nachher in `docs/nachweise/h3/`,
  Bilder beider Boards in `docs/nachweise/v14/`. Zwei Suchrunden ohne neuen
  Fund. Stresstest 30 Minuten auf beiden Geräten zugleich bestanden. Alle
  Tests: FEHLER=0, ohne Wiederholung. Daten nach dem Aufspielen gelesen und
  mit der Sicherung verglichen: Guition 38 von 38 Dateien gleich, Waveshare
  23 von 23 da, geändert nur das Wetter in den Einstellungen.

### Kritischer Durchgang vom 25.12. (acht Leser, jedes Programm und jede Einstellung)

Geordnet nach Nutzen (5 = stört jeden, 3 = stört manche). Doppelte Funde sind zusammengelegt.

- [x] K01 (5, alltag 0) Schlummern ist unsichtbar und lässt sich nicht abstellen: Der ausgeschaltete Wecker klingelt trotzdem wieder
  Nachweis: 76a9d0bd; Test uhr grün, Bild „Snoozing until"
- [x] K02 (5, alltag 1) Wetter bleibt stehen, solange das Fenster offen ist: Gestern heisst weiter «Heute»
  Nachweis: 76a9d0bd; Test wetter grün: lädt nach 30 min und beim Tageswechsel nach
- [x] K03 (5, browser 0) Ohne WLAN heisst es im Browser „Adresse nicht gefunden“
  Nachweis (Guition, Lauf ohne WLAN 25.12.): Der Browser sagt „No Wi-Fi. Connect in
  Settings, Wi-Fi“, Nachrichten, Dateien über WLAN, Fernbedienung und
  Netzwerk-Tools zeigen „No Wi-Fi“ mit Knopf zum Einrichten; nach dem Verbinden
  lädt die Seite
- [x] K04 (5, browser 1) Downloads laufen völlig stumm: kein Beginn, kein Ende, kein Fehler
  Nachweis: 57db292c; 32-Bit-Tests browser_menue, browser_zurueck, browser_rollen grün
- [x] K05 (5, browser 2) Adressleiste wird beim Antippen gelöscht und bleibt danach leer
  Nachweis: 73faa540; 32-Bit-Tests browser_menue, browser_zurueck, browser_rollen grün
- [x] K06 (5, dateien 0) Musik ist schon offen: Ein in „Dateien“ angetipptes Lied öffnet ein zweites, dauerhaft totes Musikfenster
  Nachweis: fa90447c; Test musik: das angetippte Lied spielt im offenen Musikfenster
- [x] K07 (5, dateien 1) Einfügen läuft blind: kein Zielpfad, keine Anzeige, kein Abbrechen, und ungeduldige Tipps legen weitere Kopien an
  Nachweis: 25ffde3b; Test dateimanager: Ziel, Fortschritt, Abbrechen, keine zweite Kopie
- [x] K08 (5, desktop 0) „Neustart“ und Spielstart werfen Offenes sofort und ohne Rückfrage weg
  Nachweis: ea7c7516; Tests spiele und sicherung grün: Neustart und Spielstart schliessen erst, was offen ist
- [x] K09 (5, einstellungen 0) Falsches oder geändertes WLAN-Passwort: keine neue Eingabe, bei gemerkten Netzen eine Sackgasse
  Nachweis: (WLAN-Helfer) Test wlan grün: Der Dialog kommt mit dem getippten Text wieder; ein geändertes Passwort lässt sich neu eingeben
- [x] K10 (5, sperre 0) Mitteilungen und Termin-Erinnerungen gehen bei gesperrtem oder dunklem Gerät verloren
  Nachweis: 4b5992a2 und 4919fbaf; Test sperre grün: Mitteilung wartet unter der Sperre, steht auf dem Sperrbild und wächst nach dem Entsperren neu auf
- [x] K11 (5, spiele 0) Schliessen wirft die laufende Partie weg (alle kleinen Spiele ausser Schach)
  Nachweis: 212c364b; Test partie_weiter grün: jede kleine Partie geht nach dem Schliessen weiter
- [x] K12 (5, werkzeuge 0) In Notizen lässt sich nichts kopieren und nichts einfügen
  Nachweis: 218ccc3c; Tests notizen, notizen_markieren: markieren, kopieren, ausschneiden, einfügen per Touch
- [x] K13 (4, alltag 2) Uhr mit X schliessen, während es klingelt, verwirft den laufenden Timer und die Stoppuhr
  Nachweis: 76a9d0bd; Test uhr grün: das X hält beim Klingeln nur das Klingeln an
- [x] K14 (4, alltag 3) Umrechner: Die erste Ziffer hängt sich an die vorgegebene 1, aus 5 wird 15
  Nachweis: 76a9d0bd; Test umrechner grün
- [x] K15 (4, alltag 4) Neuer Termin: Ein Tippfehler bei der Uhrzeit wirft alles weg, und Abbrechen am Schluss speichert trotzdem
  Nachweis: 76a9d0bd; Test termine grün
- [x] K16 (4, alltag 5) Termine lassen sich nicht ändern, nur löschen und neu tippen
  Nachweis: 76a9d0bd; Test termine grün: antippen, ändern, speichern
- [x] K17 (4, alltag 6) Radio und Musik sperren sich gegenseitig: «Ton ist von anderem Programm belegt», auch wenn nichts spielt
  Nachweis: fa90447c; Tests radio, musik: wer zuletzt startet, bekommt den Ton
- [x] K18 (4, alltag 7) Weckzeit stellen: ein Tipp je Minute, und danach ist der Wecker immer noch aus
  Nachweis: 76a9d0bd; Test uhr grün: Wischen dreht die Ziffern und schaltet ein
- [x] K19 (4, browser 3) Breite oder vergrösserte Seiten lassen sich nicht zur Seite schieben
  Nachweis: 42ad2e9c, 5e54bca1; 32-Bit-Tests browser_menue, browser_zurueck, browser_rollen grün
- [x] K20 (4, browser 4) RSS „Im Browser“ öffnet die Meldung nicht, wenn der Browser schon offen ist
  Nachweis: 92043c68; Tests rss, browser_menue grün
- [x] K21 (4, browser 5) Lesezeichen und Verlauf lassen sich nicht löschen, der Stern schweigt
  Nachweis: ce6e076d; 32-Bit-Tests browser_menue, browser_zurueck, browser_rollen grün
- [x] K22 (4, browser 6) Startseite: Feld verspricht „Adresse eingeben“, sucht aber nur; eigene Lesezeichen fehlen
  Nachweis: d0cd575d; 32-Bit-Tests browser_menue, browser_zurueck, browser_rollen grün
- [x] K23 (4, dateien 2) Musik sucht nur in einem einzigen Ordner, und der Hinweis dazu führt in eine Sackgasse
  Nachweis: fa90447c; Test musik: mehrere Ordner, neuer Hinweis
- [x] K24 (4, dateien 3) Papierkorb: Es gibt zwei, man sieht nicht welchen, und eine dort eingefügte Datei kommt nie mehr heraus
  Nachweis: 25ffde3b; Tests dateimanager, papierkorb_herkunft: ein Papierkorb, Eingefügtes kommt wieder heraus
- [x] K25 (4, dateien 4) Dateien kennt keine Mehrfachauswahl
  Nachweis: 25ffde3b; Test dateimanager
- [x] K26 (4, dateien 5) Offene Listen veralten: „Dateien“ und „Bilder“ zeigen weder neue noch gelöschte Dateien
  Nachweis: 25ffde3b, 74f764dd; Tests dateimanager, galerie
- [x] K27 (4, desktop 1) Fenster in der Übersicht schliessen: Karte kommt kommentarlos zurück, der zweite Versuch verwirft Ungespeichertes
  Nachweis: 4b5992a2; Test uebersicht grün: Fenster kommt mit seiner Warnung nach vorn, Text bleibt
- [x] K28 (4, desktop 2) Wetter-Widget zeigt tagealte Werte, als wären sie von jetzt
  Nachweis: 76a9d0bd; Test widgets grün
- [x] K29 (4, desktop 3) Widget lang drücken: kein „Entfernen“
  Nachweis: 4b5992a2; Test anordnen grün, Menüeintrag „Widget entfernen"
- [x] K30 (4, desktop 4) Kachel „Dunkel“ in den Schnelleinstellungen schaltet „Automatisch“ still und dauerhaft ab
  Nachweis: 4b5992a2; Test schnell_platte grün: „Automatisch" bleibt, der Tipp gilt bis zum nächsten Wechsel
- [x] K31 (4, desktop 5) „Touchpad ein“ im Startmenü: ein neugieriger Tipp, und Tippen trifft nicht mehr, was unter dem Finger liegt
  Nachweis: 4b5992a2; Rückfrage „Touchpad-Modus" vor dem Einschalten
- [x] K32 (4, desktop 6) Suche findet „Helligkeit“, „Hintergrund“, „PIN“ oder „Neustart“ nicht
  Nachweis: 4b5992a2; Modultest der Suche grün (hellig, hintergr, pin, neust, sperr)
- [x] K33 (4, einstellungen 1) Update und Zurückholen starten sofort neu und umgehen die Rückfrage, die «Neustart» im Menü hat
  Nachweis: 4b5992a2; Test wlan grün: Installieren, dann Knopf „Jetzt neu starten"
- [x] K34 (4, einstellungen 2) Datum & Zeit: «Uhr stellen» stellt eine veraltete Zeit und bestätigt nichts
  Nachweis: 4b5992a2; Test uhr grün, Bestätigung „Uhr gestellt"
- [x] K35 (4, einstellungen 3) PIN: mit einem Tipp entfernbar, im Klartext getippt, beim Vergessen kein Weg zurück
  Nachweis: 4b5992a2; Test energie grün: Ziffernfeld, Ändern und Entfernen nur mit der alten PIN
- [x] K36 (4, einstellungen 4) Verstecktes WLAN lässt sich gar nicht verbinden
  Nachweis: Test wlan grün: „Anderes Netz…“ verbindet mit einem versteckten Netz. Im Stil „KolibriOS“ bewusst nicht (dort alles wie früher)
- [x] K37 (4, einstellungen 5) Beim Verbinden ist die Seite bis zu 25 Sekunden taub, auch der sichtbare Knopf «Trennen»
  Nachweis: Tests wlan, ersteinrichtung grün: Trennen, Rollen und Wechseln gehen beim Verbinden
- [x] K38 (4, sperre 1) Akku wird leer, ohne dass das Gerät je warnt
  Nachweis: 4b5992a2 und b3feeb84; Test energie grün: je eine Warnung unter 20 und 10 %, auch im Ruhezustand gemessen
- [x] K39 (4, sperre 2) „Sperren nach 30 min“ sperrt schon nach 2 Minuten
  Nachweis: 4b5992a2; Test energie grün: dunkel, aber erst nach der gewählten Zeit gesperrt
- [x] K40 (4, sperre 4) PIN vergessen ist eine Sackgasse ohne jeden Hinweis
  Nachweis: 4b5992a2; Hinweis auf dem Ziffernfeld nach fünf Fehlern. Kein Umweg über eine SD-Karte: Das wäre eine Hintertür
- [x] K41 (4, sperre 5) Wecker klingelt auf dem Ziffernfeld, und es gibt keinen Stopp-Knopf
  Nachweis: 4b5992a2; Test sperre grün: Stopp und Schlummern auf dem Ziffernfeld
- [x] K42 (4, spiele 1) Ein Tipp auf «Neues Spiel», «Stufe» oder «Schwarz spielen» vernichtet die Partie ohne Rückweg
  Nachweis: 212c364b; Tests partie_weiter, sudoku, solitaer grün: Rückweg oder Nachfrage bei „Neues Spiel“
- [x] K43 (4, spiele 2) Doom und Quake: Die Home-Taste wirft den Spielfortschritt ohne Warnung weg
  Stand: 1c35f54b und eada6f88; weiterspielen mit WAD und PAK grün (auch abgeschnittener Stand, Quit, Home beim Laden). **Am Gerät (Waveshare, 28.12.):** Doom: Karte 11, Spielzeit 761 Tics beim Home-Knopf und nach dem Neustart. Quake: Karte „start“, 23,08 s beim Home-Knopf, derselbe Stand nach dem Neustart geladen; er wartet angehalten im Menü. Danach Daten des Nutzers aus der Sicherung zurückgeschrieben und verglichen
- [x] K44 (4, spiele 3) Schlange läuft unsichtbar weiter und stirbt; auch die Spieluhren laufen verdeckt und auf dem Sperrbild weiter
  Nachweis: 212c364b; Tests partie_weiter, schlange grün: Schlange und Uhren stehen, solange das Spiel nicht zu sehen ist
- [x] K45 (4, spiele 4) Doom, Quake und Würfelwelt beachten Helligkeit und Lautstärke des Geräts nicht
  Stand: 515c2777 übernommen; offen: am Guition prüfen **Guition, p7:** Das Spiel übernimmt Helligkeit 8 und Lautstärke 4 vom System, nach 300 s geht das Hintergrundlicht aus (Log `spielruhe_p7`). **Beleg (Guition, p7):** „Spiel: Helligkeit 8 und Lautstärke 4 wie im System“ beim Start der Würfelwelt; Doom und Quake nehmen denselben Weg.
- [x] K46 (4, spiele 5) Solitär erklärt sich nicht und lässt keine Karte ziehen
  Nachweis: 212c364b; Test solitaer grün: Karten lassen sich ziehen, ein Hinweis erklärt es
- [x] K47 (4, werkzeuge 2) Grosses Ü, Ö, Ä ist auf der Tastatur nicht zu finden
  Nachweis: 1a3aab38; Test tastatur_finger
- [x] K48 (4, werkzeuge 3) Prüfsummen: "Einfügen" tut nichts mit Text aus dem Browser, und "Prüfen" meldet zu Unrecht "stimmt nicht"
  Nachweis: 7d13fb9d; Test thashview
- [x] K49 (4, werkzeuge 4) Ziel bei Ping und Ports: Der Dialog markiert die Adresse nur halb, heraus kommt "10.0.0.5.1"
  Nachweis: fea7cb48; Test netzwerk
- [x] K50 (4, werkzeuge 5) Netzwerk-Tools: Gerätesuche, Ping und Ports lassen sich nicht anhalten, Tipps gehen verloren
  Nachweis: fea7cb48; Test netzwerk
- [x] K51 (3, alltag 8) App-Store: Nach dem Installieren gibt es kein «Öffnen», nur «Entfernen»
  Nachweis: 4919fbaf; „Öffnen" und Papierkorb, Tipp auf die Zeile öffnet
- [x] K52 (3, browser 7) Auswahllisten in Formularen haben zu kleine Zeilen
  Nachweis: 591fbe45; 32-Bit-Tests browser_menue, browser_zurueck, browser_rollen grün
- [x] K53 (3, browser 8) Nach dem Zoomen führt kein Weg genau zu 100 % zurück
  Nachweis: 6f3c075b; 32-Bit-Tests browser_menue, browser_zurueck, browser_rollen grün
- [x] K54 (3, dateien 6) Die Diashow wird nach zwei Minuten schwarz
  Nachweis: 3840cb01; Test bildbetrachter
- [x] K55 (3, dateien 7) PDF: Man kann nicht zu einer Seite springen und beginnt jedes Mal auf Seite 1
  Nachweis: 063302d4; Test pdfbetrachter: Seite wählen, letzte Seite gemerkt
- [x] K56 (3, dateien 8) Hochladen über WLAN: Lange Namen verlieren ihre Endung, und ein „?“ im Namen stoppt alle folgenden Dateien
  Nachweis: da8776ac; Tests dateiserver, lib
- [x] K57 (3, desktop 7) Wecker-, Termin- und Akku-Widget verlieren ihren Platz, sobald man etwas verschiebt, während sie unsichtbar sind
  Nachweis: 4b5992a2; Modultest anordnung grün
- [x] K58 (3, desktop 8) „Vom Desktop nehmen“ und „Kopieren“ in der Suche geben keine Quittung
  Nachweis: 4b5992a2; Quittungen „Vom Desktop genommen" und „Kopiert"
- [x] K59 (3, einstellungen 6) Das × in der WLAN-Zeile löscht das Passwort sofort; Netze ausser Reichweite lassen sich nie entfernen
  Nachweis: Test wlan grün: × fragt nach, gemerkte Netze ausser Reichweite stehen in der Liste
- [x] K60 (3, einstellungen 7) Automatische Sicherung scheitert still
  Nachweis: 4b5992a2; eine Mitteilung, wenn die automatische Sicherung scheitert
- [x] K61 (3, einstellungen 8) Kein «Auf Werkszustand zurücksetzen»
  Nachweis: 4b5992a2; Einstellungen, Updates: „Gerät zurücksetzen" (PIN, Rückfrage, Neustart, dann löschen); Test energie grün
- [x] K62 (3, sperre 7) Nach fünf falschen PINs reagieren die Tasten nicht, und der Grund verschwindet
  Nachweis: 4b5992a2; Test sperre grün: Restzeit bleibt stehen, auch nach Abbrechen und Zurück
- [x] K63 (3, sperre 8) „Überspringen“ und „Zurück“ sind tot, solange das WLAN verbindet
  Nachweis: Test ersteinrichtung grün
- [x] K64 (3, spiele 6) Grosse Spiele laufen bei dunklem Schirm mit Musik weiter, das Gerät schläft nie ein
  Stand: 515c2777 übernommen; offen: am Guition prüfen **Beleg (Guition, Würfelwelt ohne Berührung, 26.12.):** nach 303 s „Hintergrundlicht aus“ (das Spiel steht und schweigt), nach 603 s „Ruhezustand: Panel schläft“; danach zeichnet es nichts mehr.
- [x] K65 (3, spiele 7) Sudoku: keine Notizziffern, und Stufe (auch in der Viererreihe) wird jedes Mal vergessen
  Nachweis: 212c364b; Tests sudoku, vier grün: Notizziffern, Stufen gemerkt
- [x] K66 (3, spiele 8) Minenfeld: Nach einem neuen Spiel gilt noch «Fahne», der Hinweis sagt aber «Feld antippen»; Doom fragt auf Englisch mit «JA / NEIN»
  Nachweis: 212c364b, 1c35f54b; Tests minenfeld, doom lib grün; Doom fragt auf Englisch mit YES/NO
- [x] K67 (3, werkzeuge 6) Wake-on-LAN und Meshtastic werfen die Eingabe bei einem Fehler weg
  Nachweis: 2782e01d, e89ea15f; Tests wol, meshtastic
- [x] K68 (3, werkzeuge 8) Ports und Ping behaupten Falsches, wenn niemand antwortet oder kein WLAN da ist
  Nachweis: fea7cb48; Test netzwerk

#### Übrige späte Antworten (zweiter Ablauf von k22, 25.12.)

- [x] K69 (4) App-Übersicht öffnet erst nach 290 ms (Waveshare) bzw. 180 ms
  (Guition), 14 Bildwechsel nach dem Tipp: `uebersicht.rs` rechnet zuerst das
  Glas für den ganzen Schirm (`ui::z_glas`, rund 86 Takte je Punkt). Weg: die
  Glasreihen schneller rechnen (hilft auch Menü und erstem Bild nach einem
  neuen Hintergrund), nicht mehr Speicher
  Nachweis: Übersicht steht am Waveshare nach 99 ms (zwei39) bzw. 122
  (zwei40) statt 290, am Guition nach 50 statt 180.
- [x] K75 (5) App-Übersicht: Die Karten fahren am Waveshare nur mit rund 11
  Bildern je Sekunde (92 ms je Bild, Guition 25 ms), weil das Programm alle
  Fenster verkleinert in seinen PSRAM malt. Weg: Der Compositor verkleinert
  sie selbst, Kachel für Kachel (`vorschau::stellen`)
  Nachweis: Karten fahren am Waveshare mit höchstens 25,2 ms Arbeit und 6
  ausgelassenen Bildern in der ganzen Übersicht (zwei40) statt 11 Bildern je
  Sekunde; Guition 0. Rest in K142.
- [x] K70 (3) Notizen: Beim ersten Öffnen der Tastatur 7 Bildwechsel bis zur
  Antwort, am Guition 4 Bilder ausgelassen
  Nachweis (k26, zweiter Ablauf): 8 Bilder, 0 ausgelassen, Antwort nach 2
- [x] K71 (3) Karte in der Übersicht wählen (8), Karte halten (10 bis 12):
  späte erste Antwort
  Nachweis: Karte halten 2, wählen 1 bis 2 Bildwechsel statt 10 bis 12 und
  8. (waveshare_zwei39, guition_zwei39; Waveshare zwei40 einmal 3)
- [x] K72 (3) Schlange: Wischen im Spiel antwortet nach 4 bis 7 Bildwechseln Nachweis (Guition, p1): Schlange spielen, 16 Berührungen, Reaktion höchstens nach 2 Bildern.
- [x] K73 (3) Einstellungen, Stil: erstes Wischen nach 6 bis 7 Bildwechseln,
  weil gerade eine Vorschau gemalt wird; behoben in wt_m, am Board prüfen **Erklärt (Marken, 26.12.):** Der Autopilot zieht dort nur 0,125 Punkte je ms; gerollt wird ab 8 Punkten, das sind die 6 Bildwechsel. Vom ersten sichtbaren Rollen an folgt jedes Bild.
- [x] K74 (2) App-Store gleich nach dem Rollen am Titel ziehen: ein Bild mit
  44 ms (`rolle_abbrechen` faltet den ganzen Ring ins Fenster). Behoben in
  k25: Die Rollfläche wandert mit dem Fenster; Board-Messung steht aus **p3:** 2 statt 24 ausgelassene Bilder. Das eine lange Bild setzt den ersten Streifen ein (12 ms) und verschiebt zugleich das ganze Fenster (21,8 ms). Kleinere Streifen verteilen dieselbe Arbeit auf mehr zu lange Bilder. Rest: Grenze aus H5.
- [x] K76 (4) Rollt eine Liste noch aus, geht ein Tipp auf einen Reiter oder
  Knopf daneben verloren (am Waveshare in den Nachrichten gesehen). Behoben:
  Nur ein Finger auf der Liste hält sie an; Test `tipp_neben_liste` rot ohne,
  grün mit der Änderung
- [x] K77 (4) Programme öffnen am Waveshare erst nach 105 bis 180 ms, weil
  jedes sein leeres Glasfenster neu füllt (rund 93 ms). Weg: füllen, solange
  der Finger noch auf dem Symbol liegt
  Nachweis: 34 Programme am Waveshare im Mittel 146 ms (k39) statt 175
  (k23), am Guition 66 (k40) statt 99.
- [x] K78 (3) Bildbetrachter (466 ms), Info (317 ms), Notizen (268 ms) und
  Uhr öffnen langsamer als der Rest: Sie arbeiten, bevor sie zeichnen
  Nachweis Waveshare k23 → k39: Bildbetrachter 466 → 162 ms, Info 317 → 211,
  Notizen 268 → 148, Uhr 177 → 111.
- [x] K79 (3) Browser, Bild- und PDF-Betrachter schliessen am Waveshare mit 30
  bis 47 ms je Bild (gepackter Schreibtisch dahinter); Ziehen am Titel 15 bis
  17 ms. Weg: dichte Felder roh ablegen
  Nachweis Waveshare k23 → k40: Browser zu 5 → 0 ausgelassen, PDF 3 → 0,
  Bildbetrachter 4 → 1.
- [x] K80 (5) Übersicht: Wählt man eine Karte, während ihr Programm gerade
  zeichnet, steht das ganze Gerät so lange still (Waveshare 127 ms, Guition
  28 ms). Ursache: Jede Kachel fragte nach den Bildern aller Karten, auch wo
  keine liegt. Am PC nachgestellt (`kacheln_warten`, 500 ms) und behoben
  Nachweis: längstes Bild beim Wählen einer Karte am Waveshare 127,3
  (zwei24) → 25,1 ms (zwei40), Guition 27,9 → 13,5; Test kacheln_warten
  grün.
- [x] K81 (4) Solange ein Programm in ein grosses Fenster zeichnet, kopiert
  jedes Bild dessen ganze Fläche neu (Waveshare 15 bis 25 ms für 512 geänderte
  Punkte, 5 von 23 ausgelassenen Bildern im zweiten Ablauf). Jetzt weiss der
  Compositor, was in welchem Bildspeicher steht, und kopiert es höchstens
  einmal je Speicher
  Nachweis: Fensterwechsel am Waveshare 4 → 1 ausgelassen (zwei25 → zwei40).
- [x] K82 (2) Schliesst man ein grosses Fenster keine 300 ms nach dem
  Verschieben, fehlen am Waveshare zwei Bilder (24 bis 25 ms): Die beiden
  anderen Bildspeicher sind dann noch nicht nachgezogen **p3:** 0 ausgelassen, längstes Bild 18,0 ms.
- [wartet] Entwickler-Schalter für OTA und FTP: ein gemeinsamer Schalter beim
  Bauen (Cargo-Merkmal `developer`), aus im Normalfall und nie in
  Veröffentlichungen. Wartet auf die Antwort zu den Pull Requests 8 und 14
- [x] K83 (5) Zieht man ein Fenster, dessen Liste eben noch gerollt ist, braucht
  jedes Bild am Waveshare 27 ms (App Store, 24 von 67 ausgelassen; seit k24).
  Behoben in 17d99b7c: Am Kopf gefasst, setzt sich der Ring gleich ein.
  Nachweis: 24 → 3 ausgelassen (k25 → k40). Die drei gehören zu K122.
- [x] K84 (5) Unerklärte Pausen bis 34 ms beim Ziehen, auf beiden Boards zur
  immer selben Zeit („anderer Kern“). Vermutete Ursache: Die Speicherwacht
  geht jede Sekunde alle Blöcke des Heaps durch und sperrt dabei einen Kern.
  Behoben in 7f25d1e9 (grösster Block aus den Listen des Heaps); das Log nennt
  jetzt, wer den anderen Kern belegt. Nachweis am Board steht aus.
  Nachweis: längste Pause durch den anderen Kern 34,4 ms (k25) → 5,1 (k39)
  und 5,8 (zwei40).
- [x] K85 (5) Dem Waveshare fehlt interner RAM für zweite Kacheln: Jedes Stück
  mit zwei Bildern (Übergang, Glas über rollendem Inhalt) wird halbiert, 164
  bis 231 statt gut 100 Stücke je Bild. Behoben in 8a8bc2a9 (gemeinsamer Vorrat)
  und 29fa8d58, 498ceda7 (35 KB frei gemacht).
  Nachweis: grosse Bilder am Waveshare 120 bis 170 Stücke (k39) statt bis
  231 (k23); Tests ziehen_stuecke, schliessen_stuecke grün.
- [x] K86 (3) Die Übersicht rechnet ihr Glas zweimal um, 25 ms vor der ersten
  Reaktion. Behoben in d78dab11.
  Nachweis: Anlauf der Übersicht Waveshare 121 → 5 ms, Guition 67 → 1 ms
  (zwei25 → zwei39).
- [x] K87 (3) Kalender blättern: 5 Bilder mit 16 bis 20 ms. Behebung 4aa822af.
  Nachweis: Kalender tippen Waveshare 5/19,8 (k25) → 0/15,9 (k40).
- [x] K88 (3) Messung: Berührungen, auf die nichts zu zeigen ist, zählten als
  späte Antwort, sobald irgendwo eine Uhr tickte. Behoben in 46236e8d.
  Nachweis: späte Antworten Waveshare 50 → 27, Guition 19 → 6 (k25 → k26);
  Test ohne_antwort grün.
- [x] K89 (4) Der gewölbte Rand der Gläser kostete 80 % der Zeit beim ersten
  Zeichnen. Behoben in 2aba304e (im Modell 3-mal so schnell, höchstens eine
  Stufe je Kanal anders).
  Nachweis: `!messen` zwei25 → zwei28: Fenstergrund Guition 28,3 → 19,7 ms,
  Waveshare 33,7 → 27,9; Menüplatte Guition 28,0 → 18,9, Waveshare 34,7 →
  28,7. Das ist ein Drittel bzw. ein Sechstel weniger, nicht das Dreifache
  aus dem Modell.

- [x] K90 (5) Rollen im App Store am Waveshare: 8 bis 10 von 63 bis 72 Bildern
  ausgelassen. Ursache: der Speicherbus, nicht die CPU. Je Bild wurden 66 %
  aller Zeilen geholt, nur auf 41 % steht etwas. Die Anzeige merkt sich je
  Kachel jetzt die Zeilen, die sich ändern. Behebung 43ae2f59.
  Nachweis: App-Store ziehen, Schwung, zurück am Waveshare 10/8/5 (k26) →
  0/0/0 ausgelassen (k40).
- [x] K91 (5) Hintergrundfäden hatten dieselbe Priorität wie die Anzeige; das
  Löschen im Flash hielt sie jede Sekunde bis 20 ms auf (Titel ziehen im
  Browser und Wetter: 28 bis 30 ms). Jetzt Priorität 3. Behebung 43ae2f59.
  Nachweis: Browser am Titel ziehen höchstens 17,6 ms, Wetter 16,5 (k40)
  statt 28,8 und 29,5 (k26).
- [x] K92 (4) Füllt ein Programm nebenher sein Fenster, dauert ein kleines Bild
  15 statt 2 ms: Am Speicher sind alle gleich. Die Anzeige und ihre Kacheln
  bekommen Vorrang vor dem Cache.
  Der Vorrang ist verworfen (K109, K132). Ersatz: Die Ausgabe wartet wach.
  Nachweis: kleine langsame Bilder im zweiten Ablauf 5 (zwei25) → 1
  (zwei40).
- [x] K93 (4) Beim Fensterwechsel einmal 60 ms, bevor das Zeichnen beginnt
  (Waveshare und Guition, nicht jedes Mal). Wird in k27 gemessen. Dazu 31 ms,
  wenn man eine noch ausrollende Liste am Fensterkopf fasst.
  Nachweis: Fensterwechsel am Waveshare 9/75,9 (zwei26) → 1/20,7 (zwei40).
  Die 31 ms am Fensterkopf stehen in K122.
- [x] K94 (5) Fällt der Funkteil aus, startete das ganze Gerät neu. Jetzt nur
  noch er, mit Meldung. Dazu: Uhr bis 5 s nach dem Verbinden falsch. Behebung
  905e4132, am Board zu zeigen (`!wlan kaputt`, zuerst Guition).
  Nachweis Guition: `!wlan kaputt` bei 82,0 s, erkannt 89,5 s, WLAN zurück
  93,8 s, danach zweimal Browser, kein Neustart; Uhr 0,5 s nach dem
  Verbinden gestellt. (guition_p28)
- [x] K95 (4) Der Bilder-Betrachter fehlt im Startmenü, eigene Zeichnungen fehlen
  in der Sicherung, Downloads lassen sich nicht über WLAN holen. Behebung
  169807e8. Nachweis: Foto des Startmenüs am Guition (p1) mit „Bilder“; Test galerie grün.
- [x] K96 (3) PDF, Musik, Radio und Wetter melden Fehler mit Fachwörtern.
  Behebung e0dd9b3c. Nachweis: Fotos am Guition (p1) von Wetter ohne WLAN, Radio, PDF („This is not a PDF file“) und Musik, alle ohne Fachwörter.
- [x] K97 (3) Schlange: Der Kopf dreht erst mit dem nächsten Feld. Behebung
  9258e6b1.
  Nachweis: Modultest „sie schaut schon hin", Test schlange grün (22:45).
- [x] K98 (5) Ein Programm erscheint erst, wenn sein ganzer Inhalt gemalt ist
  (Einstellungen 257 ms nach dem Tipp). Das leere Fenster kommt sofort, der
  Inhalt blendet hinein. In Arbeit, ersetzt K77 und K78.
  Nachweis: Das Fenster beginnt am Waveshare 85 bis 126 ms, am Guition 25
  bis 56 ms nach dem Tipp zu erscheinen; Tests oeffnen, einblenden grün.
- [x] K99 (4) Browser, zwölf Korrekturen: dunkle Seiten nach Kommentaren, dunkle
  Felder mit `color-scheme`, Auswahl bleibt beim Wechsel des Designs,
  Optionsfelder ohne Namen, `gap`/`justify-content`/`grid`, `@layer`,
  `@supports`, Verläufe, Hinweistexte. Commits cc02b775 bis fd8a7afd. **Nachweis (26.12., Stand p8d):** alle Browsertests grün, 174 mit 64 Bit und 192 mit 32 Bit; Seiten auf beiden Boards ohne Absturz (Wikipedia, Artikel „Schweiz“, DuckDuckGo, srf.ch).
- [x] K100 (5) Neben dem offenen Browser startet kein anderes Programm (Speicher,
  Waveshare). Der Browser soll freien Speicher abgeben. In Arbeit. Nachweis (Guition, p1): Neben dem offenen Browser liefen die anderen Programme an, der Browser gab Speicher ab, nichts wurde beendet.
- [x] K101 (5) Übersicht: 100 ms Glas und 165 ms Ruhebild, dazwischen nicht zu
  unterbrechen. Beide Kerne rechnen das Glas, jede Bewegung lässt sich
  abbrechen, die Karte unter dem Finger gibt sofort nach.
  Nachweis: Übersicht steht nach 99 ms, Karte halten 2, wählen 2 Bildwechsel
  (waveshare_zwei39); Test uebersicht grün.
- [x] K102 (2) Wetter-Widget schneidet „Partly cloudy“ ab. Jetzt zwei Zeilen. Ersetzt durch K149.
- [x] K103 (5) Sperrbildschirm: Jede Minute blitzt kurz das Bild ohne Uhr auf (am
  Guition fotografiert). Neu zeichnen dauert länger als die 100 ms, die der
  Schirm ein halbes Bild zurückhält; das traf auch Kalender, Tastatur und
  Wetter am Waveshare. Jetzt 400 ms. Nachweis (Guition, p1): Sperrbildschirm 62 s über den Minutenwechsel, 8 Bilder, 0 ausgelassen, Fotos vorher und nachher gleich.
- [x] K104 (3) PIN-Feld: Jede Ziffer zeichnet den ganzen Schirm neu. Jetzt nur die
  Punkte.
  Nachweis: Test sperre „nur die Punkte gezeichnet oder alles: dasselbe
  Bild" grün. Zeit am Board nicht gemessen; dafür müsste eine PIN gesetzt
  werden, das macht der Ablauf bewusst nicht.
- [x] K105 (4) WLAN-Analyse reagiert während einer Suche nicht (bis 10 s) und
  meldet „Keine Netze gefunden“, obwohl das Gerät verbunden ist. Die Suche
  läuft jetzt daneben, das verbundene Netz steht immer dabei. Nachweis (Guition, p1): Reiter während der Suche gewechselt, 42 Bilder, 0 ausgelassen, Reaktion nach höchstens 1 Bild.
- [x] K106 (2) Wetter ohne WLAN und ohne Ort öffnet die Ortssuche, die nichts
  finden kann. Jetzt erst „Kein WLAN“ mit Knopf.
  Nachweis: Test wetter_ohne_wlan grün (erst der Knopf, kein Dialog).
- [x] K107 (4) Weichzeichnen (55 ms am Waveshare) auf beide Kerne: Startmenü,
  Karten, Sperrbildschirm. **Am Waveshare (p3):** Das Startmenü steht nach 14 ms (vorher 120 bis 150), „@menu auf“ 15 Bilder, 0 ausgelassen, längstes 14,1 ms. Den Unterschied macht das vorbereitete Bild (K120, K151); auf zwei Kernen zu rechnen zählt nur noch, wenn es fehlt.
- [x] K108 (4) Browser, Funde der Gegenprüfung: Bilder und Kästchen in
  Flex-Kästen verzerrt, `justify-self`, Verläufe mit Transparenz, Grenzen für
  ausufernde Angaben. In Arbeit. **Nachweis (26.12., Stand p8d):** alle Browsertests grün, 174 mit 64 Bit und 192 mit 32 Bit; Seiten auf beiden Boards ohne Absturz (Wikipedia, Artikel „Schweiz“, DuckDuckGo, srf.ch).
- [x] K109 (5) Messfirmware k27 stürzte beim Start des Browsers ab, wenn schon
  drei Fenster offen waren (3 von 3 Läufen, Guition). Kern 1 meldete
  Zugriffsfehler auf gültige Adressen, jedes Mal eine andere. Ursache: der nur
  zum Messen gesetzte Vorrang am Speicherbus. Der Cache stand zuhinterst und
  wartete unter Last länger als die Zeitgrenze des Busses (65535 Takte), der
  Zugriff galt dann als Fehler. Gegenprobe, gleiche Firmware ohne Vorrang: 7
  Browser-Starts, zwei davon nach einem Neustart des Funkteils, kein Absturz.
  Der Vorrang bleibt weg, er war in keinem veröffentlichten Stand.
- [x] K110 (4) WLAN nach dem Einschalten erst nach 10,2 s da (Waveshare, ohne
  Karte), 6,2 s am Guition. Jetzt sucht das Gerät die Karte erst nach dem WLAN,
  wenn beim letzten Mal keine steckte, und nimmt gleich den letzten Kanal.
  Nachweis: verbunden nach 6,3 s am Waveshare (k40) statt 10,2, Guition 5,5
  (k40) statt 6,3.
- [x] K111 (5) Sicherung enthält den Spielstand von Pudding-Panik nicht: Nach
  „Gerät zurücksetzen“ und Zurückholen wäre er weg. Jetzt dabei.
  Nachweis: Test sicherung grün.
- [x] K112 (4) Notizen zeigt nur einen Ort: Wer erst intern schreibt und dann
  eine Karte mit eigenen Notizen einsteckt, sieht die internen nicht mehr.
  Jetzt stehen alle in einer Liste.
  Nachweis: Test notizen_orte grün.
- [x] K113 (3) Verstecktes WLAN lässt sich im Stil KolibriOS nicht eingeben
  (Vorgabe am Gerät). Jetzt mit Knopf „Anderes Netz…“. Nachweis: Foto der WLAN-Seite im Stil „KolibriOS“ am Guition (p1, wegen des Netznamens nicht im Repo).
- [x] K114 (2) Handbuch gegen den Code geprüft, zehn Stellen berichtigt (App-Store,
  Speicher des Guition, Touchpad, Karte herausnehmen, Unterschiede der Stile).
  Nachweis: zehn Stellen im Handbuch berichtigt.
- [entschieden] Das Guition empfängt WLAN rund 19 dB schwächer als das Waveshare
  am gleichen Ort (−70 gegen −51 dBm): Antenne des Boards, nicht zu ändern.
- [wartet] LCD-X 10.1 mit ESP32-P4 v3.x (Vorschlag von erni4711): Beantwortet am
  25.12.: `-ChipRevision` gern, die neue Partitionstabelle nicht (verschiebt
  `daten`, Programme über 16 MB starten nicht).
- [x] **K115** Übersicht: Fahrende Karten standen bis zum 25.12. an der falschen Stelle; richtig gezeichnet kosteten sie am Waveshare 32 bis 62 ms je Bild. Jetzt liegen verkleinerte Bilder bereit, die DMA holt sie, und nur sichtbare Fenster fliegen (Tests karten_klein, uebersicht). k32, eigener Ablauf Waveshare: 42 von 1208 Bildern ausgelassen, längstes 71 ms. Neue Ursache: Durchscheinende Karten mischte die CPU einzeln (32 Takte je Punkt), behoben (K125). Offen: k33.
  Nachweis: ausgelassene Bilder in der Übersicht am Waveshare 29 (zwei28) →
  6 (zwei40), längstes 47,7 → 25,2 ms; Tests karten_klein, uebersicht grün.
  Rest in K142.
- [x] **K116** Fensterwechsel: 25 ms Wartezeit am Waveshare, weil der Rahmen mit gesperrter Fensterverwaltung gezeichnet wurde (Messung k29: Kern 0 stand still). Jetzt zeichnet ihn die Taskleiste ohne Sperre (Test rahmen_offen). k32: Die Wartezeit ist weg; der Wechsel selbst braucht am Waveshare noch 20 bis 28 ms (K126).
  Nachweis: Wartezeit der Anzeige auf die Taskleiste 26 ms (zwei28) →
  höchstens 2 ms (zwei40); Test rahmen_offen grün.
- [x] **K117** Nachrichten: Die Liste bekam bei wenig freiem Speicher keinen Puffer (27 späte Reaktionen in k28). Jetzt weicht, was nur bereitliegt. Nachweis: k30 und k32 am Waveshare, Nachrichten ohne späte Reaktion.
- [x] **K118** Suchrunde 1 (9 Leser, 15 Funde im Code, alle bestätigt): Tipp und Lage von Listen bei beschäftigtem Programm, Verschieben des Hintergrundbilds, WLAN nach dem Vergessen, SD-Karte in Dateien und Einstellungen, Wecker im Ruhezustand eines Spiels, Uhr in der Leiste vor Spiel und in der Übersicht, doppelte Notizen, Malen, Musik, Umrechner. Alle behoben (Tests rollen_beschaeftigt, wlan, neustart, sicherung, uebersicht). Offen: Nachweis am Board. **Beleg:** 33 Bilder vom Guition (p7) und die genannten Tests.
- [x] **K119** Suchrunde 1, 35 Funde aus Bildern beider Boards: Fensterschatten (Sichel an den Ecken, harte Kante an der Leiste), Kalendersymbol zeigt immer den 23., Reiterleisten und Titel an verschiedenen Stellen, Sudoku-Linien, Texte und Knöpfe im Stil „KolibriOS“, Rechner ohne Rand und weitere. Nachweis: neun Fotos am Guition (p1), alle angesehen: Schatten, Kalendersymbol, Reiter, Sudoku, Rechner und die Texte im Stil „KolibriOS“ richtig.
- [x] **K120** Platz im Abbild: Mit Messcode sind am Waveshare noch 24 KB frei. Hintergrundbilder und alte Schriften packen (rund 70 KB).
  Nachweis: 61 KB frei mit Messcode statt 24 (Waveshare, k40: 6 164 240 von
  6 225 920 Byte); Guition 65 KB frei.
- [x] **K121** WLAN: Der Funkteil schlief zwischen zwei Funkfeuern, jede Anfrage wartete darauf. Ping am Guition: Mitte 62 ms, 90 % unter 103 ms; ohne Pausen 2 ms und 8 ms. Jetzt macht er nur Pausen, wenn der Schirm dunkel ist und nichts läuft (Test pausen_nur_wenn_es_dunkel_und_ruhig_ist). Nachweis am Guition (k33): 2 ms im Mittel, 90 % unter 9 ms, 0 verlorene Pakete; mit Pausen 59 bis 63 ms.
- [x] **K122** Titel greifen direkt nach dem Rollen: 31 ms Stillstand, weil die ganze Liste auf einmal ins Fensterbild kam. Jetzt in Streifen von Bild zu Bild. Offen: k33. **p3:** siehe K74.
- [x] **K123** Ein Programm, das zeichnete, hielt die Fensterverwaltung bis zu 23 ms fest, und die Übersicht wartete auf Leser eines Bilds (7 bis 14 ms). Jetzt liest der Schirm mit und wartet ohne Sperre (Test ausgabe_liest_mit). Offen: k33.
  Nachweis: längste Wartezeit der Anzeige auf ein Programm im zweiten Ablauf
  21 ms (zwei32) → 2 ms (zwei39, zwei40); Test ausgabe_liest_mit grün.
- [x] **K124** Gegenprüfung der Fenster- und Übersichtsänderungen: 6 Funde (veraltete Stellen beim Schliessen eines leeren Fensters, Kartengrösse, Faden der Übersicht, Speicher der Galerie, schnelle Tipps in Solitär und weitere). Alle behoben, der erste mit einem Test, der ohne die Behebung scheitert (startbild). Offen: k33.
  Nachweis: Test startbild grün (22:45), k39 und k40 ohne Absturz.
- [x] **K125** Durchscheinende Karten der Übersicht: acht Zeilen zugleich abtasten und mit Vektorbefehlen mischen; kleine Stücke nehmen nur eine halbe Kachel, damit mehr unterwegs ist. Offen: k33.
  Nachweis: Mischen in langsamen Bildern der Übersicht 1,5 ms (zwei30) → 0,0
  (zwei40); Tests affe_kacheln, kacheln grün. Rest in K142.
- [x] **K126** Rest am Waveshare (k32: 28 von 6644 Bildern ausgelassen): Liste im App-Store 15 bis 19 ms je Bild, Schliessen grosser Fenster 18 bis 23 ms, Fensterwechsel 20 bis 28 ms, Monatsblatt im Kalender 15 bis 22 ms. Schliessen grosser Fenster: Je Kachel holte die DMA das alte Bild und das, was es noch ganz verdeckt, beide krumm zu den Blöcken des Speichers (12 ms je Kern und Bild). Jetzt zählt dort nur das alte Bild, und die Kacheln richten sich danach (Vergleich der Tests setzt weiter alles zusammen). Messung k40. **p3:** 8 von 6362 ausgelassen. App-Store rollen 2 von 236, Kalender tippen 1 von 134, grosse Fenster schliessen 0. Rest: Grenze aus H5.
- [x] **K127** Radio: Sender mit AAC spielen nicht. **Nachweis (Guition, p6, 26.12.):** Drei Sender der SRG in AAC spielen hintereinander, 88 kbit/s, 48 kHz, Puffer gleichmässig bei 82 bis 91 KB (Log `aac_ruhe_p6`, drei Bilder).
- [x] **K128** Fenster legen am Waveshare 107 bis 132 ms an, bevor das leere Fenster steht: Die CPU kopierte das fertige Glas. Jetzt kopiert es ein Baustein des Geräts (1260 × 518 Punkte in 11,6 statt 25 ms, 0 falsche Punkte in 54 Kopien; Test kopierer). Nachweis: Start von 36 Programmen im Mittel 157 statt 177 ms (k37 gegen k32, Waveshare).
- [x] **K129** Ein erscheinendes Fenster liess bei jedem Schritt das ganze Fenster neu zeichnen, auch wo sich nichts änderte. Jetzt nur, wo die Kante gerade läuft (Test einblenden).
  Nachweis: Test einblenden grün (23:08).
- [x] **K130** Liste direkt nach dem Rollen am Titel gefasst: Die weiche Kante oben fehlte manchmal (Wettlauf zwischen Programm und Anzeige, 4 von 25 Läufen). Behoben, Test kacheln_rollen scheitert ohne die Behebung immer; mit ihr 25 von 25 grün.
  Nachweis: Test kacheln_rollen grün (23:08), scheitert ohne die Behebung.
- [x] **K131** Kacheln, durch die die waagrechte Kante zweier Fenster läuft, kopierte die CPU selbst (Waveshare: 10 bis 17 ms je Bild, beide Kerne zusammen). Jetzt zerfallen sie an der Kante, und die DMA holt beide Teile (Test kacheln_teilen: 96 statt 60 % am Stück). Nachweis: k36 am Waveshare 19 statt 33 ausgelassene Bilder in 6533, Fenster und Übersicht 12 statt 19 in 1048.
- [x] **K132** Stillstände der Ausgabe am Waveshare: Bilder mit wenigen Punkten warten 12 bis 31 ms auf die DMA, immer während Programme den Glasrand ihres Fensters malen. Die Kette steht nicht (kein Fehler, läuft von selbst weiter). Versuch auf dem Guition: Vorrang der DMA am Speicherbus mit Regler bringt nur 5 bis 13 % (holen 110 statt 97 bis 106 MB/s), ein Stillstand ist dort nicht nachstellbar. Vorrang verworfen. Offen: sanfter malen (K138, K140). **Ursache gefunden:** Wer auf die DMA wartete, schlief je 1 ms, und solange rechneten Programme auf beiden Kernen. Jetzt wartet die Anzeige bis 5 ms wach. Nachweis Waveshare zwei39: 13 statt 22 ausgelassene Bilder, 0 statt 4 späte Reaktionen, längstes Bild 29,6 statt 329 ms.
- [x] **K133** Neben jeder rollenden Liste zeichnete jedes Bild zwei Streifen von drei Punkten mit, die sich nie ändern (Rundung auf Vielfache von 4), rund 1,5 ms. Behoben (Test `ziehen_stuecke`). Nachweis: Waveshare k37 gegen k36, insgesamt 129 statt 296 gebremste Bilder („App-Store schwung“ 18 statt 84, Nachrichten 43 statt 81).
- [x] **K134** Pflege des Caches kostet 10 bis 14 % der Rechenzeit beider Kerne beim Zeichnen (Stichproben k35). Messung und Behebung offen.
  Nachweis: nachgemessen (k40): Die Pflege kostet in langsamen Bildern 4,0 bis 4,4 %,
  höchstens 6,3 % je Kern, nicht 10 bis 14. Seit k41 vergisst der Cache je
  Kachel nur noch, wohin die DMA schreibt. Mehr lohnt nicht.
- [x] **K135** Browser, zweite Runde (18 Korrekturen): verschachtelte Regeln, @layer, @container, @supports, benannte Rasterbereiche, calc(), rem, aspect-ratio, schmale Rollbalken, Auslassungspunkte, <details>, abgebrochene Verbindung behält den geladenen Teil. Offen: Gegenprüfung und Nachweis am Board. **Nachweis (26.12., Stand p8d):** alle Browsertests grün, 174 mit 64 Bit und 192 mit 32 Bit; Seiten auf beiden Boards ohne Absturz (Wikipedia, Artikel „Schweiz“, DuckDuckGo, srf.ch).
- [x] **K136** Abgelegte (gepackte) Fenster werden in der Übersicht für jedes Bild neu ausgepackt (14 bis 37 ms je Bild am Waveshare). Nachweis: Übersicht mit gepackten Fenstern, Karte wählen und halten, 0 ausgelassen am Guition (p1) und am Waveshare (p2).
- [x] **K137** Suchrunde 2 über alle Bildschirme (Guition vier Stile, Waveshare zwei, alle Programme auf Englisch): 9 Funde, alle behoben. Task-Manager, „Suchen“ und „Intern“ hatten im Stil „KolibriOS“ kein Bild (seit nur gebrauchte Symbole mitkommen; Tests symbole_dabei, alte_symbole_sind_dabei); Sperre sagt, was klingelt; Bilder und PDF zeigen den Dateinamen im Titel; Leerzustände von WLAN, WLAN-Analyse und Wake-on-LAN wie überall; „Schlicht“: Listen als Karten; Termin mit Glocke; Texte ohne Fachwörter; Rückfrage im App-Store als Satz; Rand am Suchfeld. Offen: Bilder vom Board. Nachweis: zwölf Fotos am Guition (p1) in zwei Stilen, alle angesehen und richtig.
- [x] **K138** Programmcode statt Daten bremst die Anzeige: In einem langsamen Bild fehlen im Cache rund 5000 bis 8000 Zeilen Code, je etwa 1 µs unter Last (Zähler des Caches, k37). Versuch: Code je Kachel in den internen Speicher (40 KB). Messung k38. **Berichtigung (k39):** Der Zähler lief nur vor dem Zeichnen, nicht dabei; die Zahlen aus k37 belegen die Vermutung also nicht. k38 war zu gross für die Partition (die Umrechnung der Kanten stand an jeder Stelle ausgeschrieben, 28 KB; behoben). k39 mit dem Versuch: 16 statt 20 Bilder ausgelassen, aber nur noch 33 KB interner Speicher frei im schlechtesten Augenblick. Entscheidung nach k40 mit und ohne.
  Nachweis: durch den Versuch K146 widerlegt: Mit dem heissen Code im internen
  Speicher sind die Bilder nicht schneller (11,27 gegen 11,03 ms). Entscheid:
  kommt nicht ins Produkt.
- [x] **K139** Blättern im Kalender: Das Zusammensetzen der Seite kostete 10 bis 16 ms je Bild. Jetzt acht Punkte auf einmal (Vektoreinheit), dazu rechnet die Umrechnung der Kanten mit 32 statt 64 Bit (5 bis 7 % der Zeit). Test blaettern (42 274 Kacheln auf dem neuen Weg). Offen: k38.
  Nachweis: Kalender tippen Waveshare 4/20,1 (k37) → 0/16,5 (k39) → 0/15,9
  (k40); Test blaettern grün.
- [x] **K140** Programme malten den Grund eines frischen Fensters ein zweites Mal. Jetzt merkt sich der Kern, wo schon gemalt wurde (Test grund_steht); Schleier mit Vektorbefehlen, Solitär, Malen und Schach eigene Verbesserungen. Am PC 7 bis 35 % schneller (Paare, Notizen, Zahlenschieber, Uhr, Radio, Umrechner, Schach, Vier, Malen, Solitär), Bilder Punkt für Punkt gleich. Offen: Messung am Board. k39 am Waveshare: Programme starten im Mittel in 145 statt 157 ms (Malen 119 statt 191, Notizen 148 statt 194, Schach 258 statt 333).
  Nachweis: Start im Mittel 159 ms (k37) → 146 (k39) am Waveshare; Test
  grund_steht grün.
- [x] **K141** Gegenprüfung Runde 3 (Browser, AAC, Anzeige, Programme; vier Leser, jeder Fund nachgeprüft): 15 Funde, 0 in der Anzeige. AAC behoben: Dateien mit mehr als zwei Kanälen und zerlegte Dateien liefen still durch, ein unspielbarer Sender verband endlos neu (Test sagt_was_nicht_geht). Die 11 Funde im Browser sind behoben (neun neue Tests; 136 Tests mit 64 Bit, 150 mit 32 Bit grün). Offen: Übernahme. **Nachweis (26.12., Stand p8d):** alle Browsertests grün, 174 mit 64 Bit und 192 mit 32 Bit; Seiten auf beiden Boards ohne Absturz (Wikipedia, Artikel „Schweiz“, DuckDuckGo, srf.ch).
- [x] **K142** App-Übersicht am Waveshare: Bilder während der Fahrt dauern 20 bis 29 ms. Ein Drittel davon warten beide Kerne auf die DMA, der Rest ist das Verkleinern Zeile für Zeile. Karten, auch halb verdeckte, werden jetzt acht Zeilen zugleich verkleinert (Test mager_wie_alles_neu). k40 am Waveshare: 6 statt 7 ausgelassen, längstes 25,2 statt 29,6 ms. Im Mittel dauern die Bilder nur 5 bis 9 ms; ausgelassen wird, weil die Anzeige ohne Vorrat arbeitete. Jetzt läuft alles, was sich ohne Finger bewegt, einen Bildwechsel voraus (Test ohne_finger_gleichen_kurze_bilder_lange_aus). Messung k41. **p3:** 4 von 982, längstes 26,4 ms im ersten Bild der Fahrt, in dem noch fast der ganze Schirm verkleinert wird. Rest: Grenze aus H5.
- [x] **K143** Installation und Doku gegen den Code geprüft (32 Funde, u. a. falsche Aussage zur Sicherung von 1.3, Herkunft der Spieldateien, Bau unter Windows). Alle Texte berichtigt; Änderungen in Programmtexten folgen mit K144.
- [x] **K144** Aus der Doku-Prüfung: Hilfe am Gerät (QR-Code zum Handbuch in „Info“), Fenstertitel „Bilder“ statt „Bildbetrachter“, letzte Auslassungspunkte mit Leerzeichen, scharfes S in Skripten.
  Nachweis: Test shell grün mit dem Bild d1_anleitung; kein scharfes S mehr
  in Skripten und Quelltext.
- [x] **K145** Programme stehen am Waveshare später ganz da als noch in k30: App-Store 324 statt 168 ms, Minenfeld 279 statt 147, Schach 319 statt 219. Ursache: Das leere Fenster erscheint seit k32 schon nach 40 ms, und sein Übergang nimmt dem Programm die halbe Rechenzeit; der Inhalt ist erst nach rund 440 statt 185 ms da. Jetzt kommt es nur noch, wenn der Inhalt länger als 160 ms braucht (Tests startbild). Messung k41.
  Nachweis: k41 gegen k40 am Waveshare: App-Store 165 statt 324 ms, Minenfeld 133
  statt 279, Schach 179 statt 319; Guition im Mittel 62 statt 66 ms. Tests
  startbild und einblenden grün.
- [x] **K146** Heisser Code im internen Speicher (Versuch zu K138): kein Gewinn. k40 mit, k40o ohne am Waveshare: Arbeit je Bild 11,27 gegen 11,03 ms, Startzeiten gleich (150 ms), kleinster freier interner Speicher 25 gegen 46 KB. Kommt nicht ins Produkt.
- [x] **K147** Schlange: Nach dem ersten Wisch wartet der erste Schritt 170 ms, darum wirkt der Start träge. Jetzt geht es sofort los (Test schlange, erster Schritt unter 120 ms). Board-Nachweis mit K72. Nachweis (Guition, p1): 16 Berührungen, Reaktion höchstens nach 2 Bildern; Test schlange grün.
- [x] **K148** Beim Schliessen grosser Fenster fehlte am Waveshare je ein Bild (Speicher, Bilder, App-Store, k41): Auf ein kurzes erstes Bild folgt eines mit 21 ms, und da gab es noch keinen Vorrat. Jetzt legt ihn das erste Bild nach einer Pause immer an, wenn kein Finger liegt (Test schliessen_ohne_aussetzer, scheitert ohne die Behebung). Messung am Board offen. Nachweis (Waveshare, p2): Schliessen aller 34 Programme, 0 ausgelassen.
- [x] **K149** Wetter-Widget: Neben zweistelligen Minusgraden blieben für die Wetterlage 28 Punkte, „Clear“ braucht 34; auch „outdated“ war abgeschnitten. Jetzt steht sie unter dem Bild mit mindestens 80 Punkten Platz (Test wetterlage_nie_abgeschnitten). Ersetzt die zwei Zeilen aus K102. **Belegt:** Test `wetterlage_nie_abgeschnitten`, Bild in den neu angesehenen Testbildern.
- [x] **K150** Datenverlust und kaputte Dateien, Durchgang mit Zufallstest: 9 Funde, alle behoben. „Programm beenden“ sichert zuerst; das alte Hintergrundbild bleibt, bis das neue ganz da ist; eine volle WLAN-Karte verliert nichts mehr; eine ungespeicherte Zeichnung übersteht einen Stromausfall; gelöschte Notizen kommen nicht halb zurück; tief verschachtelte Antworten und Dateien bringen nichts mehr zum Absturz.
  Nachweis: Tests taskmanager_sichert, ersetzen, wlananalyse, malen_entwurf, notizen scheiterten vorher; Test kaputte_daten: 26 Leser mit beschädigten Daten, 0 Abstürze, 0 Hänger (32 und 64 Bit).
- [x] **K151** Startmenü am Waveshare: Bis es steht, vergehen 126 bis 141 ms (Guition 44); die Hälfte davon kopiert und vergleicht ein Kern das ganze Bild. Jetzt mit dem Baustein des Geräts und beiden Kernen. Messung offen. **Am Waveshare (Marken, 26.12.):** Start bis Fenster 14 ms statt 126 bis 141, die Berührung ist nach einem Bildwechsel zu sehen.
- [x] **K152** Browser: Seiten bleiben viel zu lange weiss (Guition, p1). wikipedia.org: HTML nach 6,3 s da, dann rechnet ein Skript von 27 KB 8,4 s; nach 12 s lädt der Browser ohne JavaScript neu. Ursache: Jede Suche nach Elementen legte in JavaScript für alle rund 2400 Knoten eine Hülle an. Jetzt sucht C (PC: 156 → 9 ms je Skript, 1054 → 793 KB). Ausserdem de.wikipedia „Schweiz“: Startskript sprengt die 2 MB, Neuladen ohne JavaScript, sichtbar erst nach 23 s; HTML wird nur mit 36 bis 54 KB/s gelesen (Profil läuft). Messung am Board offen. **Gebaut (26.12.):** Der Browser merkt sich Rechner, deren JavaScript den Speicher sprengt, und lädt von dort gleich ohne (Wikipedia ab Werk; umstellbar im Menü); das Log trennt je Seite Netz und Rechenzeit. Profil am PC ohne einzelnen Übeltäter: Kästen bauen 58 %, Stile 39 %, HTML lesen 21 %. Kommt mit p2 aufs Board. **Messung am Guition (p2):** Das Rechnen ist es nicht mehr, das Netz ist es: HTML kommt mit 70 KB/s, weil der Empfang nach jedem Block wartete, bis 1,5 MB PSRAM frei sind (es sind rund 640 KB). Jede Datei baute eine neue TLS-Verbindung auf (1,3 s, auch für 414 Byte), nichts kam gepackt. „Schweiz“ scheiterte nach 520 KB am Speicher und lud gekürzt noch einmal. Behoben: Verbindungen bleiben offen, gzip, Empfang ohne Warten, Abschneiden rechtzeitig vor dem Layout. Messung am Guition läuft (Stand „netz“). Stand „netz“ (Guition): duckduckgo.com 47 KB HTML in 0,9 s (vorher 2,2 s), www.srf.ch nach 13 s zu sehen (vorher 27 s). Offen danach: Jede neue TLS-Verbindung kostet 1,3 s (K162), und „Schweiz“ läuft weiter in den Speicher (K163). **p3 am Waveshare:** „Schweiz“ ist spätestens 20 s nach dem Antippen zu lesen, wikipedia.org sobald das WLAN da ist (K174).
- [x] **K153** Waveshare: Neben Uhr, Wetter, Notizen und Browser endete „Malen“, kaum gestartet: 3 MB frei, für sein Fenster (1,6 MB) kein Block. Beim Anlegen eines Fensters rücken Bilder nun zusammen wie beim Programmstart. Test in speicher_waveshare; Board offen. Test viermal nacheinander grün (26.12.). **Am Board belegt (p2):** Malen öffnet neben den vier Programmen auch unter einem Download mit 22 Mbit/s. **Am Board belegt (p2):** Malen öffnet neben den vier Programmen auch unter einem Download mit 22 Mbit/s.
- [x] **K154** Musik meldete bei einer falschen Datei „not found“, obwohl es sie gibt; im Stil „KolibriOS“ fehlte dem Taskmanager rechts das „MB“. Beides geändert, Bild offen. **Belegt:** Testbilder `z111_kolibrios` und Musik angesehen.
- [x] **K155** Übersicht am Waveshare: Eine Karte wählen kostete bis 24 ms je Bild (5 ausgelassen), wenn ihr Fenster gepackt war: Jede Zeile wurde erst ganz entpackt, dann ausgedünnt. Jetzt entsteht gleich nur, was zu sehen ist, und gleiche Zeilen nur einmal. Messung offen. Nachweis (Waveshare, p2): Karte wählen 39 Bilder, 0 ausgelassen (p1: 5).
- [x] **K156** Waveshare mit vielen offenen Programmen: Wird ein Fenster gezogen, kostet das Entpacken der gepackten Fenster darunter 12 bis 15 ms je Bild (Titel ziehen unter Download: 22 von 70 ausgelassen). Nur der Schreibtisch liegt in Feldern von 16 × 16, Programme noch in ganzen Zeilen. Vorhaben: auch sie in Feldern ablegen, einfarbige mit einem Eintrag, und Kachel für Kachel am Stück entpacken. **Gebaut (26.12.):** Felder mit Palette aus 2, 4 oder 16 Farben, kleiner als die Zeilen (Einstellungen 176 statt 197 KB) und am Stück gelesen. Kommt mit p2 aufs Board. **p3, unter Dauerdownload mit 22 Mbit/s:** 35 von 1435 ausgelassen (p2: 83 von 943), 31 statt 91 späte Reaktionen.
- [x] **K157** Suchrunde 3 (Abläufe), zehn Funde behoben, noch zu übernehmen: Nach einem Tastendruck hingen Einstellungen, Dateien, Uhr, Musik, Wetter, Taskmanager und Mesh; Termine liessen sich nicht ändern; der zweite Tipp traf das eben geöffnete Fenster; Suche kannte „Wecker“ und „Fotos“ nicht. Offen daraus: Meldungen liegen kurz über Minimieren und Schliessen; das PIN-Feld nimmt keine echte Tastatur; „Abbrechen“ nur in den Menüs des Desktops; eine PDF-Seite im Querformat ist bei 100 % breiter als das Fenster. Die zehn Behebungen sind im Produktstand. Die offenen Reste sind mit K167 behoben (Meldungen, PIN mit Tastatur, Menüs) oder waren schon richtig.
- [x] **K158** Pudding PANIK läuft am Guition mit 30 statt 60 Bildern: 18,7 ms je Bild bei 640 × 384, auch in 512 × 320 noch 18,3 (Rahmen 16,6). Würfelwelt 20 bis 30. **Am Board gemessen (Guition, „i6“, erste sechs Schritte):** 512 × 320: 60,8 Bilder/s, 0 ausgelassen (vorher 40,0; Arbeit 18,3 → 13,9 ms). 640 × 384: 56,7 (48,6; 20,3 → 17,3 ms). Würfelwelt 640 × 384 30,5 mit 24,3 statt 25,9 ms. Seither zeichnen Vierecke mit den Vektorbefehlen, Netze zerfallen in acht Teile (Nachbildung am PC: Würfelwelt 17,5 → 9,7 ms, Pudding 7,9 → 4,6 ms), Board offen. **p5 am Guition (26.12., 34 s im Spiel):** Pudding PANIK 60,5 Bilder/s bei 640 × 384, 2 Bilder ausgelassen (Arbeit im Mittel 12,9 ms); Würfelwelt 30,2 bei 640 × 384, 8 ausgelassen. Die Stufe wechselt 8 statt 12 Mal (p3), Würfelwelt fällt nie mehr auf jedes dritte Bild.
- [x] **K159** Waveshare: Beim Ziehen ganzer Fenster wartet die CPU 10 von 15 ms auf die 2D-DMA, die 3,7 MB je Bild bewegt (14 bis 15 ms). Versuch: Einen Teil der Kacheln liest die wartende CPU selbst. **Gemessen und verworfen (Waveshare, je 90 Bilder am Titel gezogen):** Holt die CPU 0, 1, 2, 3, 4, 6 oder 8 von acht Reihen selbst, fallen bei Sudoku 0, 1, 4, 10, 14, 22, 30 Bilder aus, beim App-Store 1, 0, 3, 8, 14, 24, 32. Der PSRAM ist der Engpass, nicht der DMA-Baustein. Damit ist es der vierte erfolglose Ansatz nach 2D-DMA mit zwei Paaren, CPU-Kopie und PPA.
- [x] **K160** DuckDuckGo: Das Logo ist ein `<svg>` im HTML, das zeichnet der Browser nicht; auch Symbole vieler anderer Seiten fehlen so. Gebaut: `<svg>` in der Seite, SVG-Bilder und SVG-Hintergründe mit eigenem Zeichner (Formen, Pfade, Striche, Verläufe, `<use>`; Tests 64 und 32 Bit, 20 000 Runden mit Zufallsdaten). Nicht dabei: Text, Filter, Masken. Dazu Seitenaufbau „Schweiz“ am PC 754 → 612 ms. Board offen. **Boards (p2, p3):** Das Logo steht auf beiden Boards da.
- [x] **K161** Browser gleich nach dem Einschalten: Das WLAN verbindet sich erst, und der Browser zeigt „No Wi-Fi“, bis man selbst „Try Again“ tippt. Jetzt lädt er von selbst, sobald es da ist (Test laedt_sobald_das_wlan_da_ist). Board offen. **Am Board belegt (Guition, Stand „netz2“):** Der Browser stand vor dem WLAN da, die Seite kam danach ohne Tipp.
- [x] **K162** TLS-Handschlag 1,3 s pro Verbindung, auch für 414 Byte: Die Ketten von Let's Encrypt brauchen drei Prüfungen auf der Kurve P-384, die der ECC-Baustein nicht kann. Gebaut: Sitzungen von acht Rechnern werden wiederaufgenommen, P-384 rechnet eigener Code (50 unabhängig berechnete Prüfwerte, p384_rechnet_richtig), kleine Zahlen multipliziert die CPU statt des RSA-Bausteins. Board offen. **Am Board belegt (Guition, „netz2“):** Verbunden nach 27 bis 83 ms beim zweiten Mal (vorher 1300 ms), beim ersten Mal nach 280 bis 670 ms.
- [x] **K163** „Schweiz“ in Wikipedia: Die Seite kommt schneller an, als NetSurf sie einliest. Alles Gesammelte lief in einem Rutsch von über 2 s, und die Speicherprüfung sah den Bedarf noch nicht. Gebaut: höchstens 32 KB HTML je Runde. Speicherregel nach Messung am PC (32 Bit) anpassen, Board offen. **Guition, „netz2“:** „Schweiz“ ist nach höchstens 12 s zu lesen (vorher nach 20 s noch weiss), gekürzt auf 350 KB. Am PC (32 Bit) braucht die Seite mit 150, 300 und 450 KB HTML 8,7, 11,0 und 14,8 MB; mehr passt neben dem übrigen System nicht in den Speicher. **p4, Guition:** „Schweiz“ steht 20 s nach dem Antippen da. Das Kürzen selbst gehört zu K172 (Browser).
- [x] **K164** Waveshare: Wischt man von unten nach oben, bewegt sich 212 ms lang nichts (16 Bildwechsel; Guition höchstens 2). Die Karten hängen zwar am Finger, davor entstehen aber Fenster, verkleinerte Bilder und das Glas über den ganzen Schirm. Schritte werden gemessen. **Am Board („netz3“):** Zweites Öffnen 118 statt 212 ms, erstes 16 Bildwechsel (Räumen, K166). Zeitmarken für den Rest laufen. **Am Waveshare mit Zeitmarken:** erste Bewegung rund 46 ms nach dem Finger statt 212 ms; „übersicht auf“ 23 Bilder, 0 ausgelassen.
- [x] **K165** Waveshare: Das Startmenü erscheint erst 118 bis 147 ms nach dem Tipp, obwohl sein Bild vorgezeichnet ist: Untergrund holen 34 bis 42 ms, durchrechnen 17, Fenster anlegen 16, Bild kopieren 28 bis 68. Jetzt wird das vorgezeichnete Bild selbst zum Fenster; hat sich darunter etwas geändert, folgt das Glas danach (Test menue_vorab). Board offen. **Am Board (Waveshare, „netz3“):** Das Menü steht nach 3 ms (vorher 106 bis 147), die Berührung ist nach einem Bildwechsel zu sehen. Neben drei Programmen musste jeder Start trotzdem erst 2,1 MB räumen (150 ms): siehe K166. **Am Waveshare:** Start bis Fenster 14 ms, sichtbar nach einem Bildwechsel, auch neben drei Programmen.
- [x] **K166** Knapper Speicher am Waveshare: Startmenü und Übersicht verlangten je 2,1 MB am Stück für ihren Heap, brauchten aber 0,1. Neben drei Programmen räumte jeder Start erst 150 ms und warf das vorgezeichnete Bild weg. Jetzt kleine Heaps, das Bild unter dem Glas liegt daneben; zerstückelter Platz wird zusammengerückt, auch abgelegte Fensterbilder und Tabellen. Test speicher_waveshare: Starts ohne Räumen in unter 1 ms, der Browser findet danach 11,1 MB am Stück. Grosse Bilder beginnen dazu auf 128 Byte: Je nach Glück rollte dieselbe Liste mit 14,3 oder 16 ms je Bild. Board offen. **p3 am Waveshare:** 34 Programme starten im Mittel in 130 ms (längster 174), Übersicht nach 6 ms, Startmenü nach 14 ms, Suche nach 72 ms.
- [x] **K167** Suchrunde 4 (alle Abläufe mit Tastatur, ohne WLAN, bei vollem Speicher): 19 Funde behoben (Mitteilungen verdecken keine Knöpfe mehr, PIN mit echter Tastatur, Menüs ohne „Abbrechen“, „Bild 2“ vor „Bild 10“, Fehlertexte sagen, was hilft, „WLAN einrichten“ überall als Knopf). Danach noch: Radio, Nachrichten und Wetter ohne „(HTTP 404)“, „WLAN vergessen“ mit Grund. Eine Runde ohne Fund steht aus. Weitergeführt in K172.
- [x] **K168** Vektorregister q3 überlebt einen Aufgabenwechsel nicht (ESP-IDF 5.5.5 sichert es nicht): Zwei Glasroutinen benutzten es ohne Sperre, falsche Punkte im Glas waren möglich. Behoben (e3b4692f); q3 benutzt nur noch die Drehung der Kacheln, darum kann es ihr niemand verändern.
- [x] **K169** Platz in der Firmware: Am Waveshare waren noch 8 KB frei, alles Neue zusammen war 24 KB zu gross. Drei Dinge zusammen: selten gebrauchte Funktionen auf Grösse übersetzt, das Logo und feste Wörter als Tabelle, Bild- und Schriftdaten ohne Verlust kleiner gepackt (`daten_packen.py`). Die Bilddaten allein brachten im Abbild nur 4,5 KB, weil der Bau die Symbole schon einzeln packt.
- [x] **K170** Suche am Waveshare: Bis das Fenster kam, vergingen 227 bis 242 ms, davon 150 für die Glassymbole der Treffer. Jetzt steht es mit dem Suchfeld sofort da, die Treffer folgen. Board offen. **Am Waveshare:** Das Fenster steht nach 73 ms statt 227 bis 242.
- [x] **K171** Platz in der Firmware, zweiter Teil: feste Wörter des Browsers als eine Tabelle statt 480 Einträge mit eigenem Code, Zeichenroutinen für Bildformate, die das Board nicht hat, nur noch am PC. Rund 35 KB; alle 145 Browsertests mit 64 Bit grün. Offen: 32 Bit, Grösse am Board. **32 Bit:** 159 Tests grün. **Grösse p4:** Waveshare 6 186 784 von 6 225 920 Byte (39 KB frei), Guition 6 057 440 von 6 094 848 (37 KB frei).
- [x] **K172** Suchrunde 5 (Alltagsprogramme, System und Spiele, 15 echte Webseiten; drei Helfer): läuft. Runde 5 fertig: Alltagsprogramme 14 Commits (Rechner nach „Fehler“, Notizen, Kalender, Zeitzonen der Nachrichten, Radio und Musik laufen weiter, Timer, Dateien), Browser 17 Commits (grosse Seiten im ersten Anlauf, Symbole als Maske, `background-size`, fetch mit eigenen Köpfen, `history.pushState`). Runde 6 (schnelles Tippen, Englisch, leere und volle Zustände): bisher 8 Funde behoben (Tipp gleich nach einem Wisch, Doppeltipp trifft nur, was schon da war, Mitteilungen übereinander, Kontrast 4,5 zu 1). **Fertig:** Die Runden gingen bis 30 weiter, jeder spürbare Fund steht als eigener Punkt darunter und ist behoben. Die letzte Runde (12 Webseiten, 135 Systemansichten, 22 Programme) blieb ohne neuen spürbaren Fund (K298, K299).
- [x] **K173** Gegenprüfung Runde 4 (Speicher, Netz, Bilder, Programme, Spiele; jeder Fund nachgeprüft): 20 Funde, keiner in den Spielen. Alle behoben: Die Reserve im Speicher zählte den Pool mit; Packen ohne Reserve; ein Iframe und ein Formular beim Warten auf das WLAN; Abrufe liefen nach erzwungenem Ende des Browsers weiter; bei vollem Speicher fehlten Stücke einer Seite; Bilder, die während des Zeichnens frei wurden; SVG in voller Grösse der `viewBox`; „Löschen“ traf die falsche Notiz; Wecker im Spiel über die Zeitumstellung; Fehlermeldungen mit grünem Haken; lange Dateinamen; Satzanfang nach Sonderzeichen. Mit Tests. Offen: alle Tests, Board. **Nachweis:** Tests der Module grün, p7 und p8d auf beiden Boards ohne Absturz.
- [x] **K174** Browser: Kam das WLAN erst nach dem Programmstart, stand die Fehlerseite am Waveshare noch bis zu
  14 s da (WLAN nach 6,2 s verbunden, neu geladen nach 20,4 s). Ursache: Ohne Arbeit schläft die Ereignisschleife von
  NetSurf 10 s und sah erst dann nach. Behoben: Wartet ein Neuladen, schläft sie höchstens 0,3 s. Dasselbe beim
  Neuladen ohne JavaScript. Test `laedt_sobald_das_wlan_da_ist` schläft jetzt wie das Board. Offen: am Board messen. **p4, Guition:** WLAN nach 5,4 s da, die Seite fordert 0,3 s später selbst neu an. **p4, Waveshare:** WLAN nach 6,2 s verbunden, 0,04 s später lädt die Seite neu (vorher 14 s); nach 17 s steht sie da.
- [x] **K175** Doppeltipp auf eine Rückfrage beantwortete sie gleich mit: „Zurückholen“ einer Sicherung, „Wirklich neu?“ in Spielen, Entfernen im App-Store, Termin löschen. Der zweite Tipp zählt jetzt erst 0,35 s nach der Frage (Tests `sicherung`, `neustart`). Offen: Kalender, Notizen und weitere Alltagsprogramme. Kalender, Notizen, Wake-on-LAN und die übrigen sind umgestellt (`crate::doppeltipp`, Tests `termine`, `notizen`).
- [x] **K176** Browser: Zeichen fremder Schriften (Chinesisch, Arabisch) standen als Kästchen mit vier winzigen Ziffern da. Jetzt ein ruhiges leeres Kästchen (Test `besondere_zeichen`). Der Hinweis über der Seite steht 5 statt 8 s und lässt sich wegtippen (Test `hinweis_weggetippt`). Offen: Bild vom Board. **Nachweis:** Bild vom Guition (p6): Wikipedia zeigt chinesische und arabische Namen als ruhige leere Kästchen.
- [x] **K177** Waveshare: Der Browser startet manchmal nicht („zu wenig Speicher“), neben Uhr, Wetter und Notizen unter Dauerdownload und einmal gleich nach dem Schliessen (p3, p4; p2 startete ihn). Offen: Ursache, Behebung, Nachweis. **Ursache (26.12., Messfassung):** Alle Fensterbilder waren gepackt und 10,9 MB frei, aber zwischen den Programmen klaffte ein Loch von 1,6 MB. Ein Fensterbild hatte dort gelegen, wo die kleinen Programme sonst beisammen liegen; das nächste startete darunter, und als das Bild wich, blieb das Loch. Für den Heap des Browsers und sein Fenster (1,8 MB) reichte das übrige Stück um ein paar KB nicht. **Behoben:** Bevor ein kleines Programm startet, rücken solche Bilder nach unten (`ablegen::oben_platz`, `bereichspool::im_weg`; Tests `was_im_weg_steht`, `speicher_waveshare`: Browser neben drei Programmen mit 9348 KB, vorher keiner). Dazu startet der Autopilot Programme jetzt in einem eigenen Faden wie ein Tipp: Vorher stand die Bildschleife dabei bis zu 2 s. **Offen:** Nachweis am Waveshare (p6). **Nachgemessen (p6, 26.12.):** Das genügte nicht, der Browser startete am Board weiter nicht, und „Bilder“ brauchte nach Malen 4,2 statt 0,5 s. Vermutete zweite Ursache: Der Start gibt Zwischenspeicher frei, die Taskleiste füllt sie in Ruhe gleich wieder. Behebung: Solange ein Programm startet, baut niemand welche auf (`start_laeuft`). **Offen:** Nachweis am Board (p7). **Zweite Ursache (Messfassung mit Speicherkarte, 26.12.):** Nach dem Packen blieb ein Loch: Das Bild von Notizen lag mitten im Speicher, weil das Umziehen nach einem einzigen Fehlversuch aufgab. Der grösste Block war 9301 KB, für das Fenster des Browsers fehlten 60 KB. **Behoben:** Das Umziehen versucht es bis zu 100 ms lang, das Hintergrundbild bleibt liegen, im Notfall startet ein Programm mit der Hälfte seines Speichers, und während eines Starts legt niemand Zwischenbilder an (Test `speicher_waveshare`, 64 Bit, mit künstlichem Loch: 6788 KB, vorher kein Start). **Nachweis (Waveshare, p7):** Neben Uhr, Wetter und Notizen unter Dauerdownload startet der Browser zweimal von zwei (8192 und 7936 KB), dazu elf Starts hintereinander von elf (je 10240 KB). „Bilder“ öffnet nach Malen in 0,1 statt 4,2 s.
- [x] **K178** Guition: Beim Start sinkt der freie PSRAM des Systems kurz auf 88 bis 131 KB (seit k40, k30: 515 KB). Offen: Wer ihn belegt. **Ursache:** Der JPEG-Dekoder lieh sich fürs Hintergrundbild 1,1 MB aus dem Heap des Systems (bei 349 ms, für 0,2 s; 141 KB blieben). **Behoben:** Er nimmt den Platz zuerst aus dem Speicher der Programme, wie am Waveshare. **Offen:** Messwert (p6). **Nachweis (Guition, p6):** Beim Start bleiben mindestens 521 bis 533 KB frei. Nach grossen Webseiten sinkt der Wert noch auf 91 KB, siehe K182.
- [x] **K179** Gegenprüfung Runde 5 (Laden und Zeichnen im Browser, Programme; drei Leser, jeder Fund nachgeprüft): 21 Funde. In den Programmen sechs, alle behoben: Musik bei gezogener Karte und „Alle wiederholen“ mit kaputter Datei am Ende, Radio beim Senderwechsel während einer Frage und beim Schliessen, Zeitzonen mit Namen, Doppeltipp im Kalender und in den Notizen (Tests `musik`, `radio`, `rss`, `termine`, `notizen`). Offen: 15 im Browser. Auch die 15 im Browser sind behoben. **Nachweis (26.12., Stand p8d):** alle Browsertests grün, 174 mit 64 Bit und 192 mit 32 Bit; Seiten auf beiden Boards ohne Absturz (Wikipedia, Artikel „Schweiz“, DuckDuckGo, srf.ch).
- [x] **K180** Waveshare: Im Betrieb sind nur 57 bis 73 KB interner Speicher frei (kleinster Wert 31 bis 43), davon rund 38 KB LP-RAM, das für DMA nicht taugt. **Behoben:** Fäden, die fast nur warten (WLAN, Aufräumer, Wachhund, WLAN-Suche, Schreiber der Spielstände am Desktop), haben ihren Stapel im PSRAM, die Tabellen für ISO 8859 bleiben im Flash; gerechnet 38 KB mehr. Die Speicherzeile nennt jetzt auch den Teil für DMA. **Offen:** Messwert (p7). **Nachweis (Waveshare, p7):** 94 bis 106 KB frei, kleinster Wert 83 KB über den ganzen Messlauf (p4: 33), davon für DMA mindestens 44 KB.
- [x] **K181** Einstellungen und Info öffnen beim ersten Mal langsamer als nötig (Waveshare 232 und 187 ms), weil sie erst dann das kleine Bild des Schreibtischs (67 ms) und das Logo (42 ms) rechnen. Und wer eine Einstellung liest, während gespeichert wird, wartet bis 0,9 s. **Behoben:** beides entsteht in Ruhe vorher; beim Speichern gilt der alte Inhalt aus dem Speicher (Test `libini_vorrat`). **Offen:** Messwert (p7). **Gemessen:** Einstellungen beim ersten Mal 217 statt 232 ms, danach 147; Info 153 statt 187 ms (p7).
- [x] **K182** Guition: Nach grossen Webseiten sind dem System kurz nur 91 KB PSRAM geblieben (kein Leck: Rund 40 s nach dem Browser sind die Puffer der Verbindungen wieder frei). **Behoben:** Der Speicher der Programme gibt rund 555 KB ab (18,5 statt 19,1 MB), der Waveshare bleibt gleich (Test `groesse_des_pools`). **Offen:** Messwert vom Board. **Gemessen (p8d, dieselben Seiten):** Es blieben mindestens 367 KB statt 91 KB.
- [x] **K183** Browser: Im dunklen Design blitzte beim Öffnen eine weisse Fläche auf, bis die Startseite stand (Bild vom Waveshare, p7). **Behoben:** Die leere Fläche hat die Farbe der Startseite (Test `meldungsleiste_laedt`, hell und dunkel). Ausserdem holte der Browser bei jedem Start das Symbol der Suchmaschine aus dem Internet, obwohl es nirgends steht; das ist weg. **Offen:** Bild vom Board. **Beleg:** Bilder vom Guition (p10): Der leere Browser und die Startseite sind von Anfang an dunkel.
- [x] **K184** Browser: Logos und Zeichen, die eine Seite im dunklen Design mit `filter: invert()` umkehrt, blieben schwarz auf schwarz (Wikipedia, p7). Offen: Behebung, Test, Bild vom Board. **Behoben:** `filter: invert()` wirkt auf Bilder und Hintergrundbilder, vererbt und mit Prozentwerten (Tests `bild_umgekehrt`, `symbol_als_maske`). Bild vom Board steht aus. **Beleg:** Bild vom Guition (p10): www.wikipedia.org im dunklen Design mit hellem Schriftzug.
- [x] **K185** Waveshare: Beim Verschieben und Schliessen von Einstellungen fielen unter Dauerdownload viele Bilder aus (p7: 86 von 943). Die Pausen beim Lesen aus dem Netz halfen wenig (p8a: 76 von 984). **Ursache (Vergleich, 26.12.):** nicht das Netz. Mit Browser dahinter und ohne Download 83 von 972, mit Download und ohne Browser nur 35 von 1111. Das zweite Fenster lag gepackt im Speicher und wurde bei jedem Bild neu ausgepackt (14 ms). **Änderung:** In Ruhe packt die Taskleiste die beiden vordersten Fenster aus, ein grosses Programm im Hintergrund gibt dafür unbenutzten Speicher ab. Offen: Der Speichertest `speicher_waveshare` ist damit rot (der Browser bekommt nach der Runde 10116 statt mindestens 10496 KB), danach Messung am Board. **Erledigt mit K189:** p9 42 von 985, p10 44 von 1033 (p7: 86 von 943). Der Rest liegt an der Speicherbandbreite (H5).
- [x] **K186** Browser: Schatten hatten nie eine Unschärfe (libcss verwarf die Zahl), Ecken waren gestuft, und runde Fotos blieben eckig. **Behoben:** weicher Verlauf mit `spread`, geglättete Ecken auch für Bilder, beschnittene Karten und Textstücke (Tests `weicher_schatten`, `runde_ecken`, 64 Bit). Offen: alle Browsertests in 64 und 32 Bit, Bild vom Board. **Nachweis (26.12., Stand p8d):** alle Browsertests grün, 174 mit 64 Bit und 192 mit 32 Bit; Seiten auf beiden Boards ohne Absturz (Wikipedia, Artikel „Schweiz“, DuckDuckGo, srf.ch).
- [x] **K187** Der Browser bekam neben drei Programmen manchmal zu wenig Speicher. **Ursache:** Die Liste des Bildplaners wuchs gerade dann, wenn der Speicher des Systems knapp war, lag danach für immer mitten im Speicher der Programme und teilte ihn in zwei Hälften. **Behoben:** Sie liegt im Speicher des Systems (Test `speicher_waveshare`: vorher 4 von 5 Läufen rot, jetzt 7 von 7 grün, der Browser startet mit 10240 bis 10496 KB).
- [x] **K188** Das Abbild war wieder bis zu 7,8 KB grösser als sein Platz. **Ursache:** Die Suche las Zahlen mit der Standardbibliothek, und die bringt eine Tabelle von rund 14 KB mit. **Behoben:** `kern::zahl::lesen`. Jetzt 6 216 176 von 6 225 920 Byte (Waveshare) und 6 084 736 von 6 094 848 (Guition).
- [x] **K189** Waveshare: Auch mit K185 fielen neben dem Browser noch 69 von 990 Bildern aus. **Ursache:** Über die ganze Breite lassen Fenster ringsum drei Punkte frei. An diesem Rand und an den Ecken wurde jedes Fenster dahinter in der ganzen Kachel ausgepackt, eines über das andere (13 ms je Bild). **Behoben:** Gezeichnet wird nur der Streifen, den die Fenster darüber frei lassen: 20 000 statt 80 000 bis 430 000 Punkte je Bild (Test `ziehen_stuecke`, 12 Läufe `affe_kacheln`). **Offen:** Messung am Board. **Gemessen (p9):** neben dem Browser 41 statt 69 ausgelassene von rund 1000 Bildern, mit laufendem Download 42 statt 73. Der Rest liegt an der Grenze der Speicherbandbreite (H5). Hauptablauf: 6331 Bilder, 6 ausgelassen.
- [x] **K190** Suchrunde 9, System: drei spürbare Funde (die Suche kannte „wifi“, „batterie“ und den Task-Manager nicht; Uhr und Info ohne Rand auf hellem Grund; Ordner im Papierkorb sprangen auf „SD-Karte“) und fünf bekannte Kleinigkeiten, alle behoben (Tests `suche`, `gesten`, `dateimanager`, `uhr`, `tastatur_finger`).
- [x] **K191** Suchrunde 8, Browser im Alltag: sieben spürbare Funde. Der schwerste: Schloss man das Menü mit einem Tipp daneben, zählte der nächste Tipp oben doppelt, und nach dem nächsten Wischen reagierte die Werkzeugleiste nicht mehr. Dazu: Wischen nach einem Tipp ins Textfeld markierte Text; die Tastatur kam nach dem Ausblenden nicht wieder; die Fehlerseite begann nicht oben; `mailto:` und `tel:` taten nichts; Geräte im Heimnetz (192.168.…, fritz.box) gingen nur über https; Verlauf und Skripte zeigten UTC. Alle behoben (Tests `browser_rollen`, `eingabe_adresse_oder_suche`, `lesezeichen_verlauf_adressleiste`; 192 Browsertests mit 32 Bit grün).
- [x] **K192** Suchrunde 9, Programme: sechs spürbare Funde. Der wichtigste: Ging die Bildschirmtastatur unter dem noch liegenden Finger auf, zählte der nächste Tipp ins selbe Feld nicht, und bei beschäftigten Programmen ging ein Tipp verloren. Dazu: Termin nach gescheitertem Speichern weg, Liste nach dem Einfügen, Namen von Notizen mitten im Wort abgeschnitten, Meldungen in Wetter und Radio. Alle behoben (Tests `tastatur_feld`, `termine`, `dateimanager`, `notizen`, `wetter`).
- [x] **K193** Platz im Abbild: Die Vorbereitung der Stylesheets war ganz auf Tempo übersetzt (54 KB). Schnell bleibt nur, was jedes Zeichen ansieht: 43,5 KB, also 11 KB frei.
- [x] **K194** Ein Doppeltipp auf „Jetzt sichern“ löschte die Meldung „Gesichert.“ gleich wieder. Behoben (Test `sicherung`). Gefunden beim Ansehen aller 423 erneuerten Testbilder.
- [x] **K195** Suchrunde 10, Installation und Doku: 25 Stellen in Anleitung, Web-Flasher und README stimmten nicht mehr mit dem Gerät überein oder fehlten (Schritte im Flasher, Firefox ab 151, Karte im Betrieb, „Gerät zurücksetzen“ in jedem Stil, Fenster schliessen, neu starten). Berichtigt.
- [x] **K196** Gegenprüfung der Änderungen seit p8d: keine schweren Fehler, vier kleine Lücken. Ein Tipp, der auf einen Buchstaben wartet, traf das Fenster dahinter, wenn der Buchstabe das vordere schloss; von zwei wartenden Tipps ging der zweite verloren; der Browser nahm für einen neuen Druck die alte Lage; ein gehaltener Regler verlor beim Klingeln seinen Wert. Behoben (Test `gesten`).
- [x] **K197** Rote Tests der letzten vollen Runde: Die Uhr der Probeläufe stand beim Warten still, so galt der zweite Tipp auf den Startknopf als Doppeltipp. Berichtigt; das Raster der Schatten haftet jetzt auch am PC-Massstab an der Seite.
- [x] **K198** Suchrunde 10, System: drei spürbare Funde. Ein nach unten oder links geschobenes Fenster liess sich nicht mehr fassen (Test `gesten`); im Stil „KolibriOS“ lag „Anderes Netz...“ über dem Zurück-Knopf (Test `oldschool`), und die Taste „€“ sowie “ „ … • zeigten ein Kästchen (Test `euro_und_satzzeichen`). Behoben.
- [x] **K199** Browser, 20 echte Seiten (Suchrunde 11): jQuery 3 lief nicht an, damit fehlte vielen Seiten das Menü; `hidden` und geschlossene `<dialog>` standen trotzdem da; gutefrage.net blieb schwarz, weil ein ganz durchsichtiger Schleier über der Seite deckend gezeichnet wurde. Behoben, die Seiten am PC angesehen, Tests in `netsurf`.
- [x] **K200** Dauertest am Waveshare (Programme ohne Pause öffnen und schliessen): Absturz nach 413 s. Jeder Programmstart liess rund 280 Byte internen Speicher liegen (101 KB frei nach 20 s, 45 KB nach 395 s). War er fast leer, lagen Puffer der Vektoreinheit im LP-Speicher, den sie nicht beschreiben kann. Ursachen: ESP-IDF gab beim Ende eines Fadens Rusts Faden-Objekt nicht frei, und Sperren beendeter Programme blieben stehen. **Belegt (p12, 26.12.):** Waveshare 15 Minuten ohne Pause, 98 KB frei nach 20 s, 96 KB nach 896 s; Guition 10 Minuten, 161 KB nach 30 s, 159 KB nach 567 s; je 0 Abstürze, 0 Neustarts.
- [x] **K201** SD-Karte im Betrieb gezogen: Sie antwortet erst nach einem Neustart wieder, und das Gerät sagte es nicht. Die Meldung nennt jetzt, was hilft, und der freie Platz der fehlenden Karte steht nicht mehr da. Das Wiedererkennen im Betrieb braucht eine echte Karte zum Prüfen und steht darum bei den Ideen, nicht hier.
- [x] **K202** Suchrunde 11, System: vier spürbare Funde. Vom Rand hereinwischen tat in der Liste der Zeitzonen nichts (Test `einstellungen`); lange Dateinamen brachen mitten in der Endung um (Test `messen_kuerzen_umbrechen`); ein Doppeltipp auf „Installieren“ brach den Download ab (Tests `appstore`, `wlan`); bei offener Übersicht holte ein Tipp in der Taskleiste das falsche Programm nach vorn (Test `uebersicht`). Behoben.
- [x] **K203** Suchrunde 11, Programme: drei spürbare Funde. Texte von älteren Windows-Programmen zeigten in den Notizen Kästchen statt Umlauten (Test `notizen`); Netzwerk-Test und Download-Test schrieben nur ins Protokoll, nach dem Antippen geschah scheinbar nichts (Tests `c_programme`, `stabil`); klingelten Wecker und Timer zugleich, galt „Schlummern“ dem falschen (Test `wecker_und_timer`). 92aa335c, 58417725, 98bbaa52.
- [x] **K204** Nachlese zu K200, gelesen statt gemessen: Schloss man den Browser während eines Downloads, blieb die halbe Datei liegen und am Board einer der acht Dateiplätze belegt (Test `download_beim_beenden`); der Aufräumer verlor nach einem Absturz je Faden 16 Byte; die Suche nach freiem Platz liess sich mitten drin anhalten. 330fcaf5, 75727ad2.
- [x] **K205** GitHub-Startseite neu (Wunsch des Nutzers, 26.12.): Logo, grosses Bild hell und dunkel, vier Abschnitte mit je einem Bild, der Rest zum Aufklappen. 47 Links und Anker geprüft, Vorschau vom Nutzer gelobt. 27c4eab9.
- [x] **K206** Offene Pull Requests (Wunsch des Nutzers, 26.12.): aus 16 die Angabe `-ChipRevision` übernommen und ergänzt (d48f9016), die Partitionstabelle nicht, sie verschöbe `daten`; 12 mit Dank geschlossen; Hinweise zu 8 und 14 gepostet; 7 wird nach der Veröffentlichung geschlossen (überholt). Alle Antworten mit OK des Nutzers. Der 10,1-Zoll-Bildschirm wird laut Code ganz gefüllt, die Texte sagten noch „Balken“ (028aa22a).
- [x] **K207** Suchrunde 12, System: ein spürbarer Fund. Am Waveshare stürzten die Einstellungen ab, wenn man eine PIN festlegte und sie gleich danach änderte oder entfernte: Das Bild unter dem Ziffernfeld braucht 1,8 MB am Stück, im Heap fehlten 2 KB (Test `pin_waveshare`, 3 von 3 rot ohne, grün mit der Änderung). b4a49394.
- [x] **K208** Suchrunde 12, Programme und Spiele: drei Funde. Die Suche fand nichts, was hinten in einer langen Notiz steht, und keine Downloads, Dokumente und Musik im internen Speicher (Test `suche`, dazu `suche_waveshare` für den Speicher); ein offener Kalender blieb über Mitternacht auf dem alten Tag (Test `kalender`). 329b85e8, 00ab2425, b85dceca.
- [x] **K209** Suchrunde 12, Browser: sechs Funde. Texte übereinander auf zvv.ch, watson.ch und bettybossi.ch (Medienabfrage mit Null ohne Einheit, Prozenthöhe neben `aspect-ratio`, `var()` aus später geladenen Stylesheets), fehlende Bilder ohne `src`, klebende Wörter nach dem Zoomen, mittige Kästen um ihre halbe Grösse daneben. Je ein Test, rot ohne, grün mit der Änderung. aacf48cf, 78316b15, ca28728e, 7a97e609, a6f09572, c159eb51, d74a2a06.
- [x] **K210** Konsole: Wischen blättert bis zu 300 Zeilen zurück, eine Taste führt ans Ende (Abweichung C1 damit behoben). Test `konsole_sicht`. df2628a9.
- [x] **K211** Gegenprüfung der Speicher-Änderungen aus K200 und K204 durch einen unabhängigen Leser: ein Befund. Endete der Browser hart während eines Downloads und löschte der Nutzer die halbe Datei, konnte das späte Schliessen den Verzeichniseintrag einer anderen Datei überschreiben. Geschlossen wird jetzt nur, was unter seinem Pfad noch leer dasteht. a24b14cc.
- [x] **K212** Doku und Installation wie ein Neuling geprüft (Runde 13): sechs Funde, vier in den Anleitungen, einer auf der Installationsseite (Hinweis auf einen ungeeigneten Browser erst nach der Boardwahl) und einer in der Hilfe des Bauskripts. Dabei aufgefallen: „Gerät zurücksetzen“ verlangte im Stil KolibriOS keine PIN; jetzt in jedem Stil. b41057c8, 9ae41ae6, 24d01760, 04721660, 9a9544cc.
- [x] **K213** Browser: Zwei Adressen, die nicht antworten, hielten alles Weitere bis zu 20 s auf, auch die nächste Seite nach „Stopp“ (nur zwei Arbeiter laden). Ein Arbeiter, der 3 s lang keine Antwort hat oder nicht mehr gebraucht wird, zählt nicht mehr mit, dafür springen höchstens zwei weitere ein. 79e305b3. Nachweis am Board steht aus. Nachweis Guition r12d: keine Blöcke von 13 s mehr, bettybossi.ch und chefkoch.de erscheinen ohne den Rückfall nach 8 s.
- [x] **K214** Platz in der Firmware: Namen der Zeichensätze, die der Browser nicht lesen kann, entfernt (Test `zeichensaetze`). fa04c524. Nachweis: Messbau r12d Guition 6 072 544 Byte, vorher 6 090 160 (17,6 KB weniger, obwohl mehr drin ist).
- [x] **K215** Browser am Gerät: Rechner, die das Heimnetz sperrt (Werbeblocker im Router, Adresse 0.0.0.0), kosteten je 13 s. Der Browser sieht jetzt zuerst nach der Adresse und meldet die Sperre sofort. 29827ed4. Nachweis Guition r12d: gesperrte Adressen melden sich sofort.
- [x] **K216** Browser: 14 weitere Zähl- und Werbeskripte werden nicht geladen (auf zvv.ch kosteten sie 1,4 s Rechenzeit). 8c5daea0. Nachweis Guition r12d: Die Skripte stehen nicht mehr im Ladeprotokoll.
- [x] **K217** Browser: Bevor ein Bild aus Platzmangel wegfällt, gibt der Browser den Text schon ausgewerteter HTML- und CSS-Dateien frei (zvv.ch: 2,4 MB). b0c498ad. Nachweis am Board steht aus. **Belegt** auf beiden Boards (r12m, 0eaadb98): Logos bei Chefkoch und SRF sind da, die vorher fehlten; watson.ch mit seinen Stilen.
- [x] **K218** Aussehen im Stil Liquid Glass: Knöpfe sind Kapseln, farbige Symbolkacheln in Seitenleisten, grosse Ziffern enger, Akku kräftig grün, gewählter Knopf wie der gewählte Reiter, Schalter und Auswahl gleiten in 100 ms. Vorher/Nachher-Bilder angesehen; Stil KolibriOS unverändert (25 Bildschirme je Board verglichen). 0097304e, f8106ee5, fea49a20, addaa95f, a980c9dc.
- [x] **K219** Notizen: Die Meldung bei fehlender SD-Karte war seit K201 156 Punkte zu breit, das Wichtige fehlte (gefunden vom Test `platz` im grossen Testlauf). c9fb7802.
- [x] **K220** Test `speicher_waveshare` rot: Nach viel Benutzung bekommt der Browser nur 7 bis 9 statt 10,7 MB. Ursache wird gesucht. **Behoben** (6ed818c3): Die Liste, wie die letzten 256 Programme endeten, wuchs beim 129. Ende auf 12 KB und kam bei knappem Speicher mitten in den Platz der Programme. Sie hat ihren Platz jetzt von Anfang an; die Liste des Bildplaners zieht aus dem Pool aus. Test `bleibt_im_heap` vorher rot; `speicher_waveshare` 2 von 2 Mal grün (Browser 10 884 und 11 140 KB). Nachtrag: Der letzte rote Lauf in der ganzen Suite kam vom Testprogramm selbst (es sammelt Ausgaben in einem wachsenden Puffer, 59 bis 112 KB mitten im Platz der Programme), nicht vom System. Der Test startet sich jetzt mit offener Ausgabe neu; ganze Suite grün.
- [x] **K221** Guition: Browser, Bilder und PDF bekommen 2 MB mehr Speicher, solange der Vorrat über 17 MB gross ist. 40868282. Nachweis am Board steht aus. **Belegt** am Guition: Heap-Spitze des Browsers 11 858 KB (vorher höchstens 10 752), 0 Abstürze in zwei Seitenläufen; chefkoch.de lässt 2 statt 51 Bilder aus.
- [x] **K222** Gegenprüfung der Änderungen seit p12 (nur gelesen): kein Absturz, kein Leck. Fünf Befunde im Browser: „Neu laden“ bei knappem Speicher kann leer enden, Namensauflösung vor jeder offenen Verbindung, 64-Bit-Zeit ohne Sperre, Hell/Dunkel nach Freigabe des Texts, interner Speicher für Ersatzarbeiter. **Fertig**: alle fünf Befunde behoben (48 KB interner Speicher für weitere Arbeiter 7c1b52ca; Text der Stylesheets bleibt, bis die Stile gewählt sind, ff4366d3).
- [x] **K223** Suchrunde 13, System: Eine Mitteilung unter der Sperre lag danach auf „Minimieren“ und „Schliessen“ (Test `notify_grund` rot, dann grün). 2b20978b.
- [x] **K224** Suchrunde 13, System: Startmenü oder Schnelleinstellungen bei offener Tastatur: Sie schien dauerhaft durch das Glas (Test `menue_tastatur` rot mit 52 920 Punkten, dann grün). 37ea7bae.
- [x] **K225** Suchrunde 13, System: Nach einem falschen WLAN-Passwort stand oben „Verbunden“, unten „Nicht verbunden“. Die Meldung nennt jetzt das Netz (Test `gescheitert_nennt_das_netz`). da7b319e. Dazu ein Test für „Gerät zurücksetzen“ mit PIN in allen Stilen, 3d5a711d.
- [x] **K226** Suchrunde 13, Browser: 8 Funde behoben (Knöpfe ohne Schrift, Grossbuchstaben mit Umlauten, Symbole aus SVG-Dateien, abgeschnittene Karten, Menüs unter dem Inhalt, verrutschte Knöpfe, `onclick` mit Element-Namen, leere Antwort ohne Meldung). Je ein Test, vorher rot. 21fff780 bis c067f4c3.
- [x] **K227** Suchrunde 13, Programme: 4 Funde behoben (kleine Spiele liefen hinter anderen Fenstern weiter, Wort am Solitär-Knopf, umbenannte Lieder und Notizen). Je ein Test, vorher rot. 63df2a4d bis 2ee7f880.
- [x] **K228** Absturz des ganzen Geräts durch den Browser (Waveshare, watson.ch, zweites Laden): Der Kern lehnte eine doppelte Freigabe ab, die C-Bibliothek gab den Block danach trotzdem an das System zurück. In Arbeit in wt_pr, Nachweis am Board steht aus. **Behoben, am Board belegt** (7cf2786f, 2f527fe8, Stand r12h): derselbe Ablauf mit sechs grossen Seiten auf beiden Boards, watson.ch zweimal: 0 Abstürze, 0 Neustarts (vorher 1 Absturz, 1 Neustart).
- [x] **K229** Browser rechnet auf zvv.ch rund 10 s (Stichproben am Guition, 10 493 Proben): 18 % Einsortieren in die Liste der Stil-Regeln, 6 % Schreiben von Verlauf und Cookies auf den Flash mitten im Laden, 8 % Sprünge zum Sichern der Register, Rest CSS-Vorbereitung. Dazu wurde ein <style> bei jedem Stück aus dem Netz ganz neu gelesen. **Verbessert** (daae2e49, dc96d69a), Rechenzeit am Guition vorher/nachher, dieselben Seiten und Zeiten: watson.ch 13,9 auf 10,4 s, bettybossi.ch 8,6 auf 6,5 s, zvv.ch 12,0 auf 11,5 s; Waveshare: bettybossi.ch 9,5 auf 6,8 s, srf.ch 6,3 auf 5,2 s.
- [x] **K230** Code-Durchsicht (8 Bereiche, je ein zweiter Prüfer): 27 Funde bestätigt, 1 widerlegt. Der schwerste: `mv datei .` in der Konsole löscht die Datei. Dazu PDF-Betrachter mit gescannten Seiten, Lesezeichen bei vollem Speicher, Spielstände von Quake und Doom bei Stromausfall, verlorene Erinnerungen in Termine. Behebung läuft (Listen A, B und C). **Alle 27 behoben**, je mit Test: Kern und Programme 0798a26a bis 369a1a16 (13 Commits, 14 Funde), Spiele, PDF und Web-Speicher c825ecdf ff. (8 Commits), Browser 7c1b52ca bis daae2e49. Zwei bewusste Grenzen: Ein eingescanntes PDF, das nicht in den Speicher passt, zeigt eine graue Fläche statt abzustürzen; beginnt das Ziehen mitten im Ausblenden, verblasst der Rest noch am alten Ort.
- [x] **K231** Browser zeichnet jede Seite zweimal zusätzlich für Vorschaubilder im Verlauf, die nirgends zu sehen sind: je 1,4 bis 3,6 MB Zwischenspeicher und die ganze Zeichenzeit. Kopie von `browser_history.c` ohne die Bilder, Nachweis steht aus. **Behoben** (daae2e49): keine Vorschaubilder im Verlauf mehr, je Seite zweimal weniger gezeichnet; 32 Bit 206 Browser-Tests grün.
- [x] **K232** Wachsende Blöcke ziehen um, auch wenn dahinter Platz ist (Kopie, und solange doppelter Speicher). Heap lässt sie an Ort und Stelle wachsen; Test `waechst_am_ort`. Nachweis am Board steht aus. **Behoben** (a9b0c8bd), kern 32 Bit grün, beide Boards 0 Abstürze in den Seitenläufen r12m.
- [x] **K233** Suchrunde 14, System: sechs Funde, alle behoben, je mit Test, der vorher rot war: Mitteilung verschwindet beim Wechsel von Stil oder Hell/Dunkel (`notify_speicher`); Wetter-Widget sagt nicht, dass sein Stand alt ist (`inhalt_je_kachel`); „Anordnen“ zeigt ausgeschaltete und verschweigt neue Widgets (`anordnen`); „Akku schwach“ bleibt nach dem Laden stehen (`energie`); stehende Meldungen bleiben nach dem Sprachwechsel in der alten Sprache (`appstore`, `sprache`); Fenster hinter einer Rückfrage halb hell, halb dunkel (`dunkel`). Commits 7e9a6aa3 bis f7c43883.
- [x] **K234** Browser-Speicher: Jeder Block kostete 16 Byte Kopf, grosse Seiten haben 72 000 bis 150 000 davon. Jetzt 4 Byte (6b8c5cca); ein grosses `<style>` wird einmal statt je Netzstück gelesen (48404ee9); Dateien ferner Bilder werden hergegeben und in der Nähe neu geholt (8a9ba533). Am PC mit der Grösse des Waveshare: srf.ch 10 608 auf 8 963 KB, watson.ch nicht mehr gekürzt. Offen: chefkoch.de, Nachweis am Board. **Belegt**: beide Boards 0 Abstürze, die Bilder oben auf chefkoch.de und srf.ch sind da (Bilder vorher/nachher). Grenze: Sehr grosse Seiten zeigen nur den Anfang und sagen es.
- [x] **K235** SD-Karten mit exFAT (ab 64 GB) lesen und schreiben: fertig und am PC geprüft (512 GB, 6 mal rund 345 Stromausfälle, 3 000 beschädigte Karten), aber nicht aufgenommen. Gründe: exFAT ist von Microsoft patentiert, für Geräte ohne Linux ist keine Zusage bekannt (Entscheid des Nutzers vor einem Release); dieselbe Bibliothek verwaltet auch die eingebauten Daten; keine Karte zum Prüfen da. Bis dahin: Karte auf FAT32 formatieren. **Entschieden** (27.12.): nicht aufgenommen, siehe „Abweichungen“. Anleitungen, README und Versionshinweise nennen FAT32, und *Einstellungen → Speicher* meldet eine Karte, die sich nicht lesen lässt.
- [x] **K236** Suchrunde 14, Browser: neun Funde, alle behoben: Tab-Liste verschwindet beim Laden; ganz weisse Seiten ohne Hinweis (migros.ch, sbb.ch); endlose Weiterleitung meldet „keine Verbindung“; Kästchen statt Symbolen; Inhalt in Schablonen unsichtbar (meteoschweiz.admin.ch); Dateifeld ohne Wirkung; Auswahlfeld ohne Pfeil; lange Adressen laufen aus dem Kasten; GitHub mit zufälligen Farben. Commits 8c28f501 bis ae939171, 64 Bit 197 Tests grün.
- [x] **K237** Suchrunde 14, Programme: sechs Funde, alle behoben, je mit Test, der vorher rot war: graues Viereck nach dem Antippen (Kalender, Wecker, Passwörter), umbenannte Fotos in Bilder, springende Reiter, „Zurück“ in Solitär nach dem Sieg. Commits 98f59ada bis 0bdc26ec.
- [x] **K238** Kleines aus Runde 14: Reiter in Meshtastic und Schalter im Dateiserver gleiten noch nicht; „Rekord“, „Lädt…“ und „Verbinde…“ einheitlich; kurze Meldungen in Kalender, Wetter und Netzwerk nach dem Sprachwechsel; „Zurücksetzen“ und Pflichtfelder in Web-Formularen; Download ohne Datenordner bleibt stumm; Doom merkt sich Lautstärke und Steuerung nicht. **Behoben**: Reiter und Schalter gleiten überall, Wörter einheitlich, Meldungen in der neuen Sprache (2aeef8ce); Doom merkt sich die Menü-Einstellungen, auch bei Stromausfall beim Speichern (8c4a7d43, Test weiterspielen); „Zurücksetzen“, Pflichtfelder und Download ohne Speicher (0eaadb98, Test formular_knoepfe mit und ohne JavaScript).
- [x] **K239** Platz: Mit allen Behebungen aus Runde 14 waren die Images 11 KB (Waveshare) und rund 12 KB (Guition) zu gross. Schriften, Symbole und Hintergründe mit LZMA statt Deflate (eigener Entpacker `kern/src/dicht.rs`, Inhalt Byte für Byte gleich): 31 KB weniger beim Waveshare. HTML-Zeichennamen 24 auf 14 KB. **Endstand (28.12.):** Waveshare 6.214.048 von 6.225.920 Byte, Guition 6.091.760 von 6.094.848. Desktop 0,66 s nach dem Startbild (Waveshare, vorher 3,0) und 0,52 s (Guition).
- [x] **K240** Suchrunde 15 (System, Browser, Programme und Spiele, Doku): fünf spürbare Funde, alle behoben. `mkdir` ohne Namen beendete die Konsole (jetzt eine Meldung); Prüfsummen mit Umlauten im Dateinamen passten nicht zur Datei; Musikliste blieb hinter dem Hochladen-Fenster alt (d4f05000); ein Skript, das am vollen Speicher scheiterte, liess die Seite halb geladen stehen (jetzt Neuladen ohne JavaScript); zwei falsche Angaben in der Doku. Damit zählt Runde 15 nicht als sauber. **Am Guition (28.12.):** `mkdir` ohne Namen meldet sich nur noch (Foto); die Prüfsumme von `Prüfung.txt` stimmt mit der am PC überein (3290ec3c…, Foto); 20min.ch und sbb.ch im Wechsel laden nach vollem Speicher ohne JavaScript neu (K303). Musikliste: Test am PC.
- [x] **K241** Browser, orf.at: Schlagzeilen ohne Bilder. Nachgestellt am PC mit dem Speicher des Waveshare: Nach dem Neuladen ohne JavaScript sind 5 MB frei, aber höchstens 575 KB am Stück; ein Bild braucht 738 KB. Dazu sac-cas.ch (erster Bildschirm weiss) und swissinfo.ch (erster Bildschirm leer, Text erst nach dem Rollen). **Behoben** (09d07eb7): Vor dem Neuladen ohne JavaScript geht die gescheiterte Fassung ganz weg, die Bilder von orf.at finden Platz. swissinfo.ch: Was eine Animation am Ende ausblendet, ist gleich ausgeblendet. sac-cas.ch: `attributes` mit Namen wie im Standard, der Text steht sofort da. Tests kachel_mit_picture, vorgaben_und_stylesheets, js_grundlagen_grosser_seiten.
- [x] **K242** Browser, nzz.ch: Ein grosses GIF, für das der Speicher nicht reicht, störte beim Rollen. **Behoben** (09d07eb7): Fehlt der Platz, bleibt das Bild leer, und das nächste Zeichnen versucht es wieder. Test gif_ohne_platz.
- [x] **K243** Browser: Seiten erschienen nach dem Neuladen ohne JavaScript manchmal ganz ohne Gestaltung (docs.arduino.cc, post.ch, ethz.ch). Zwei Ursachen: Bilder, Skripte und Stylesheets der alten Seite blieben bis zum nächsten Aufräumen verstreut liegen (5 MB von 9 MB), und ein <style> von 324 KB brauchte beim Umschreiben ein Vielfaches davon am Stück. **Behoben** (09d07eb7): Das Aufräumen geht so lange durch, bis nichts mehr frei wird; lange Stylesheets gehen in Stücken von 32 KB durch. docs.arduino.cc vorher 0 von 3 richtig, nachher 19 von 19 Aufrufen (6 Seiten).
- [x] **K244** Browser, gibb.ch: Alle Texte fehlten. Sie sind versteckt, bis ein Skript sie beim Rollen einblendet, und das ist ein ES-Modul. **Behoben** (09d07eb7): Solche Klassen (`slide-up`, `fade-in`, `data-aos` …) stehen gleich da, ausser was über anderem liegt. Fünf Fälle in vorgaben_und_stylesheets.
- [x] **K245** Browser, sac-cas.ch auf dem Waveshare: Neben den Skripten der Seite blieben 680 KB frei, zu wenig für ein Bild, und der Browser sagte nichts dazu. **Behoben** (09d07eb7): Findet nach drei Versuchen kein Bild Platz, steht in der Leiste „Speicher voll, Bilder fehlen. Im Menü hilft „Ohne JavaScript laden““. Von selbst lädt er nicht neu, das könnte eine Seite stören, die man gerade bedient. Test bilder_knapp_mit_javascript.
- [x] **K246** Browser, zoo.ch: falsche Farben, der Text war zudem abgeschnitten. Die Seite legt ihre Farben im `style` von `<html>` ab, das las der Browser nicht. **Behoben** (09d07eb7), Test `seite_versteckt_sich_nicht`
- [x] **K247** Browser, stadt-zuerich.ch: leere Seite. Sie blendet sich ganz aus, bis ihr Skript bereit ist (`html:not(.hydrated)`). **Behoben** (09d07eb7): Eine Regel, die nur die ganze Seite versteckt, gilt nicht. Test `seite_versteckt_sich_nicht`
- [x] **K248** Browser, uzh.ch: Texte sassen falsch, Bilderleisten waren nur so breit wie ihr Text. `calc(50% - 8px)` wurde gerundet oder zu `auto`. **Behoben** (09d07eb7): Breiten, Abstände und Lagen rechnen genau. Test `calc_gemischt`
- [x] **K249** Browser: Logos und Fotos fehlten auf bildreichen Seiten (uzh.ch, sac-cas.ch, srf.ch, post.ch). Ursache im System: Kürzte ein Programm einen Speicherblock, blieb der Rest belegt, je Bild 64 KB, auf einer Seite rund 4 MB. **Behoben** (09d07eb7): Der Rest wird frei, und der Block rückt nach vorn in eine Lücke. Eine Zeichnung (`<svg>`), für die gerade kein Platz ist, kommt nach. Tests `waechst_am_ort`, `bilder_knapp_zeichnung_kommt_nach`
- [x] **K250** Browser: graue Flächen statt Fotos auf langen Seiten (nzz.ch, 20min.ch, chefkoch.de). Der Dekoder rechnete 512 KB für einen Lesepuffer ein, den es hier nicht gibt, und hielt das Bild doppelt. **Behoben** (09d07eb7): Ein JPEG kommt Zeile für Zeile gleich in die Seite und braucht daneben nur zwei Blockreihen (progressiv die Werte aller Blöcke, in kleinen Stücken). Test `bild_verkleinert_dekodiert_bei_knappem_speicher`
- [x] **K251** Browser, digitec.ch und galaxus.ch: Im Suchfeld lagen zwei Texte übereinander. Die Seite versteckt den Platzhalter mit `::placeholder`, das kannte der Browser nicht. **Behoben** (09d07eb7), Test `platzhalter`
- [x] **K252** Browser, github.com: etwa jeder zweite Aufruf kam ohne Gestaltung. War der Speicher fast voll, scheiterte der Empfang der Grundvorlage, und sie galt trotzdem als fertig. Daneben lagen 1,9 MB schon gelesener Vorlagen im Speicher. **Behoben** (09d07eb7): Gelesene Vorlagen werden verworfen, eine leere Grundvorlage gilt als Fehler. Vorher rund 5 von 10, nachher 20 von 20 Aufrufen gestaltet. Test `stylesheets_ohne_text`
- [x] **K253** Browser, ikea.com: In 3 von 22 Aufrufen reichte der Speicher für die Skripte nicht und die Seite ging verloren. **Behoben** (09d07eb7): Sie lädt dann ohne JavaScript neu
- [x] **K254** Browser, lichess.org: leere Seite. `". .main. ."` sind fünf Felder, gelesen wurden drei; `minmax(auto, 1300px)` galt fest als 1300 px; `37deg` als Farbton und eine Farbe neben einem Verlauf (`#222 linear-gradient(…) no-repeat`) fielen ganz weg; helle Farben unter `html.light` galten nicht. **Behoben** (09d07eb7), Tests `raster_bereiche`, `verlauf_und_spuren`, `design_per_klasse`
- [x] **K255** Browser, hackaday.com und jede Seite mit jQuery 3: Beiträge und Bildwechsler fehlten. `textContent = ""` liess einen leeren Textknoten zurück, und jQuery hielt ihn für jedes neue Element. Unbekannte Selektoren wie `:visible` waren kein Fehler, darum wertete jQuery sie nie selbst aus. Versteckte Elemente meldeten kein `display: none`, `show()` und `toggle()` öffneten so kein Menü. Dazu fehlten rund 150 übliche Schnittstellen (`FormData`, `Range`, `Intl`, `TextDecoder`, `customElements`, Tabellen, Formularprüfung, „load“ der Bilder). **Behoben** (09d07eb7); Seltenes liegt in `js/nachschub.js` und lädt erst beim ersten Gebrauch. Test `javascript_schnittstellen` mit 75 Vergleichen
- [x] **K256** Browser, archive.org: Die leere Seite blieb ohne Hinweis, weil ihr Grund fast weiss ist (`#fbfbfd`). **Behoben** (09d07eb7), Test `meldungsleiste_leere_seite`
- [x] **K257** Browser, jobs.ch: Das Menü lag offen über der Seite. `transform: translateX(100%)` schiebt freie Kästen jetzt wirklich um ihre Grösse, auch `translate:`, `calc(-100% - 1rem)` und `100vw`. **Behoben** (09d07eb7), Test `ganz_verschoben`
- [x] **K258** Browser, grosse Seiten: „JavaScript-Speicher voll“ auf 9 von 12 Seiten. Ursachen: (1) Zu jeder Funktion blieb ihr Quelltext samt Zeilennummern liegen, (2) die kleinen Fächer der Skript-Maschine blieben halb leer belegt, (3) fertige Skripte und Stylesheets lagen doppelt im Speicher, (4) kleine Blöcke zerschnitten den Heap des Programms: 1 MB war frei, das längste Stück aber mass 3 KB, (5) bei winzigen Seiten Fehlalarm. **Behoben** (09d07eb7): Ein Skript von 624 KB belegt nach dem Einlesen rund 1690 statt 5161 KB, die Spitze sank von 7042 auf 3623 KB; Kleines füllt im Heap zuerst die Lücken (Rest beim Abbruch 324 statt 1003 KB). Selbst gehostete Zählskripte (Matomo, Adobe, Google) laufen nicht mehr mit. Tests `kleines_fuellt_luecken`, `fremde_skripte`, `ohne_js_rueckfall_beim_uebersetzen`
- [x] **K259** Browser, twint.ch: Der Text sass in einer schmalen Spalte. `grid-column-start` und `grid-column-end` einzeln gesetzt (auch zusammen mit `span`) gelten jetzt, ebenso die Zeilen. **Behoben** (09d07eb7), Test `raster_bereiche`
- [x] **K260** Browser, hackaday.com: Der Bildwechsler war ein leerer schwarzer Kasten. „load“ kam, bevor die Seite angeordnet war, alle Masse waren 0. Es folgt jetzt nach dem ersten Layout. **Behoben** (09d07eb7), Test `load_nach_dem_layout`; hackaday.com selbst misst noch früher und läuft darum ohne JavaScript (vollständig, mit Bildern)
- [x] **K261** Browser: Text sass in hohen Zeilen zu tief (60 Punkte hoch: 9 Punkte) und war in engen Überschriften oben abgeschnitten. Er steht jetzt auf der Grundlinie der Schrift, die Unterstreichung direkt darunter. **Behoben** (09d07eb7), Test `schrift_mitten_in_der_zeile`
- [x] **K262** Browser, bluewin.ch, theverge.com, kolibrios.org: Menüpunkte klebten aneinander. `margin-inline`, `padding-inline`, `padding-block`, `inset` und Verwandte galten nicht, ebenso `width: fit-content`, `max-content`, `min-content`. **Behoben** (09d07eb7), Test `kurze_abstaende`
- [x] **K263** Browser, toppreise.ch, jobs.ch: Verweise für Vorleseprogramme standen sichtbar über der Seite. Zahlen wie `-1e4px` und `clip-path` ohne Fläche gelten jetzt. **Behoben** (09d07eb7), Tests `kurze_abstaende`, `form_schneidet_alles_weg`
- [x] **K264** Browser, luzern.com: Nach einem Video oder Bild mit mehreren Quellen (`<source>`) lag der ganze Rest der Seite im Video und fehlte. **Behoben** (09d07eb7), Test `nach_dem_video`; das Vorschaubild eines Videos (`poster`) erscheint jetzt auch
- [x] **K265** Browser, tagesschau.de, dw.com: Die Skripte belegten den Speicher, die Bilder fehlten, und nur ein Hinweis stand da. Steht die Seite noch am Anfang, lädt sie jetzt von selbst ohne Skripte und mit Bildern. Seiten über 512 KB holt der Browser dafür neu, aus dem Zwischenspeicher blieb theguardian.com leer. **Behoben** (09d07eb7), Test `bilder_knapp_mit_javascript`; tagesschau.de vollständig mit Bildern
- [x] **K266** Browser, dw.com: dunkle Schrift auf dunklem Grund. Eine Farbe aus einer eigenen Eigenschaft (`var(--x)`) galt für die ganze Seite gleich, statt nach der Stelle des Elements. Dazu `rgb(from … r g b / .9)`, `grid-row: 2 / -2` und `grid-template-rows` mit `fr`: Der Titel steht jetzt im Bild. **Behoben** (09d07eb7), Test `farbe_am_ort`
- [x] **K267** Browser, edition.cnn.com: „Lädt …“ für immer. Die Seite bringt 3 MB Gestaltung im HTML mit; ging beim Laden der Speicher aus, brach der Abruf still ab. Jetzt erfährt es die Seite (Meldung oder gekürzt neu laden), und von einem so grossen `<style>` bleibt nur der Anfang. **Behoben** (09d07eb7), Test `html_ohne_skripte`
- [x] **K268** Browser, luzern.com: weisse Schrift auf weissem Grund, wo ein Video laufen sollte. Videos laufen im Browser nicht; ohne Vorschaubild sind sie jetzt dunkel wie ein Film. **Behoben** (09d07eb7), Test `nach_dem_video`
- [x] **K269** Browser, esphome.io: linke Hälfte leer. Eigene Eigenschaften aus `@media` für breitere Fenster (oder für den Druck) galten auch auf unserem Bildschirm. Jetzt zählt eine Abfrage nur, wenn sie auf dem Gerät gilt. **Behoben** (09d07eb7), Test `eigene_eigenschaften_nach_breite`
- [x] **K270** Browser, crates.io: „Leere Antwort vom Server (404)“. Der Browser sagte nicht, dass er eine Webseite möchte (`Accept: text/html`). **Behoben** (09d07eb7), Test `verlauf_der_seite`; crates.io selbst besteht nur aus Skript-Modulen, dafür steht jetzt eine klare Meldung da
- [x] **K271** Browser, galaxus.ch und digitec.ch: Menü und Logo in falscher Reihenfolge, Suchfeld über dem Inhalt. `order` in Flex-Reihen, `scale(0)`, `display: contents` und Eigenschaften aus dem `style` eines Elements fehlten. **Behoben** (09d07eb7), Tests `reihenfolge_und_schleier`, `durchsicht_css`
- [x] **K272** Browser: Eine Seite, die mit `<style>` endet, blieb ohne JavaScript für immer bei „Lädt …“ (migrosbank.ch). **Behoben** (09d07eb7), Test `stil_am_ende`
- [x] **K273** Browser: Die Regel nach einer Stückgrenze ging verloren, wenn davor ein unbekanntes `@…` stand (esphome.io). **Behoben** (09d07eb7), Test `regel_nach_stueckgrenze`
- [x] **K274** Browser: dunkles Design galt nicht, wenn die Farben unter `:root,::backdrop` oder `:root[data-theme=…]` stehen. **Behoben** (09d07eb7), Test `design_mit_backdrop`
- [x] **K275** Browser: 14 Punkte aus der Durchsicht der letzten Änderungen (Adressen in `url()`, `rem` bei eigener Grundschrift, Speicher von Elementdaten, Schnitt mitten in `</style` und andere). **Behoben** (09d07eb7), Tests `durchsicht_css`, `stil_sofort_nach_klasse`
- [x] **K276** Browser, migrosbank.ch: leer unter dem Kopf. Im Kopf stecken 800 KB zugeklappte Menüs; der Browser behält davon 64 KB und zeigt dafür den Inhalt. **Behoben** (09d07eb7), Test `html_ohne_skripte`, Bild geprüft
- [x] **K277** Browser, bs.ch: Logo und Symbole winzig (SVG ohne `viewBox`). **Behoben** (09d07eb7), Test `symbole_und_farben_am_ort`
- [x] **K278** Browser, zvb.ch: Das Ladebild blieb für immer stehen, weil es nur ein Skript wegnimmt. **Behoben** (09d07eb7), Test `ladebild_ohne_skript`
- [x] **K279** Browser, rtr.ch und srf.ch: Kopf weiss überdeckt, Symbole in der falschen Zeile (`position: sticky`, Vorlesetext). **Behoben** (09d07eb7), Test `symbole_und_farben_am_ort`
- [x] **K280** Browser, zeitzone.ch und nau.ch: dunkle Schrift auf dunklem Bild, Kopf grau statt rot. Farben als `rgb(var(--x))` gelten jetzt je Ort, und das zweite Lesen eines Stylesheets braucht weniger Speicher (gemessen das 1,4-Fache des Textes statt angenommen das 12-Fache). **Behoben** (09d07eb7), Test `symbole_und_farben_am_ort`
- [x] **K281** Radio: Sender mit HLS (`.m3u8`, zum Beispiel grosse Sendeanstalten) spielten nicht. **Behoben** (09d07eb7): Ein eigener Faden holt Liste und Stücke (MPEG-TS, AAC, MP3). Verschlüsselte Sender melden sich verständlich. Test `radio_per_touch` (10 s ohne Lücke, neue Stücke, verschlüsselt), `hls::tests`
- [x] **K282** PDF-Betrachter: keine Textsuche. **Neu** (09d07eb7): Ein Wort statt der Seitenzahl sucht, die Stelle ist gelb, nochmals OK zeigt die nächste. Eine Fingerbewegung nach dem OK brach die Suche in einem von zwei Läufen still ab; jetzt bricht nur noch ein Knopf ab. Tests `suche_im_text`, `pdf_per_touch`, Bild `pdf_suche`
- [x] **K283** Browser: Verlangt ein Server Name und Passwort (viele Router), kam nur seine Fehlerseite. **Behoben** (09d07eb7): Der Browser fragt danach und schickt beides auch für die Teile der Seite mit; es bleibt nur im Speicher. Test `anmelden_am_router` (zuerst falsch, dann richtig), Bild geprüft
- [x] **K284** Nach einem Update über WLAN blieben Doom und Quake unbemerkt in der alten Version. **Behoben** (09d07eb7): Jedes Abbild trägt seine Version, der App-Store zeigt „Neue Version verfügbar“ und lädt sie über die alte. Test `appstore`, Bild `k284_neue_version`; Kennung in allen sechs Abbildern nachgelesen
- [x] **K285** Guition: Das Abbild war 5 KB zu gross. **Behoben** (09d07eb7): IPv6 aus (nichts benutzt es, alle Verbindungen gehen über IPv4), 26 KB frei. Am Guition geprüft: WLAN verbunden nach 5,5 s
- [x] **K286** Browser, Runde 27 (12 neue Seiten): adac.de und zdf.de zeigten graue Kästen hinter allen Knöpfen. Beide Seiten setzen Knöpfe mit `all: unset` zurück, das kannte der Browser nicht. **Behoben** (09d07eb7); Test `knopf_ohne_aussehen`, beide Seiten nachgesehen
- [x] **K287** Browser: helsana.ch blieb auf den ersten 1 300 Punkten leer. `flex-direction: column-reverse` ohne feste Höhe rechnete NetSurf mit „unbekannt“, der Inhalt lag weit über der Seite; mit Innenabstand war er auch sonst verschoben. **Behoben** (09d07eb7); Test `umgekehrt_ohne_hoehe`
- [x] **K288** Browser: stern.de ohne ein einziges Foto (Speicher des Waveshare). Die Seite liess zum Entpacken nichts übrig. **Behoben** (09d07eb7): Ab vier `<picture>` bleiben 2 MB frei; gemessen 326 statt 453 KB HTML, dafür die Fotos. srf.ch unverändert ganz geladen
- [x] **K289** Browser: Fotos der Artikel fehlten auf adac.de (`height: 100%` hob `aspect-ratio` auf), Knopftext auf go.dev sass zu tief, bei nodejs.org lag ein harter grüner Fleck statt eines weichen Scheins hinter der Schrift. **Behoben** (09d07eb7); Tests `seitenverhaeltnis`, `umgekehrt_ohne_hoehe`
- [x] **K290** Browser, Runde 28 (12 neue Seiten): Titelbild auf zermatt.swiss fehlte. Das Baukasten-CSS „Tailwind“ schreibt die Verschiebung nach links und nach oben in zwei Klassen, bei uns verdrängte die zweite die erste. **Behoben** (09d07eb7): jede Richtung hat ihren eigenen Platz; Test `mittig_verschoben`
- [x] **K291** Browser: Seiten mit Next.js oder Nuxt nennen als Bild die grösste Fassung (3840 Punkte). Sie passte nicht in den Speicher und blieb leer. **Behoben** (09d07eb7): Steht sie in `srcset`, kommt die kleinste ab 640 Punkten; Test `bilder_ohne_src`, zermatt.swiss lädt dafür 70 statt 578 KB
- [x] **K292** Browser: postfinance.ch und css.ch zeigten statt des Titels eine leere Fläche. Ohne JavaScript nahm niemand den Platzhalter weg. **Behoben** (09d07eb7); Test `platzhalter_ohne_js`, beide Seiten nachgesehen
- [x] **K293** Browser: `z-index` zählte in Rastern und Zeilen nur mit `position`, die Kacheln der Mobiliar lagen verkehrt übereinander. **Behoben** (09d07eb7); Test `ebenen`
- [x] **K294** Browser, Runde 29 (24 neue Seiten): ndr.de mit offenem Menü über der halben Seite. Die verbreitete Rücksetzung `*:where(:not(…)) { all: unset }` wog bei uns mehr als die Regeln der Seite. **Behoben** (09d07eb7): Sie wiegt nichts mehr; Test `ruecksetzung_fuer_alles`
- [x] **K295** Browser: swr.de stand um eine halbe Breite nach rechts verschoben (`translateX(calc(-50% - 16px))`). **Behoben** (09d07eb7); Test `mittig_verschoben`
- [x] **K296** Browser: victorinox.com blieb weiss, weil die ganze Seite bis zu einem Skript `invisible` ist. **Behoben** (09d07eb7); Test `platzhalter_ohne_js`. Grenzen: lindt.ch (2 MB Stylesheets) ohne Aussehen, valiant.ch und Seiten mit Roboterprüfung verlangen JavaScript
- [x] **K297** Browser, Runde 30 (9 neue Seiten): focus.de mit offenem Menü über der Seite (`height:calc(100vh - 50px); transform:translate(-100%)` in einem festen Kopf). **Behoben** (09d07eb7); Test `menue_neben_dem_schirm`
- [x] **K298** Browser, Runde 31 (12 Seiten, neun davon auch nach unten gerollt: focus, heise, tcs, ksgr, bag.admin, basel, chip, mdr, br, tagblatt, helvetia, golfsuisse): **kein neuer Fund**. Grenzen: helvetia.com (1,5 MB Stylesheets) ohne Aussehen, br.de zu gross (Text ohne Bilder, mit Hinweis), heise ohne Fotos; golfsuisse.ch war nicht erreichbar
- [x] **K299** Letzte Runde durch System und Programme: 63 Systemansichten dunkel in Waveshare-Grösse auf Deutsch, 72 Ansichten hell in Guition-Grösse auf Englisch (jede Einstellungsseite oben und unten, alle WLAN-, Update- und Speicherzustände, Sperre, PIN, Always-on, Tastatur), 22 Programme in Glas dunkel und KolibriOS mit einem Bedienschritt: **kein neuer Fund**. Damit ist die letzte Suchrunde sauber
- [x] **K300** SD-Karte: Eine beschädigte Karte mit einer Dateitabelle, die grösser ist als die Karte selbst, wurde angenommen; Schreiben hätte sie weiter zerstört. **Behoben** (09d07eb7): wird abgelehnt wie eine unlesbare Karte (`sdkarte.c`). Nur gebaut, am Board fehlt eine Karte zum Prüfen
- [x] **K301** Tests: Der 64-Bit-Lauf des Browsers brach seit `stylesheets_ohne_text` nach drei Vierteln ab (lief im selben Prozess wie andere und erwartete knappen Speicher). **Behoben** (09d07eb7); `notizen` wartet jetzt auf den endgültigen Dateinamen statt auf irgendeine Datei mit dem Text

### Rückmeldung des Nutzers vom 27.12. abends

Note „8 oder 7,5 von 10“, „viel besser als davor“. Gestört haben:

- [x] **K302** Beim Rollen in Personalisieren, Dateien und App-Store sah man unten Zeilen erst entstehen. Ursachen: Der Puffer zum Rollen wurde erst beim Berühren angelegt (Waveshare 65 bis 250 ms) und hatte wenig Reserve; kleine Bilder wurden erst geladen, wenn ihre Zeile zu sehen war. Jetzt zeichnet das Programm den Puffer schon, wenn die Seite ruht, und Vorschaubilder werden zehn Zeilen im Voraus geladen (Galerie vier Reihen). Nachweis am PC (`rollen_vorrat`, 166 Bilder beim schnellen Wischen): Bilder mit fehlenden Zeilen Personalisieren 50 → 0, Dateien 37 → 0, App-Store 26 → 0. Am Waveshare half das zuerst nur bei Dateien und App-Store: Vorgezeichnete Tastatur und das Bild des Startmenüs zerteilten den freien Speicher (3,1 MB frei, am Stück 1,3). Jetzt hat die Seite vorne Vorrang, beides weicht einmal je Berührung und entsteht später neu; das Bild des Startmenüs wartet, bis die Seite bereit ist. Kacheln der Einstellungen rücken vor einem Programmstart beiseite (sie nahmen dem Browser 3 MB, `speicher_waveshare` war rot, jetzt 2 von 2 grün mit 10,9 MB). Am Gerät, Bilder mit fehlenden Zeilen beim ersten Wisch vorher → nachher: Waveshare Personalisieren 140 von 174 → 0 von 183, Dateien 17 → 0, App-Store 59 → 0, dabei 0 ausgelassene Bilder und Reaktion nach höchstens 2 Bildwechseln; Guition 5, 5 und 12 → 0
- [x] **K303** Beim ersten Öffnen von 20min.ch nach sbb.ch startete das ganze Gerät neu („Browser closed unexpectedly“). Beim zweiten Mal ging es. Ursache (gefunden mit absichtlich scheiternden Speicheranfragen am PC): War der Speicher beim Laden einer Seite kurz voll, gab der Browser an mehreren Stellen etwas frei, das noch gebraucht wurde, und schrieb danach in fremden Speicher. Zehn Stellen behoben; ausserdem beendet ein solcher Fehler jetzt nur noch den Browser, nicht das Gerät. Nachweis am PC (75 Seitenfolgen je Runde): vorher 13 Abstürze; danach mit strenger Speicherprüfung 108 Läufe über sechs Seiten und 225 schnelle Seitenfolgen, 0 Abstürze. Neuer Test `voller_speicher`. Am Gerät: sbb.ch und 20min.ch im Wechsel in die Adresszeile getippt (Guition acht-, Waveshare sechsmal), 0 Abstürze, die Seite kam jedes Mal
- [x] **K304** Beim Zurück auf den Desktop fehlten die Widgets rund zwei Sekunden. Ursache: Der Desktop löschte erst alles und malte dann; dauert das über 400 ms, zeigt das System das halbe Bild. Jetzt malt jedes Teil seinen Hintergrund selbst. Nachweis am PC (`desktop_bleibt_stehen`): vorher 2419 ms ohne Teile (259.070 Bildpunkte), nachher nie. Am Gerät: Bilder direkt nach dem Schliessen des Browsers zeigen alle Widgets
- [x] **K305** „This page is empty, or it needs a bigger browser“ versteht niemand. Neu: „Diese Website zeigt hier nichts an. Versuche es am Handy oder Computer.“ Nachweis: Test `meldungsleiste_leere_seite` und Bilder in beiden Massstäben (1280×720 und 800×480), die Meldung passt in eine Zeile
- [x] **K306** Tippte man beim Rollen auf einen Knopf, konnten der Tipp und das Zeichnen der Liste aufeinander warten, und das Programm stand (Meshtastic; gefunden bei K302). Ursache: Das System meldete die Maus immer wieder neu, bevor der Knopf dran war. Nachweis: `rollen_5` (Meshtastic) dreimal rot, nach der Behebung grün
- [x] **K307** Konsole: Umlaute in Textdateien standen als Kästchen. Jetzt liest die Konsole UTF-8. Nachweis: Test `umlaute_aus_textdateien`
- [x] **K308** Taskleiste: Das Menü eines Programms blieb offen, wenn das Programm endete. Jetzt schliesst es mit dem Programm. Nachweis: Test `taskleiste_eintraege`
- [x] **K309** Im 30-Minuten-Stresstest wurde der schnelle interne Speicher langsam weniger (Waveshare 99 → 94 KB, 0,34 KB je Runde mit rund 40 Programmstarts). Zwei Ursachen, gefunden mit Vergleichen aller Speicherblöcke auf beiden Boards und einer Fassung, die sich zu jeder Sperre merkt, wer sie anlegt: 1. Die JavaScript-Engine legte bei jedem Start des Browsers eine Sperre an, die niemand freigab (rund 100 Byte); der Browser braucht sie nicht. 2. Beim Umrechnen von Kommazahlen legt die C-Bibliothek je Programm kleine Tabellen an und gibt sie am Ende nicht frei (100 bis 150 Byte); das macht jetzt `faden_ende.c`. **Nachweis (28.12., Endstand, 30 Minuten Stresstest auf beiden Geräten zugleich):** Waveshare 99 → 98 KB, Guition 166 → 166 KB, Verlust je Runde 0 KB (vorher Waveshare 99 → 94 KB in 22 Minuten).
- [x] **K310** Browser: Hält man ein Wort länger, ist es jetzt markiert und kopiert, wie in Notizen. Vorher geschah nichts, und Markieren ging nur mit kurzem Halten und Ziehen. Markiertes ist blau statt schwarz. Nachweis am PC: Tests `wort_halten` (vorher rot), `text_kopieren`. **Am Gerät (Guition, 28.12.):** „domain“ gehalten → blau markiert, Meldung „Text copied“.
- [x] **K311** Stresstest vom 28.12. am Waveshare, nach 24 Minuten: Der Umrechner endete mit „Speicher voll“. Der PDF-Betrachter sollte enden, las aber noch von der SD-Karte, und sein Speicher war deshalb noch belegt. Ein neues Fenster wartet jetzt bis zu einer Sekunde, wenn ein anderes Programm gerade endet, statt aufzugeben. Test `platz_abwarten` (vorher rot). **Am Gerät:** Stresstest wiederholt, 30 Minuten auf beiden Boards, kein Programm endete mit „Speicher voll“.
- [x] **K312** Danach rechnete das Waveshare die Fensterschatten bei jedem Bild neu (4 ms, 776 statt 318 ausgelassene Bilder im Stresstest), bis zum Neustart. Ursache: Fertige Schatten standen in einer Liste mit zwölf Plätzen, und war sie voll, kam nie mehr einer dazu. Das trifft jeden, der zwischen Hell und Dunkel wechselt oder viele Fenster verschiebt. Jetzt weicht der am längsten unbenutzte. Test `schattentafel_nie_voll` (vorher rot). **Am Gerät (Waveshare):** Schatten im letzten Drittel des Stresstests 1,93 → 0,16 ms je Bild, ausgelassene Bilder 776 → 327 von rund 46 800.
- [x] **K313** Konsole: „ü“ von der Bildschirmtastatur kam nicht an, `touch Prüfung.txt` legte „Prfung.txt“ an, und `ls` zeigte Umlaute als Fragezeichen (Foto vom Guition, 28.12.). Jetzt gehen Umlaute, Akzente und € beim Tippen, Löschen und mit den Pfeilen, und Dateinamen damit in allen Befehlen. Test `shell_dateien` (vorher rot). **Am Gerät (Guition):** Foto mit `touch Prüfung.txt`, `ls` und `rm`, Prüfsummen öffnet die Datei.
- [x] **K314** Browser: Am kopierten Wort hing ein Leerzeichen, wenn seine Zeile umbrochen war (Guition, 28.12.: 7 statt 6 Zeichen). Test `wort_halten`. **Am Gerät (Guition):** Log „kopiert (6 Zeichen): domain“.
- [x] **K315** Konsole: `echo` ohne eigene Umleitung las eine Variable, die nie einen Wert bekam. Am PC ging das gut, auf dem Gerät endete die Konsole (Guition, 28.12., `echo Hallo > Prüfung.txt` und `echo` ohne Text). Der Bau für den PC bricht jetzt ab, wenn ein Konsolenbefehl so etwas tut (vorher rot mit zwei Stellen); dieselbe Suche über Browser, Doom und Quake fand keine weitere eindeutige Stelle. `kill abc` meldet jetzt immer einen Fehler. Test `shell_dateien`. **Am Guition (28.12.):** dieselben Befehle und 36 weitere eingetippt, auch mit falschen Angaben: 0 Abstürze (vorher einer).
- [x] **K316** Dritter Stresstest (28.12.): Am Waveshare endete der Umrechner nach 26 Minuten noch einmal mit „Speicher voll“, obwohl gleich danach 10 MB am Stück frei waren. K311 hatte eine Lücke: Ein beendetes Programm verschwindet aus der Liste, sein Speicher wird aber erst eine Runde später frei. Genau dazwischen fand das neue Fenster weder Platz noch jemanden, auf den es warten könnte. Jetzt zählt ein Programm mit, bis sein Speicher wirklich frei ist, und gefragt wird vor dem Versuch. Test `platz_abwarten` spielt 150 Zeitpunkte durch (vorher spätestens beim achten rot). **Am Gerät (28.12., Endstand):** 30 Minuten Stresstest, Waveshare 47.122 Bilder, Guition 37.747, 0 Abstürze, kein Programm endete mit „Speicher voll“.
- [x] **K317** Einstellungen: Tippte man gleich nach einem Wisch über eine kurze Seite auf die Leiste links, traf der Tipp manchmal einen anderen Eintrag. Das Programm fragte, wo der Finger jetzt ist, statt wo gewischt wurde, und rollte so die Leiste. Der Kern merkt sich nun den Ort des Wischs; auch Notizen und Uhr nutzen ihn. Test `doppeltipp` (vorher in 10 von 25 Versuchen falsch, jetzt in keinem). **Am Guition (28.12.):** viermal gewischt und 30 bis 130 ms später getippt, viermal öffnete sich „Ton“ (Fotos).
- [x] **K318** Absturz des ganzen Geräts, wenn ein Programm gleich nach dem Start ins Netz will (gefunden am 28.12. mit der Bedienung über WLAN): Der IP-Stapel startete erst mit dem Funkteil, rund eine Sekunde nach dem Desktop, und ohne Antwort des Funkteils gar nicht. lwIP bricht dann mit `abort()` ab. Änderung: Er startet vor allen Programmen. Nachweis 28.12.: vorher 1–2 Neustarts je Einschalten, jetzt keiner; das Programm läuft 13–15 ms nach dem Desktop, WLAN kommt nach 5,5 und 6,4 s dazu.
- [x] **K319** Die Absturzmeldung nannte die Einrichtung „ersteinrichtung“. Jetzt „Setup“ und „Einrichtung“. Nachweis: Test `startfehler_nennt_grund_und_rat`.
- [x] **K320** Waveshare: Neben der offenen Fernbedienung startete der Browser erst nach 4,4 s oder gar nicht („zu wenig Speicher“). Um Platz zu schaffen, packt der Start das Bild des Schreibtischs (0,2 s Rechenzeit) und braucht dann kurz die Fenster. Die hielt die Fernbedienung beim Lesen des Bildschirms fast ohne Pause, der Start gab nach 40 Versuchen auf und packte von vorn. Jetzt liest sie nicht, solange ein Programm startet. Dazu nennt die Meldung „zu wenig Speicher“ auch Programme ohne Symbol mit ihrem richtigen Namen. Nachweis 28.12. am Waveshare: Browser neben der Fernbedienung nach rund 0,8 s mit 7,2 MB offen; Test `fernbedienung` (ohne die Änderung rot).
- [x] **K321** Waveshare: Neben dem Browser und der offenen Fernbedienung stürzte das Startmenü ab („Programmspeicher voll“). Gleiche Ursache wie K320: Das gepackte Bild wurde verworfen, weil die Fernbedienung die Fenster hielt, und war ein Bild gerade besetzt, gab die Suche nach Platz sofort auf. Jetzt lässt jeder, der den Bildschirm nur mitliest, den Vortritt, und die Suche wartet bis 200 ms auf ein besetztes Bild. Test `ablegen_zugleich`: vorher 9 von 10 Versuchen vergeblich, jetzt keiner.
- [x] **K322** Guition: Gleich nach dem Schliessen des Browsers meldete „Malen“ „zu wenig Speicher“ (gefunden im Stresstest mit der ausgelieferten Version). Der Browser sichert nach dem Schliessen 2,3 bis 4,1 s lang Verlauf und Cookies und hält so lange bis 11 MB; ein Start wartete nur 1 s. Jetzt gilt er ab dem Schliessen als endend, und ein Start wartet so lange, bis Platz ist. Test `ende_abwarten`. Der volle Testlauf fand danach einen Fehler in dieser Behebung selbst: Ein Browser, der noch sicherte, galt schon als beendet, und ein Neustart wartete nicht auf ihn (Test `neustart`). Er gilt jetzt bis zum Schluss als laufend. Und in einem von drei Läufen gab der Start doch auf: Der Browser war gerade fort, sein Platz aber erst eine Runde später frei. Der Start fragt jetzt vor dem Versuch, ob gleich etwas frei wird, und zählt auch diese Runde mit (`ende_abwarten` 12 von 12 Läufen grün, vorher 2 von 3).
- [x] **K323** Waveshare: Neben dem offenen PDF-Betrachter liessen sich die Einstellungen nicht öffnen, und das Startmenü stürzte ab. Er hielt bei offener Dateiauswahl 5,6 MB und benutzte 0,2, und das System durfte nichts davon nehmen, weil er auf seinen eigenen Dialog wartete. Jetzt gibt ein Programm Platz ab, solange es auf einen Dialog wartet. Test `pdf_gibt_ab`: vorher behält er alles, jetzt gibt er ab.
- [x] **K324** Waveshare: Beim Wischen im Kalender kam der neue Monat 3 bis 4 statt 2 Bildwechsel nach dem Finger, und die Seite hing nie an ihm (17 von 49 Berührungen zu spät). Ursache: Startmenü, Übersicht und Tastatur liegen vorgezeichnet im Speicher; frei waren 4 MB, am Stück aber nur 1,5, und das zweite Bild des Fensters braucht 1,7. Jetzt rückt das System die vorgezeichneten Bilder in Ruhe zusammen; reicht es trotzdem nicht, weichen sie unter dem Finger, wie beim Rollen. Dazu sucht der Kalender gleich nach dem Zeichnen, was auf der Seite liegt, und ein Wisch nach oben oder unten bewegt sie sofort wie die Pfeile. Tests `platz_fuer_vorn` (ohne die Behebung 0 von 4 Wischen am Finger) und `blaettern`.
- [x] **K325** Waveshare: Über drei offenen Programmen (Uhr, Wetter, Notizen) rollten Einstellungen, Dateien und Taskmanager mit nur 14 Bildern in 1,3 s, 5 bis 7 Bildwechsel nach dem Finger. Für die Rollfläche (1,8 MB) war kein Platz, während zwei ganz verdeckte Fenster je 1,5 MB hielten. Jetzt packt das System in Ruhe die Bilder verdeckter Fenster (das zweite von vorn bleibt), und das Programm vorn versucht es danach gleich wieder statt erst nach 2 s. Fehlte nur das Glas unter der Rollfläche (Einstellungen, 903 KB: 51 von 100 Bildern fielen aus), legt es sie mit Glas neu an, sobald sie steht (Waveshare danach: 0 von 96). Auch Symbole rücken jetzt zusammen; sie lagen verstreut und zerteilten den freien Platz. Reicht alles nicht, weicht zuletzt auch das zweite Fenster. Test `platz_fuer_vorn` (ohne die Behebung bei keinem der drei eine Rollfläche).
- [x] **K326** Waveshare: Neben drei offenen Programmen fielen beim Umblättern im Kalender 17 von 200 Bildern aus. Das fertige Glas des ganzen Schirms (1,8 MB) hatte keinen Platz, und unter der wandernden Seite entstand es in jedem Bild neu (20 statt 12 ms). Jetzt hebt das System das Glas unter der Seite allein auf (0,9 MB); es rechnete es beim Suchen des Inhalts ohnehin schon. Vorgezeichnetes weicht dafür schon, wenn der Finger aufsetzt, auch die Bildschirmtastatur. Das Glas nahm dabei zuerst oft genau die Lücke, die das zweite Fensterbild braucht, und wurde dann verworfen, obwohl für beide Platz war; jetzt bleibt die Lücke fürs Bild so lange besetzt. Test `platz_fuer_vorn`, erweitert um App-Store und Kalender über drei Programmen.
- [x] **K327** Waveshare: Nach einem Wechsel des Hintergrunds bekam der Browser je nach Ablauf 9,3 statt 10,6 MB. Zuerst hielt ich das weichgezeichnete Hintergrundbild für den Grund; das war falsch (es ist 42 KB gross, im Weg lag ein Block von 39 KB). Es war die Glaskachel der App-Symbole, die immer bleibt: Beim Wechsel rückte sie in die eben frei gewordene Lücke ganz oben, und das neue Hintergrundbild passte dort nicht mehr hin. Jetzt rücken zuerst die grossen Bilder und erst danach die kleinen, und die Kachel zieht in den Speicher des Systems. Test `speicher_waveshare` (vorher 2 von 3 Läufen rot). In einem von 19 Läufen danach bekam er nochmals nur 8,1 statt 9,3 MB: Ein Bild von 1,8 MB lag gleich unter einer Lücke von 1,1 MB und kam nicht hinein. Es weicht jetzt kurz nach unten und rückt dann ganz hinauf (Test `hinauf_ueber_einen_umweg`).
- [x] **K328** Waveshare: Mit K326 hing die Kalenderseite neben drei Programmen gar nicht mehr am Finger (12 statt 110 Bilder, je Wisch 1 bis 2 Berührungen zu spät), obwohl 5,8 MB frei waren. Das grösste Stück war genau ein Fensterbild gross, und die Prüfung verlangte mehr als das statt mindestens so viel (`system_platz_fuer`). Der Fehler war älter und zeigte sich nur bei dieser Aufteilung. Test `platz_genau` (vorher rot).
- [x] **K329** Waveshare: Neben drei offenen Programmen liessen App-Store (3 bis 9 je Wisch) und Kalender (0 bis 8) von Messung zu Messung verschieden viele Bilder aus. Zwei Ursachen: Ein Wisch zählte nicht als Berührung; das System hielt das Gerät mitten im Blättern für unbenutzt und zeichnete Startmenü und Tastatur in den Platz, den die Seite brauchte. Und fehlte dem Glas unter der Rollfläche der eigene Platz, lag es versetzt unter ihr, was 3 ms je Bild kostet, galt aber als fertig. Jetzt zählt jeder Finger, Vorgezeichnetes lässt dem Fenster vorn seinen Platz, und versetztes Glas gilt als fehlend. Dazu nimmt die Rollfläche nur so viel, dass ihr Glas daneben passt, eine Seite, der es beim Öffnen fehlte, holt es in Ruhe nach, und aufgeräumt wird erst, wenn nichts mehr gleitet. Test `platz_fuer_vorn`.
- [x] **K330** Lag das vorgezeichnete Startmenü mitten im freien Speicher, hörte das System zu früh auf, Platz zu machen: 1860 KB am Stück genügen für ein Fensterbild, der Rollpuffer von Dateien, Taskmanager und App-Store braucht 2052 bis 2300. Sie rollten dann ohne ihn (3 von 58 Läufen am ausgelasteten PC). Jetzt zählt, was dem Rollpuffer fehlt, und zuerst weicht das Startmenü. Test `platz_fuer_vorn` stellt den Fall jedes Mal nach (vorher 0 von 3 Läufen grün, jetzt 4 von 4).
- [x] **K331** Waveshare: Im Kalender fiel je Wisch noch etwa ein Bild aus, immer während der neue Monat weich erscheint. Gemessen: Diese acht Bilder brauchten 15,6 bis 16,6 ms, erlaubt sind 15,1, alle anderen rund 13. Eine halb erschienene Seite wurde Punkt für Punkt gemischt; jetzt nimmt sie den schnellen Weg mit Vektorbefehlen wie eine fertige.
- [x] **K332** Waveshare: In einem von elf Testläufen bekam der Browser neben drei Programmen 8,1 statt 9,3 MB. Ein gemerktes Stück Fensterrahmen (59 KB) lag zwischen einem Fensterbild und dem freien Platz darüber; das Aufräumen vor einem Start sieht jeden Block einzeln an und fand dort nichts zu holen. „Notizen“ startete deshalb unter dem Bild und teilte den Pool. Jetzt rücken die gemerkten Stücke zuerst nach unten (`glas::stuecke_hinab`). Nachweis: Der Test `speicher_waveshare` stellt die Lage gezielt her, ohne die Behebung 2 von 2 Mal 8068 KB, mit ihr 2 von 2 Mal 9348 KB.
- [x] **K333** Zwei Tests bestanden im ganzen Lauf erst beim zweiten Mal: `ersteinrichtung_kreuz` suchte den Schliessknopf, bevor er gezeichnet war, und in Doom stellte ein Test die Musik leiser, während ein anderer sie mass. Beide warten jetzt aufeinander. Dazu `speicher_waveshare` (1 von 6 Mal unter Last): Ein Block war schon im Pool, aber noch nicht mitgezählt, der nachgebildete freie Heap wirkte kurz um ein ganzes Bild grösser. Nur am PC; das Gerät fragt seinen Heap direkt. Nachweis: Mit 3 ms Pause an dieser Stelle 3 von 3 Mal rot (nur 5764 KB für den Browser), mit richtiger Zählung und derselben Pause 3 von 3 ganz grün (9348 KB). Und `dateimanager_blaettern` (1 von 13 Mal): Teilbild und Vollbild stammten aus zwei Augenblicken, und `sys::foto` vergass, was dazwischen gezeichnet wurde. Mit 40 ms Pause 2 von 3 Mal rot, jetzt mit derselben Pause 6 von 6 grün, 43 Bildvergleiche je Lauf. Dazu `verdecktes_haelt_nichts_auf` (29.12.): Sprang während des Tests die Minute um, zeichnete der Schreibtisch seine Uhr, und der Test hielt das für einen Fehler. Nachgestellt mit Start kurz vor dem Minutenwechsel (2 von 4 rot), berichtigt 4 von 4 grün. Und `rollen_5` (29.12.): Unter Last war das Vergleichsbild in 2 von 24 Läufen ein halb gemaltes Fenster. Das Display wartet, bis ein Fenster fertig ist, das Prüffoto tat es nicht; jetzt wartet es auch.
- [x] **K334** Waveshare: Beim schnellen Zurückwischen im App-Store über drei Programmen sind 2 von 11 Berührungen erst nach drei Bildern zu sehen. Drei Wege gemessen: ganzer Inhalt ohne fertiges Glas (2 zu spät, bis 20,2 ms je Bild), zwei Drittel mit Glas (2 zu spät, bis 17,1 ms), in Ruhe umräumen für den ganzen Inhalt (1 bis 3 zu spät, auch vorwärts gebremst, zurückgenommen). Mehr Zeilen hinter dem Finger zu halten hiesse weniger voraus. Bleibt so, eingetragen in SCHWAECHEN.md unter „Grenze der Hardware“.
- [x] **K335** Waveshare: Aus dem offenen Startmenü startete der Browser neben Fernbedienung, Dateien und Uhr nicht („zu wenig Speicher“), ebenso einmal der Bildbetrachter (Stresstest mit der ausgelieferten Version, 28.12.). Das Menü hielt beim Start noch sein Bild und seinen weichgezeichneten Hintergrund, zusammen 2,7 MB; frei waren 6,7 MB, der Browser braucht 7,3. Jetzt gibt es den Hintergrund vor dem Start her, und reicht das nicht, schliesst es zuerst und der Start läuft noch einmal. Die Tests hatten Programme bisher nie aus dem offenen Menü gestartet; `speicher_waveshare` tut es jetzt: vorher Start verweigert, jetzt läuft der Browser mit 6,8 MB. Am Gerät reichte das noch nicht: 8,8 MB waren frei, aber die Liste aller Fenster (24 KB) war beim Wachsen mitten in den Programmspeicher geraten und blieb dort liegen. Auch sie weicht jetzt; der Test legt sie genau dorthin.
- [x] **K336** Waveshare: Mit offener Fernbedienung stand die Anzeige beim Öffnen von Programmen einzeln bis zu 449 ms still. Die Fernbedienung wartete beim Lesen des Bildschirms auf ein Programm, das gerade zeichnete, und hielt so lange alle Fenster gesperrt. Jetzt wartet sie nicht mehr, sondern liest beim nächsten Mal. Test `streifen` (vorher rot: Lesen wartete über 5 s, jetzt gar nicht).
- [x] **K337** Waveshare: Zeichnete beim Start des Browsers gerade ein anderes Fenster, bekam er 7,3 statt 9,3 MB (nachgestellt mit einem Bild, das 0,5 s besetzt ist; im Testlauf 1 von 8 Mal). Der Start wartete höchstens 0,2 s darauf, ein grosses Fenster zeichnet am Waveshare aber 0,23 s. Jetzt wartet er bis 0,5 s, und nur, wenn wirklich eines besetzt ist. `speicher_waveshare` prüft den Fall (vorher rot).
- [x] **K338** Waveshare: Neben drei offenen Programmen stürzte der App-Store beim Öffnen ab und riss das System mit (1 von 4 Messläufen, 28.12.). Für die rollende Liste legt das System einen Zwischenspeicher bereit und dazu einen Streifen von 302 KB, in den das Programm zeichnet. Für den Zwischenspeicher prüfte es den Platz, für den Streifen nicht. Jetzt gibt es den Zwischenspeicher nur zusammen mit dem Streifen; fehlt der Platz, rollt das Programm selbst. Dieselbe Lücke beim Hintergrundbild der KolibriOS-Programme ist auch zu. Test `ring_im_programm` (vorher rot).
- [x] **K339** Waveshare: Aus dem Startmenü startete der Browser neben Fernbedienung, Dateien und Uhr in 1 von 4 Versuchen immer noch nicht (28.12.). Ausgabe aller Blöcke beim Fehlstart: 7215 KB am Stück frei, für die Hälfte seines Speichers und sein Fenster braucht er 7324. Dazwischen liegt der Bereich des Startmenüs selbst (628 KB), denn es startet ihn und läuft dabei noch. Jetzt genügen ihm zuletzt drei Achtel statt der Hälfte; Startmenü und Suche schliessen vorher ihr Fenster, damit er nicht unnötig klein anfängt. Test `start_klein` mit den Zahlen vom Gerät: vorher „kein Speicher“, jetzt 4864 KB.
- [x] **K340** Waveshare: Tippte man neben mehreren offenen Programmen im Startmenü auf „Browser“, blieb das Menü 0,5 bis 1 s stehen, als käme der Tipp nicht an (gefunden beim Auswerten des Stresstests, 28.12.). Gemessen am Gerät: 150 ms Warten, 230 bis 290 ms Zwischenspeicher freigeben, und so lange hielt das Menü sein Fenster; reichte der Platz nicht, schloss es und alles begann von vorn. Jetzt schliesst es bei grossen Programmen sofort und blendet aus, während der Start räumt. Test `menue_weicht`: vorher stand das Menü noch da, wenn die Suche nach Speicher begann, jetzt nicht mehr.
- [x] **K341** Waveshare: Öffnete man das Startmenü gleich nach dem Schliessen des Browsers, kam es erst nach 1,3 bis 4,8 s (28.12.). Der Browser schrieb nach dem Schliessen noch Lesezeichen, Verlauf und Cookies in den Flash (dort 3 bis 4 s) und hielt so lange bis 7 MB fest; dem Menü fehlten 1,5 MB. Drei Zwischenlösungen halfen nur halb: die Seite vor dem Sichern hergeben, daneben früher räumen (`sys::fenster_setzen` räumt seither nach 60 ms, was sich ohne Verlust räumen lässt; Test `fenster_neben_ende`: 65 ms statt 3,02 s) und Speicher mitten aus dem Bereich zurückgeben (wieder ausgebaut). Jetzt gibt der Browser Verlauf und Cookies dem System (`kern::nachher`), das sie danach schreibt, und endet sofort; Lesezeichen schreibt er nur noch, wenn sie sich geändert haben. Auch nach dem Laden einer Seite steht er dafür nicht mehr still. Öffnet man ihn vorher wieder, liest er den neuen Stand. Vor Neustart, Spielen und Sicherung wird alles Wartende geschrieben. Test `browser_schliessen` (32 Bit, Flash mit 4 s je Datei): weg nach 0,07 s, aller Speicher frei, nach dem zweiten Schliessen stehen beide Seiten im Verlauf. Am Gerät mit der ausgelieferten Version, 8 Runden: Browser zu Ende nach 11 bis 342 ms statt 2,7 bis 7,5 s, Startmenü nach 0,7 bis 1,2 s statt bis 7,7 s ([Messung](../nachweise/v14/browser_waveshare.txt)).
- [x] **K342** Rollte im Browser die Seite nach einem Wisch noch aus, hielt ein Tipp auf das Kreuz oder die Werkzeugleiste sie nur an; der Browser blieb offen (Waveshare, 28.12.: 6 von 6 Mal). Betroffen sind Fenster, die selbst rollen, am Waveshare also der Browser neben mehreren Programmen. Jetzt hält ein Finger nur auf dem Inhalt an, daneben gilt der Tipp. Test `gesten::tipp_neben_dem_rollenden_inhalt_gilt`. Am Gerät geht der Browser beim ersten Tipp auf das Kreuz zu, während die Seite noch rollt: 8 von 8 Runden (vorher 0 von 6).
- [x] **K343** Fernbedienung: Ein Tipp aus dem Browser des PCs wurde am Waveshare in 2 von 6 Runden zu langem Drücken; statt des Browsers ging das Kontextmenü auf (28.12., beim Nachmessen von K341). Das Gerät las die Eingaben nur einmal je Bild, und ein Bild dauert dort 0,45 s, unter Last länger als die 0,6 s für langes Drücken. Jetzt liest es sie auch zwischen den Streifen eines Bilds. Test `fern`: längster Tipp bei einem Bild von 0,45 s. Am Gerät in 8 Runden und 10 Einzelstarts kein Tipp mehr als langes Drücken.
- [x] **K344** Waveshare: Neben Dateien und Uhr startete der Browser aus dem Startmenü in 1 von 14 Versuchen nicht („zu wenig Speicher“, 28.12.). Der Start packt dafür die Bilder der anderen Fenster; ist eines besetzt, wartete er höchstens 0,5 s und gab dann auf. Der Fehlstart dauerte genau so viel länger als die guten (0,9 statt 0,5 s). Jetzt hat er vor dem Aufgeben noch einmal so viel Geduld und packt das Bild, sobald es frei ist. Test `start_besetzt` (Bild 0,9 s besetzt): vorher „kein Speicher“ nach 0,7 s, jetzt startet er nach 0,9 s. Beim Suchen am Gerät (24 weitere Starts, alle gelungen) fiel eine zweite Ursache auf: Einmal bekam er nur 4352 KB, weil der Bereich von „Uhr“ mitten im freien Platz lag und ihn in 3,1 und 4,8 MB teilte. War beim Öffnen oben kein Platz, legte sich ein kleines Programm unter irgendein Bild; das weicht später, der Bereich bleibt. Eine erste Lösung (neben ein anderes Programm legen) machte es schlechter: 4 von 8 Starts scheiterten; zurückgenommen. Jetzt macht `ablegen::oben_platz` vor dem Start oben Platz: Es schiebt oder packt die Bilder, die dort liegen. Tests `oben_platz` (fast voller Speicher, darin ein kleines Programm) und `bereichspool::mehrere_bilder_im_weg` mit der Karte vom Gerät, beide vorher rot. Am Gerät mit der ausgelieferten Version: 18 von 18 Starts gelungen, mit 5,1 bis 6,4 MB ([Messung](../nachweise/v14/browser_waveshare.txt)).
- [x] **K345** Browser: Lud eine Seite ohne JavaScript neu, weil ihr der Speicher dafür nicht reichte, fehlte sie im Verlauf, und „Zurück“ übersprang sie (gefunden mit dem Test zu K341, 29.12.). Der zweite Versuch lief ohne den Vermerk für den Verlauf. Jetzt bekommt er ihn, wenn die Seite noch nicht darin steht. Test `browser_schliessen`: `/seite1` lädt absichtlich mit zu grossem Skript. Am Gerät derselbe Code; geprüft am PC mit dem echten Browser.
- [x] **K346** Waveshare: Der Bildschirm stand in 3 von 8 Messläufen einmal 0,2 bis 0,45 s still (29.12.: 14, 26 und 30 Bildwechsel nach der Berührung). Erst verdächtigte ich den Akkustand, der bei vollem Akku zwischen 99 und 100 % springt: 62 Wechsel, kein Aussetzer. Eine Mitschrift zeigte es: Neben der grossen Rollfläche der Einstellungen packt das System das Bild des verdeckten Schreibtischs (bis 0,3 s), und so lange galt jeder Bereich dahinter als besetzt, auch wo ein Fenster ihn ganz verdeckt. Zog man es danach, zeichnete sich der Schreibtisch mitten im Zug neu und hielt ihn 0,2 s auf. Jetzt wartet niemand auf ein Bild, von dem dort nichts zu sehen ist, und ein gepacktes Bild zeichnet sich erst nach dem Zug. Test `verdecktes_haelt_nichts_auf`. Am Waveshare mit der Endfassung: elf Messläufe (neun gewöhnliche, zwei mit Download), kein Stillstand mehr, beim Tippen höchstens 3 statt 30 Bildwechsel.
- [x] **K347** Fernbedienung: Im Stresstest mit der Endfassung wurde 1 von 795 Tipps am Waveshare noch zu langem Drücken (Kontextmenü statt „Info“; Guition 0 von 1300). K343 liest Eingaben zwischen den Streifen eines Bilds, verschickt wurde das ganze Bild aber in einem Zug, im Mittel 0,4 s, bei stockendem WLAN länger. Jetzt liest das Gerät auch beim Senden nach je 14 KB und solange es auf das WLAN wartet. Test `fern` mit gebremstem Senden. Vorher 2,0 s, jetzt 0,1 s. Am Waveshare im Stresstest mit der Endfassung 192 von 192 Programmen geöffnet, kein Tipp mehr als langes Drücken.
- [x] **K348** Guition: Im Stresstest blieb in 18 von 256 Fällen nach dem Tipp aufs Kreuz noch ein Fenster offen, einmal bis zum nächsten Programm (29.12.). Geprüft am Gerät mit Protokoll und 24 Fenstern: Das Gerät schloss jedes Fenster beim ersten Tipp, das Bild am PC war aber über eine halbe Sekunde alt, und das Prüfprogramm tippte dann an die alte Stelle. Dazu 160 Tipps auf den Startknopf: 159 kamen an, der eine fehlende lag unter 0,35 s nach dem vorigen und zählte mit Absicht als Doppeltipp (`nachgetippt` in `gesten.rs`, Test `doppeltipp`, K197: Wer doppelt tippt, soll das Menü nicht gleich wieder schliessen). Dazu passt der eine Fall im Stresstest: Dort blieb nach dem zweiten Tipp auf den Startknopf das Menü offen. Mit der Endfassung wiederholt: 40 Paare von Tipps, 39 gingen auf und zu. **Direkt belegt (29.12., Guition, Messversion meldet auch ignorierte Tipps):** 120 Paare mit 0,1 bis 0,8 s Abstand. 73 zweite Tipps ignoriert, alle 123 bis 337 ms nach dem ersten; 47 gegolten, alle 352 bis 761 ms danach; keiner fehlt. Über die Fernbedienung rücken zwei Tipps am Gerät zusammen (bei 0,45 s am PC lagen 7 von 12 unter 0,35 s), das erklärt den Fall mit 0,43 s. Der Code bleibt gleich. [Messung](../nachweise/v14/doppeltipp_guition.txt).
- [x] **K349** Browser: Ein Tipp kurz nach einem Wisch ging verloren, wenn die Seite ganz auf den Schirm passt, etwa auf der Startseite (gefunden in der letzten Suchrunde, 29.12.). Ursache: Der Browser meldet immer, dass seine Seite nach einem Wisch ausrollt. Bewegte sich nichts, lief das Ausrollen unsichtbar weiter, und der Finger hielt nur dieses an. Neu zählt der Kern die Wischschritte, auf die kein Bild folgt; nach 16 davon (gut 0,2 s) gilt der Tipp. Test `tipp_gilt_wenn_der_wisch_nichts_bewegt`. Guition vorher: 5 von 6 Tipps zwischen 0,2 und 1,6 s nach dem Wisch verloren; nachher kamen alle an. Mit der Endfassung auf beiden Geräten 8 von 8 Tipps nach einem Wisch und jedes Schliessen beim ersten Tipp; eine rollende Seite hält der Finger an, ohne einen Link zu öffnen. Bei der Prüfung blieb der Browser einmal offen, als hätte das Kreuz nicht gewirkt. Ursache war das Prüfskript, nicht das Gerät: Es tippte das Kreuz „ausser beim letzten Wert“, und dieser Wert (0,7 s) kam in der Liste zweimal vor. Im dritten Durchgang schickte es deshalb gar keinen Tipp. Nachgestellt: Das alte Skript scheitert am Guition zweimal hintereinander genau dort (7 von 8), das berichtigte nie; dazu 626 mitgezählte Tipps ohne Verlust.
- [x] **K350** Browser: Das Kreuz wirkte spät, während er eine Seite aufbaute (gefunden 29.12. beim Nachstellen von K349). Ursache: Der Browser holte den Tipp erst ab, wenn seine Arbeit fertig war. Neu sieht er auch mitten im Lesen, Umschreiben der Stile, Bauen, Anordnen und in Skripten nach. Guition, 23 Tipps auf das Kreuz während „Laden“ und „Vor“: vorher 8 über 0,1 s, längster 1,0 s; heute 0 über 0,1 s, längster 0,02 s. Endfassung am Waveshare, am PC im Bild gesehen: Mitte 1,70 statt 2,32 s, längster 2,18 statt 3,56 s, in Ruhe 1,71 bis 1,82 s (das ist die Übertragung). Test `browser_kreuz` (600 Absätze, Stile mit 1500 Regeln, 25 Durchgänge).
- [x] **K351** Browser: Fotos blieben beim Wischen bis 0,8 s leer. Die JPEG-Einheit lehnt Bilder ab, deren Breite mal Höhe nicht durch 8 teilbar ist, und wurde ohne Platz für zwei volle Kopien gar nicht gefragt; dann rechnete die Software. Neu bekommt sie aufgerundete Masse, schreibt zeilenweise in die Bitmap und braucht bei 4:2:0 den halben Platz (1,5 statt 3 Byte je Punkt; Lage der Farben am Guition gemessen, mittlere Abweichung zur Software 1,05 von 255; Chips ab v3.0 nehmen den alten Weg). Guition: 500×333 in 47 bis 98 statt 592 bis 730 ms, 250×333 in 40 statt 300 bis 470 ms. Test `jpeg_einheit_schreibt_gleich_in_die_bitmap`.
- [x] **K352** Progressive JPEG (kann die Einheit nicht) rechnete die Software mit allen Produkten der IDCT. Neu nur bis zur letzten Frequenz und mit gemeinsamen Summen: 250×306 am Guition in 53 bis 97 statt 301 bis 402 ms, gleiche Testbilder. Test `idct_wie_nach_formel`.
- [x] **K353** Browser: Vor jedem Bild fragte er nach dem grössten freien Block, und dafür verschmolzen alle kleinen freien Blöcke einzeln, nach einem Seitenwechsel über 1 s lang (für ein Bild mit 1×1 Punkt 1007 und 1146 ms). Neu geschieht das nur, wenn es ohne nicht reicht, und in einem Gang durch die Arena; dasselbe in Bildbetrachter, PDF, Einstellungen und Desktop. Guition: längste Lücke beim Seitenaufbau 0,27 statt 1,1 s; Wischen gleich nach „Vor“ 1 von 915 Bildern mit fehlenden Zeilen statt 23 von 832 (K351 bis K353 zusammen). Tests `neu_aufbauen_wie_einzeln`, `neu_aufbauen_laesst_kaputtes_stehen`, `passt_am_stueck_ohne_aufraeumen`.
- [x] **K354** Browser: Die erste Verbindung nach dem Einschalten scheiterte einmal, und die Meldung schob es auf Zertifikat oder Uhrzeit (gefunden 29.12. bei Standbildern am Guition). Ursache: lwIP zählt die eigene Anschlussnummer hoch und vergleicht erst danach mit dem Ende. Würfelt es beim Start genau das Ende (im Schnitt einer von 16.384 Starts), kommt die ungültige 0 heraus und danach 1, 2, 3 …; am laufenden Gerät trafen am PC wirklich die Nummern 2 und 3 ein. Neu liegt der Startwert immer darunter. Dazu lädt der Browser gleich noch einmal, wenn die Verbindung scheitert, die Prüfung danach aber durchkommt, und gibt nur noch dann dem Zertifikat die Schuld, wenn die Verschlüsselung scheiterte. Am Guition mit erzwungenem Fehler geprüft: Die erste Verbindung scheitert, der Browser versucht es gleich neu und zeigt Wikipedia. Endfassung: Der PC sieht die Nummern 64596 und 64597.
- [x] **K355** Platz: Mit K350 bis K354 war das Abbild des Guition 4,2 KB zu gross. Im Treiber seines Bildschirms (ST7701) steckte auch der Weg über RGB, den das Board nicht hat; ohne ihn fehlen 12,4 KB Code, der nie lief. **Endstand (29.12.):** Waveshare 6.220.688 von 6.225.920 Byte, Waveshare LCD-X 6.204.336, Guition 6.086.624 von 6.094.848.
- [x] **K356** Sehr grosse GIF, BMP und progressive JPEG zeigten nur „Bild zu gross für den freien Speicher“. Neu liest das Gerät auch BMP und GIF stückweise und verkleinert sie Zeile für Zeile; passen nicht alle Bilder einer Animation, kommen sie kleiner, sonst steht das erste. Ein progressives JPEG behält ab 1/8 nur noch einen Wert je Block (2 statt 10 Byte), darüber hinaus gibt es 1/16 und 1/32. **Nachweis (29.12., Guition):** progressives JPEG mit 48 MP (8000 × 6000) in 3,2 s, GIF mit 12 MP (4000 × 3000) in 2,6 bis 2,9 s, BMP mit 12 MP und RLE in 2,3 s, BMP mit 3 MP und 1 Bit in 1,4 s, Fotos vom Gerät angesehen; vorher jedes Mal „Bild zu gross“. Browser, Hintergrundbild, Bilderrahmen und Vorschaubilder nehmen denselben Weg. Tests: `bmp_zeilenweise`, `gif_zeilenweise`, `jpeg_sehr_klein`, `bildbetrachter_gross`. [Messung](../nachweise/v14/grosse_bilder_guition.txt).
- [x] **K358** Lange GIF-Animationen spielten nur so weit, wie ihre Einzelbilder in den Speicher passten (beim Prüfen von K356 gefunden). Jetzt rechnet der Betrachter jedes Einzelbild erst, wenn es dran ist, und hält nur eine Leinwand; kurze Animationen liegen wie bisher ganz im Speicher. Dabei auf Fotos vom Gerät gesehen: Dauerte das Zeichnen fast die ganze Zeit, standen Teile von zwei Einzelbildern zugleich da. Jetzt wird erst gerechnet, dann in einem Zug gezeigt, und nur der Teil, der sich ändert. **Nachweis (29.12., Guition, mit laufender Fernbedienung):** 480 × 270 mit 60 Bildern und 1000 × 600 mit 24 Bildern laufen ganz durch, je Bild 102 und 114 ms bei 100 ms Vorgabe; Entpacken 43 → 10 ms, Zeichnen 70 und 293 → 5 und 18 ms. 18 Fotos, jedes mit einem ganzen Bild. Ändert sich jedes Mal das ganze Bild (480 × 270, 50 ms Vorgabe), sind es ohne Fernbedienung 116 → 101 ms (194 mit): Animationen vergrössert ein eigener Weg, der alle drei Farben in einem Wort rechnet (`filter::vergroessern`, 67 → 47 ms, höchstens zwei Farbstufen neben dem genauen). Mehr geht nicht: Entpacken (31 ms) und Vergrössern sind reine Rechenzeit eines Kerns. Tests: Ein Quadrat wandert durch 39 Bilder und muss auf jedem Foto ganz und nur einmal da sein; `schnell_vergroessert_wie_genau`.
- [x] **K359** Fernbedienung: Rollte der Browser am Waveshare, stand das Bild am PC über eine Sekunde still und mischte zwei Stellen der Seite (Gegenprobe `standbild` am 29.12.; am Gerät selbst rollte die Seite weiter). Ursache: Sie liest den Bildschirm in Streifen und fing nach jeder Unterbrechung wieder oben an, solange ein Programm dauernd zeichnete, kam sie nie bis zur Seite. Jetzt geht es beim unterbrochenen Streifen weiter. Test `fern`: vorher über 10 s ohne neues Bild, nachher höchstens 0,98 s. Am Gerät (29.12., je 12 Bildpaare nach drei schnellen Wischen auf Wikipedia, 2 s auseinander): Waveshare 10 gleich und unvermischt, die anderen 2 fielen in das Laden der Seite; Guition 12 gleich.
- [x] **K360** Fernbedienung: Ein Wisch vom PC aus startete am Waveshare ein Spiel (Stresstest `st17`: Er begann im App Store auf der Zeile „Cube World“, dann stockte das WLAN). Ursache: Das Gerät mass die Zeit bis zum langen Drücken nach dem Eintreffen der Nachrichten. Blieben sie nach dem Aufsetzen 0,6 s aus, galt das als langes Drücken, und das löst Knöpfe aus; riss die Verbindung ganz ab, galt es als Tipp. Jetzt schickt der Browser mit, wie lange der Finger liegt, und bei einem Abriss verfällt die Berührung. Test `fern` mit Gegenprobe: alter Code „aus dem Wisch wurde ein Druck auf den Startknopf“, neuer nicht; Tipp, Rechtsklick und Ziehen im echten Browser am PC geprüft. Stresstest `st18` mit der Endfassung auf beiden zugleich: Waveshare 35 min, 192 Programme, 945 Tipps, 478 Züge; Guition 35 min, 256 Programme, 1295 Tipps, 638 Züge; kein Absturz, kein ungewollt gestartetes Programm, obwohl das WLAN am Waveshare wieder stockte (`docs/nachweise/v14/stress_ausgeliefert.txt`).
- [x] **K361** Escape schloss den Dateidialog nicht (Suchrunde, PDF-Betrachter), alle anderen Fenster schon. Behoben, Test `einstellungen`; am Gerät in der Suchrunde vom 29.12. auf beiden geprüft (PDF-Betrachter und Prüfsummen). Damit alles passt, sind vier selten gebrauchte Abläufe auf Grösse übersetzt: am Waveshare sind jetzt rund 2 KB frei statt 112 Byte.
- [x] **K362** Waveshare: Beim Ziehen grosser Fenster fallen noch Bilder aus, immer an denselben zwei Stellen des Wegs (sechs Hauptmessungen verglichen). Ursache (die erste Vermutung, das Zerschneiden des Bildes auf Kern 0, war falsch: ein Umbau brachte 0,13 ms und ist zurückgenommen): Das Programm im gezogenen Fenster zeichnete dabei seinen Vorrat zum Rollen weiter, auf dem Kern, der die Bilder zusammensetzt. Stand 30.12., 04:05: Vorrang für wartende Zeichner, kein Vorrat unter dem Finger, Kreuz packt aus: 2 von 9030 Bildern fehlen (vorher 6), beide beim Ziehen von News. Dessen angefangener Streifen zog sich über den ganzen Zug (jedes Bild 1 ms länger): Er ruht jetzt, bis der Finger weg ist (`rollflaeche::ruhen`, Test `ziehen_vorrat`). **Gemessen 30.12., 06:12 (Lauf bx):** Ziehen von News 0 ausgelassen, 0 zu spät (vorher 2 und 2); im ganzen Ablauf 1 von 9029 Bildern (beim Schliessen von News). Das Kreuz packte nur aus, wenn ein Vorrat zum Rollen bereitlag; gleich nach dem Verschieben liegt keiner da, und der Schreibtisch dahinter kam erst nach 0,8 s. Jetzt packt es immer aus (Test `kreuz_packt_aus`: 807 → 67 ms). **Nachweis 30.12., 06:58 (Lauf bz):** Waveshare 0 von 9081 Bildern ausgelassen, Guition 0 von 6466.
- [x] **K363** Kalender: Der Wisch zum nächsten Monat ist erst nach 3 statt 2 Bildwechseln zu sehen. Dazu fehlt beim Tippen auf den nächsten Monat meist ein Bild: Fährt der vorige noch herein, ging das ganze Fenster über, in jedem der drei Bildspeicher. PDF-Betrachter: Das Aufsetzen eines ruhenden Fingers zählt in der Messung als späte Antwort. Stand 30.12., 04:05: Das erste Bild wartete 4 ms auf das Programm und zeichnete dann die ganze Sicht (14,5 ms). Jetzt rückt die alte Seite sofort (`blatt_selbst` meldet die Änderung), und nur die Zeilen mit Inhalt gehen über; Tests kalender_weiter, blaettern, dateimanager_blaettern, musik_blaettern, zurueck grün. **Gemessen 30.12., 06:12 (Lauf bx):** ohne weitere Programme 0 zu spät (vorher 1), beim Tippen auf den nächsten Monat 0 ausgelassen; mit drei weiteren offenen Programmen noch 4 von 108 Antworten nach 3 Bildwechseln. Dort fehlen dem ersten Bild 0,4 bis 0,9 ms: Die Anzeige sah nur alle ein bis zwei Millisekunden nach, ob das Programm fertig ist. Sie wird jetzt sofort geweckt (`fenster::WECKEN`, Test `kern/tests/wecken.rs`). **Nachweis 30.12., 06:58 (Läufe by, bz):** Guition 0 von 6466 Bildern zu spät; Waveshare im ganzen Ablauf noch 1 und 2 späte Antworten statt 8 und 5, alle beim ersten Bild eines Wischs im Kalender (45 statt 30 ms). Dieses Bild braucht 13,6 bis 14,5 der 15,14 ms auf beiden Kernen; vier Wege gemessen: Glas nur einmal rechnen (K326), Seite sofort rücken, nur Zeilen mit Inhalt, sofort wecken. Steht als Grenze in SCHWAECHEN.md.
- [x] **K364** Kein Tearing: Bisher nur aus dem Aufbau begründet, am Gerät nie gemessen. **Nachweis 30.12.:** Vor jedem Bild fragt die Messversion das Register der DMA, die das Panel versorgt, und vergleicht es mit dem Bildspeicher, in den gleich geschrieben wird: Waveshare 214 614 Prüfungen, Guition 12 932, 0 mal derselbe ([tearing.txt](../nachweise/v14/tearing.txt)).
- [x] **K365** Spiele: Auflösung und Bildrate je Gerät mit 1.4 belegen. **Nachweis 30.12., am Bildwechsel gemessen** (Bilder/s; ausgelassen): Waveshare Pudding PANIK 640×360 55 (8 von 2193), Würfelwelt 640×360 33 (2 von 828), Doom 320×200 55 (0 von 3028), Quake 320×240 33 (0 im Spiel); Guition Pudding PANIK 640×384 60 (0 von 2424), Würfelwelt 640×384 30 (5 von 846, in der vollsten Szene mit 88 % Sicht). 1.3: 55, 27,6, 55, 27,5. Text und Anzeigen überall in Displaypunkten. Höhere Auflösung der Szene: Pudding PANIK braucht am Waveshare schon so 15 bis 18 von 18,2 ms, Doom und Quake rechnen im Original nicht feiner. Ein Programm für Videos gibt es nicht (K264, K268); bewegte Bilder sind GIF (K358) und die Spiele.
- [x] **K366** Pudding PANIK lief am Waveshare mit 33 statt 66 Bildern/s (1.3: 51,6 bis 55 bei 55 Hz), am Guition mit 60. Ursache: Seit 1.4 zeichnet die CPU Schrift und Knöpfe in Displaypunkten über das fertige Bild im PSRAM (5,8 bis 9,2 ms je Bild; je Cachezeile rund 2 µs, das Rechnen selbst ist klein: 16 000 Stückchen, 60 000 Punkte). Dazu braucht der PPA allein 12,6 ms je Bild (640×16 Punkte: 0,56 ms, 640×8: 0,37 ms, 64×16: 0,13 ms; rund 0,18 ms davon je Auftrag fest). Die Kerne rechnen nur 4 bis 5 ms und warten sonst. **Ansatz 2, grössere Aufträge an den PPA** (32 statt 16 Zeilen je Auftrag): 1005 µs statt 2 × 562, je Bild rund 1 ms weniger; bleibt. **Ansatz 3, Formen schneller rechnen** (Kanten einmal vorbereitet, ganze Zahlen, vormultiplizierte Farbe): Würfelwelt 31,5 → 30,4 ms, Pudding PANIK nicht messbar; bleibt, weil Bilder gleich und Tests grün. **Ansatz 4, Schrift schon zeichnen, während der PPA den Rest vergrössert:** allein nur 21,5 statt 21,4 ms am Waveshare (Guition 13,2 → 12,7). Zeitleiste einzelner Bilder: Der PPA hat nach 14 ms alles, die Kerne zeichnen danach noch bis 21 ms, weil jede Form Hintergrund aus dem PSRAM holt; je Kern 11 ms. **Ansatz 5, am grossen Display nur die Schrift scharf darüber**, Knöpfe, Ringe und Kästchen mit der Szene: Speicherzeilen je Bild in Würfelwelt 3086 → 151, beim Spielen in Pudding PANIK 2351 → 727. Gemessen: Würfelwelt am Waveshare 640×360 mit voller Sicht 33,2 Bilder/s, 3 ausgelassen in 21 s (vorher 512×288, Sicht 62 %, 22,2 Bilder/s); Pudding PANIK 21,5 → 18,2 ms im Vorspann, 15,3 bis 16,7 ms im Spiel. **Ansatz 6, Takt des Panels nach dem Spiel:** Pudding PANIK bekommt am Waveshare 55,0 Hz (`DPI_SPIEL`, wie mit Waveshares Vorgabe bis 1.3) und dafür bei jedem Bildwechsel ein neues Bild; mit 57,8 Hz fiel es im Vorspann (17,6 ms) noch auf die halbe Rate. Dazu geht es jetzt ohne Umweg über die kleine Szene und schon bei 95 statt 86 % der Zeit wieder hinauf, und erst ab 5 % zu viel sofort hinunter (`ZU_LANG`). Gemessen 30.12., 05:30: Waveshare Pudding PANIK 640×360 54,8 Bilder/s, 3 ausgelassen in 31 s (dazwischen zweimal halbe Rate, vor `ZU_LANG`), Würfelwelt 640×360 33,1 Bilder/s, 4 in 26 s; Guition 60,5 Bilder/s, 2 in 40 s, und 30,2, 7 in 28 s. **Rest:** ein Bild von 114 ms (Guition 59) beim Levelstart: Grosse Buchstaben werden beim ersten Auftauchen gemalt, 15 bis 20 ms je Zeichen → Wurzel und Division nur noch am Rand des Strichs (23 Bilder Punkt für Punkt gleich) und ein Faden mit niedrigstem Vorrang malt alle vorab (`nativ::vorzeichnen`). In Würfelwelt zwei neu gebaute Abschnitte in einem Bild, 17 bis 20 ms → Eckentabellen 23 statt 157 KB. Ton in Stücken gerechnet: nicht schneller, zurückgenommen. **Gemessen 30.12., 05:57:** Pudding PANIK am Waveshare 54,8 Bilder/s, längstes Bild 23 statt 114 ms, 5 ausgelassen in 45 s, am Guition 60,6 Bilder/s, 0 ausgelassen in 40 s. Würfelwelt am Waveshare noch 3 ausgelassen: Neubauen kostete weiter bis 18,5 ms je Bild, die Tabellen waren es nicht. Darum baut es jetzt einen Abschnitt je Bild, in einer Reihenfolge, bei der nie ein Loch zu sehen ist (`Welt::markieren`, Test `reihenfolge_ohne_loch`), und überspringt Blöcke ganz unter der Erde sofort (100.728 Dreiecke der ganzen Welt gleich). Die Taktwahl schaltete einmal ohne Not für 5 s auf die halbe Rate, weil sie mit einem halben statt einem ganzen Bildwechsel Vorsprung rechnete: richtiggestellt (Test `zwei_ausfaelle_sind_noch_kein_grund`). Fotos aus Vorspann, Spiel und Würfelwelt von beiden Boards angesehen: Schrift scharf, nichts fehlt oder bleibt stehen. **Rest, 30.12. vormittags:** (a) Eine volle Szene von 2 s mit 18,6 statt 18,2 ms halbierte die Bildrate für 5 s. Gibt es darunter nur seltener Bilder, geht es jetzt erst hinunter, wenn einige Sekunden lang jedes zehnte ausfällt (`ZU_VIEL_TAKT`, `ZU_LANG_TAKT`, Test `eine_volle_stelle_halbiert_den_takt_nicht`): 55 Bilder/s über alle 40 s, 8 von 2193 ausgelassen. (b) Doom zeigte nur jedes zweite Bild (17,2 ms). Mit 55 Hz 55 Bilder/s, aber 37 von 3000 ausgelassen; Dooms Bild im internen RAM statt im PSRAM und ohne Kopie: 18 von 3012; kurzer Weg für die Palette bei gleicher Breite, 22 statt 49 Takte je Punkt: 0 von 3028; beide Puffer von Kern 1 intern: 12,3 ms im Mittel. Mit 66 Hz fehlten damit noch 15 von 3626, darum bleibt es bei 55 Hz. Die ersten zwei Wege helfen auch Quake (33 Bilder/s, längstes 29 von 30 ms).
  - Ansatz 1, verworfen: Stücke der Szene vom PPA in den internen RAM, dort zeichnen, per 2D-DMA hinaus („Inseln“). Bild richtig (Test), aber 27,6 statt 22,3 ms am Waveshare, 18,0 statt 13,2 am Guition: zu viele kleine Aufträge.
  - Ansatz 2, läuft: grössere Blöcke für den PPA (32 statt 16 Zeilen, dafür ein zweiter Puffer auf Kern 0). Danach, wenn nötig: Schrift nur auf Kern 1, während Kern 0 schon das nächste Bild vorbereitet; im Spielmodus der belegte langsamere Displaytakt (55 bis 57,8 Hz statt 66).
- [x] **K368** Release 1.4 auf GitHub (OK des Nutzers am 30.12.: „Ja releasen“): Paket gegen die geprüfte Fassung vergleichen, Update 1.3 → 1.4 mit den endgültigen Dateien wiederholen, Texte umstellen, veröffentlichen, Web-Flasher prüfen. Bisher (30.12.): Alle Programmteile des Pakets gleich der Fassung aus dem Stresstest `st20`, Speicheraufteilung gleich 1.3; Update am Guition mit der Datei des Releases bestanden, bitgleich ([Protokoll](../nachweise/v14/update_guition_1.3_auf_1.4.txt)). Veröffentlicht am 30.12.: [v1.4](https://github.com/TheUnkn0wnC0DE/ESP32-OS/releases/tag/v1.4), 18 Dateien mit gleichen Prüfsummen; Web-Flasher neu gebaut, liefert 1.4 für beide Boards aus.
- [x] **K369** Doom und Quake liefen am Guition nie, weil dort keine microSD-Karte steckt. Messfassung: Spieldaten in freie Programmplätze legen und von dort lesen (Quake verkleinert), Bildrate messen, danach wieder die Endfassung. **Nachweis 30.12.:** Doom 60 Bilder/s (0 von 3333 ausgelassen, 7,2 bis 8,6 ms je Bild); Quake mit Level E1M1 30 Bilder/s (0 von 1648, 17 bis 19 ms je Bild, für jeden Bildwechsel wären 16,5 nötig); beide kehren von selbst zum Desktop zurück ([Spiele](../nachweise/v14/spiele.txt)). Drei Quake-Läufe davor zählen nicht: Die gekürzten Testdaten waren unvollständig (Prüfung auf Shareware, Startlevel, ein Modell), an 1.4 lag es nicht. Der Steckplatz für die Karte selbst ist am Guition weiter nur vom Beitragenden geprüft.
- [x] **K370** Bildraten und Reaktion mit der veröffentlichten Fassung auf beiden Geräten neu messen (bisher: Stand vor K367). **Nachweis 30.12., 17:10 bis 18:45 (Lauf `final14`, Quelltext von 1.4 mit eingeschalteter Messung):** gewöhnliche Bedienung Waveshare 1 von 6844 ausgelassen (24.12.: 2676), Guition 0 von 5015 (1299); Antwort später als zwei Bilder: Waveshare 2 (1212), Guition 0 (1823); Tippen und Blättern neben offenen Programmen 0 von 1032 und 0 von 981. Spiele: Pudding PANIK 55 (8 von 2193) und 60 (0 von 2424), Würfelwelt 33 (2 von 828) und 30 (1 von 759), am Waveshare Doom 55 (0 von 3027) und Quake 33 (0 von 996). 0 Abstürze. Nichts schlechter als vorher ([Waveshare](../nachweise/h3/waveshare_vergleich.md), [Guition](../nachweise/h3/guition_vergleich.md), [Spiele](../nachweise/v14/spiele.txt)).
- [x] **K367** Stresstest `st19` am Waveshare (30.12., 33 min, kein Neustart): Fünf Programme endeten mit „Speicher voll“ (News, Kalender, zweimal das Startmenü, Bilder). Am Gerät nachgestellt: „Bilder“ offen, dann „News“ endet in 3 von 3 Fällen, auch 25 s später. Ursachen: (1) Die Galerie hielt immer Platz für 48 Vorschaubilder; seit der vollen Auflösung sind das am Waveshare 5,5 MB (je 112 statt 28 KB), auch für vier Bilder. Jetzt so viele wie Bilder da sind, und liegt 0,5 s ein anderes Programm vorn, nur die sichtbaren (Test `galerie_platz`: vier Bilder 448 statt 5.500 KB; sechzig: vorn 5.484, dahinter 1.795 KB). (2) Ein neues Fenster gab sofort auf, solange ein grosses Programm mit seinem freien Platz rechnete. Es wartet jetzt bis 5 s, und das rechnende Programm lässt ihm zwischen zwei Bildern den Vortritt (Test `platz_vom_rechnenden`: vorher endet es in Runde 0, danach 40 von 40; unter Last 330 von 330 Läufen). (3) Der Stresstest hielt halb übertragene Bilder für fertig und liess Fenster offen; er richtet sich jetzt nach der gemeldeten Zeit je Bild. Die Firmware bremst das WLAN nicht: am Guition im Wechsel neu 146 und 285, alt 188 und 207 ms je Bild. Nachweis am Gerät (30.12.): „Bilder“ offen, dann „News“ läuft in 3 von 3 Fällen, „Bilder“ gibt dabei bis 4,3 MB ab; Stresstest `st20` beide zugleich bestanden: Waveshare 35 min, 160 Programme, Guition 33 min, 224 Programme, 0 Abstürze, kein „Speicher voll“, freier Speicher gleich ([Nachweis](../nachweise/v14/stress_ausgeliefert.txt)). `speicher_knapp` erwartet jetzt drei Versuche beim Räumen statt einem.
- [x] **K357** Guition: Das WLAN empfängt schwächer als am Waveshare; ob andere Funkeinstellungen helfen, wurde nie gemessen. Jetzt (29.12.) am Gerät je viermal: wie ausgeliefert 27,9 bis 28,4 Mbit/s, 40 MHz 27,5 bis 28,4, ohne 802.11ax 27,8 bis 28,5, volle Sendeleistung 27,5 bis 28,4, Funkpausen 27,8 bis 28,4; Signal immer −58 bis −59 dBm. Keine bringt etwas, die Einstellungen bleiben. Der Download ist so schnell wie am Waveshare (H10), das schwächere Signal kostet im Alltag also nichts. [Messung](../nachweise/v14/funk_guition.txt).
- [x] **H9** Stresstest mit der ausgelieferten Version: Der bisherige lief mit der Messversion (gleicher Code, aber mit Autopilot). Neu bedient der PC beide Geräte 30 Minuten lang gleichzeitig über ihre Fernbedienung, der Programmcode ist Byte für Byte der ausgelieferte. Endfassung (29.12.), beide zugleich je 34 Minuten: Waveshare 192 Programme, 951 Tipps, 470 Züge, Guition 256 Programme, 1296 Tipps, 628 Züge, je 0 Abstürze, der freie Speicher sinkt nicht ([Auswertung](../nachweise/v14/stress_ausgeliefert.txt)).
- [x] **H10** Bedienung während eines Downloads mit dem Endstand neu messen. Endfassung, je zwei Läufe mit 18 bis 29 Mbit/s: Waveshare 28 von 1495 und 34 von 1472 Bildern ausgefallen (ohne Download im selben Ablauf 34 von 1472 und 32 von 1483, der Download kostet also nichts mehr), längste Reaktion 6 Bildwechsel; Guition 0 von 1241 und 0 von 1223, längste Reaktion 5 und 11 Bildwechsel (zusammen 3 von über 1300 Berührungen später als zwei).
- [x] **H11** Standby, Installation und Anleitung mit dem Endstand prüfen. Standby auf beiden Geräten bestanden ([Protokoll](../nachweise/v14/standby.txt)). Installation: Das [Paket der Endfassung](../nachweise/v14/release_paket_v1.4.txt) ist gebaut, alle Teile passen in ihre Bereiche, es enthält keine WLAN-Daten und keine Pfade des PCs. Update am Guition ([Protokoll](../nachweise/v14/update_guition_1.3_auf_1.4.txt), 29.12.): 1.3 lädt 1.4, startet neu und merkt sie als gültig vor; Einstellungen und WLAN blieben, der zurückgelesene Bereich ist Byte für Byte das Abbild (SHA-256 `7fa026d0…`). Anleitung: 39 Dateien und 148 Verweise geprüft, alle eigenen gehen; die Wörter der Bedienung stehen so im Programm (bis auf Namen aus dem Web-Installer und die der USB-Treiber).

## Abweichungen

- **K235 SD-Karten mit exFAT nicht aufgenommen** (27.12.): Der Code ist fertig
  und am PC geprüft, bleibt aber draussen. exFAT ist patentiert, dieselbe
  Bibliothek verwaltet auch die eingebauten Daten, und es ist keine Karte da,
  um es am Gerät zu prüfen. Ersatz: Karten ab 64 GB auf FAT32 formatieren, so
  steht es in allen Anleitungen. Will der Nutzer exFAT später, ist es ein
  eigener kleiner Schritt.
- **Z70 QR-Code noch nicht mit einem Handy gescannt** (21.12.): geprüft
  mit einem eigenen, nach der Norm geschriebenen Decoder; das Scannen mit
  einer Kamera kann nur der Nutzer (Startmenü → Mehr Programme → Netzwerk →
  „Dateien über WLAN“ → „QR-Code“).
- **Z72 Internetradio nur MP3 über HTTP** (21.12.; überholt: AAC und HTTPS
  seit K127, HLS seit K281, nur Ogg fehlt): kein AAC, kein Ogg,
  kein HLS (kein Decoder; Flash knapp), kein HTTPS (die Abruf-Schicht
  `kern::abruf` liefert nur ganze Antworten). `https://` wird als
  `http://` versucht. Ein Verbindungsaufbau blockiert bis 10 s je Adresse;
  bei offenem Dialog setzt der Ton aus.
- **Z45 (20.12.): Meshtastic, ESPARGOS, Bluetooth nicht möglich.** Meshtastic
  braucht ein LoRa-Funkteil (SX1262), das keines der Boards hat; ESPARGOS
  ist ein Antennenfeld aus mehreren ESP32 mit CSI-Daten, die der C6 mit
  seiner Werks-Firmware nicht an den P4 weitergibt; Bluetooth ginge nur mit
  neuer C6-Firmware (C6 wird nicht geflasht) und ist im Auftrag Nicht-Ziel.
  Ersatz: WLAN-Analyse (Z45) und Netzwerk-Werkzeuge; ein Meshtastic-Client
  über WLAN (HTTP-API eines vorhandenen Geräts) nur, wenn der Nutzer ein
  Gerät hat (gefragt).

- **Z24 Befund 7, Kopfphase (20.12.):** In der Kopfphase einer Antwort
  lässt sich ein Abruf am Board nicht abbrechen: esp_http_client wertet
  die Rückgabe seines Ereignis-Handlers nicht aus, und
  `esp_http_client_cancel_request` baut nur eine neue Verbindung auf.
  Ein Server, der Kopfzeilen mit weniger als 20 s Abstand tröpfelt, hält
  einen Arbeiter weiter fest. Ersatz: Mindestrate in der Lesephase und
  sofortiges Scheitern bei eben unerreichbaren Rechnern; eine feste
  Gesamtfrist wurde verworfen, weil sie grosse Downloads abbräche.
- **C2 WLAN 6 gestrichen (19.12.):** Der Nutzer will keine eigene
  C6-Firmware („Nein das lassen wir weg“). Der C6 behält die
  Werks-Firmware; das vorbereitete Projekt `esp32/c6_firmware` bleibt nur
  als Vorarbeit im Repo, wird nicht gebaut oder geflasht. Ersatz: keiner
  (WLAN läuft mit der Werks-Firmware, 802.11ax wird ausgehandelt).

- **Z1–Z9 Board-Test (18.12.): erledigt** – zuerst ohne Board nur am PC
  geprüft, am Abend auf beiden Boards nachgeholt (Z10). Z1/Z2 waren schon
  am Waveshare geprüft; am Guition liefen Malen (Füllen) und alle neuen
  Spiele, Zahlenschieber dort nicht eigens.

- **Y2 (13.12.): Wikipedia „RISC-V“ nicht ganz.** Gemessen braucht die
  Seite auch ohne JS 29,9 MB Heap (PC i686), der Browser hat am Board
  10,5 MB. Sie wird nach einem Speicherfehler ohne JS neu geladen und
  gekürzt angezeigt (520 KB bzw. 260 KB HTML). 20min.ch kommt mit 5,5 MB
  Reserve ebenfalls gekürzt (520–528 KB statt 835 KB), dafür ohne
  „Speicher voll“ beim Scrollen.
- **Y3 (13.12.): Grenzen der CSS-Nachbildung.** `gap`/`grid-gap` wirken
  nicht (Spalten ohne Abstand); Übergänge (`transition`) springen ohne
  Animation auf den Endzustand; von mehreren Schatten gilt nur der erste
  äussere, `inset` wird ignoriert; je Box ein Radius für alle runden Ecken
  (Einzelecken ein/aus; verschiedene Radien → der grösste, elliptische
  Radien → kreisrund); runde Ecken nur bei blockartigen Boxen (Block,
  Inline-Block, Tabellenzelle, Flex), nicht bei Inline-Text; Inhalte werden
  nicht an den Bogen geschnitten, und liegt hinter der Box ein Bild, zeigen
  die Ecken die Hintergrundfarbe des Elternteils. Schatten: `spread`
  entfällt, Unschärfe gestuft (höchstens 6 Stufen, höchstens 200 px),
  Schatten nur unter Boxen mit eigenem Hintergrund. Vom Autor gesetzte
  Werte von `columns`/`column-*`, `orphans`/`widows`, `page-break-*` und
  `break-*` werden verworfen (die Eigenschaften dienen als Kanal; NetSurf
  wertet sie ohnehin nicht aus). Grund: libcss hat für Radius und Schatten
  keine Speicherplätze; mehr Kanäle über ungenutzte Eigenschaften gibt es
  nicht.
- **Y4 (13.12.): JBIG2 und JPEG 2000 nicht umgesetzt.** Beide Decoder sind
  gross (JBIG2 mit Symbolwörterbüchern und arithmetischem Kodierer, JPEG
  2000 mit Wavelets und EBCOT), und der Guition-OS-Platz war schon vor Y4
  zu 99,4 % voll. Solche Bilder bleiben wie bisher eine graue
  Ersatzfläche mit Hinweis; der Rest der Seite wird gezeichnet.
- **QuickJS auf Grösse übersetzt (13.12., beide Boards).** Mit Y3/Y4 war
  das Guition-Abbild 24,6 KB zu gross für seinen OS-Platz (6.119.456 statt
  höchstens 6.094.848 Byte), das Waveshare-Abbild mit PDF-Testdaten 4,9 KB
  (6.230.864 statt 6.225.920). QuickJS (740 KB Code) wird jetzt mit `-Os`
  statt `-O2` übersetzt (`komponenten/netsurf/CMakeLists.txt`), spart
  ~260 KB: Guition 5.860.128 Byte = 96,1 % des Platzes. JavaScript kann
  etwas langsamer sein.

- **Y7 (13.12.): keine Speicher-Abgrenzung der Programme.** Gemessen (siehe
  Y7): kein PMP-Eintrag frei (ESP-IDF belegt und sperrt alle 16), kein
  Benutzermodus für den P4 in ESP-IDF, ~1700 direkte Kernaufrufe. Eine
  Abgrenzung hiesse, Speicherschutz und FreeRTOS-Port von ESP-IDF zu
  ersetzen – ein eigenes Projekt mit hohem Risiko für beide Boards. Der
  Hinweis „gemeinsamer Adressraum“ bleibt im Release-Text.

- **Y10 (13.12.): Doom/Quake gedreht am Guition noch ohne Nachweis.** Die
  SD-Karte mit WAD und PAK steckt im Waveshare; am Guition kam nur der
  Hinweis „Spieldaten fehlen“. Der Spielweg ist für beide Boards derselbe
  Code (Firmware liest NVS `gedreht`), am Waveshare ist Doom gedreht
  nachgewiesen. Stand 14.12.: Y10 abgehakt mit dem Nachweis aller vier
  Spiele gedreht am Waveshare; Doom/Quake gedreht am Guition bleiben ohne
  Board-Nachweis, solange dort keine Karte mit Spieldaten steckt
  (Pudding-Panik lief am Guition 4 min stabil mit 60 FPS, ungedreht).

- **Y1 (13.12., beide Boards): Ursache war nicht der Bildcache.** Gemessen
  am Board belegten die dekodierten Bilder bei 20min.ch nur 9 KB. Der
  Speicher ging an (a) die verworfene erste Seite (mit JavaScript), die
  nach „ohne JavaScript neu laden“ im Cache weiterlud und 2,5 MB Skripte
  holte (NetSurf räumt ladende Inhalte nicht auf), und (b) das 800×640-
  Titelbild, das in voller Grösse dekodiert 2 MB am Stück brauchte. Beides
  ist behoben (siehe Y1); die geplante Bildcache-Grenze ist trotzdem
  umgesetzt. Bilder, für die auch verkleinert zu wenig Heap frei ist
  (Reserve 2 MB), werden ausgelassen und bleiben leer, statt die Seite mit
  „zu wenig Speicher“ abzubrechen – bei 20min.ch 18 Bilder. Das HTML wird
  weiter nach 512 KB abgeschnitten (Y2).

- **Doom-WAD von der SD-Karte statt Kopie nach /daten (13.12., beide
  Boards):** Beim Waveshare-Gegentest (X4) dauerte das einmalige Kopieren
  der WAD von der SD nach /daten 39 s ohne Bild; Laden direkt von der SD
  dauert 1,9 s. Doom lädt die WAD jetzt wie Quake sein PAK von der
  SD-Karte, eine schon vorhandene /daten/doom/DOOM1.WAD wird weiter
  benutzt. Folge: ohne WAD in /daten braucht Doom die SD-Karte (wie
  Quake und wie bisher am Guition).
- **Guition-Partitionen (06.12.):** zwei OS-Plätze (je 5,8 MB) für das
  WLAN-Update; die Datenpartition hat 768 KB statt der besprochenen
  0,9 MB, weil die Plätze sonst zu klein für das Abbild wären. Doom-WAD
  liegt deshalb nur auf der SD-Karte (wird nicht mehr nach /daten
  kopiert, wenn der Platz fehlt). Umstellung braucht einmal USB-Flash, die
  Guition-Einstellungen gehen dabei verloren. Der Web-Flasher kennt noch
  die alten Guition-Adressen – Anpassung erst mit dem nächsten Release
  (dein OK).
- **2-h-Extremtest-Ablauf (06.12.):** Der Ablauf (143 KB) passt nicht ins
  Abbild (auch gepackt 26 KB zu gross für den Platz). Er wird vor dem Lauf
  per WLAN auf die SD-Karte geschickt (`ESP32OS_AUTOPILOT_SD`) und beim
  Start gelesen; kurze Abläufe bleiben im Abbild.

- **1.0.7 Wikipedia (29.11.):** Der Abbruch „Verbindung abgebrochen“ trat
  im Kurztest nicht mehr auf; die Ursache des einmaligen Abbruchs im
  Q2.4-Lauf ist nicht gefunden (damals noch ohne Log der Lesefehler).
  Ersatz: transport_esp.c schreibt Lesefehler mit Rückgabewert und
  Byte-Zahl ins Log – tritt es wieder auf, steht die Ursache im Log.
- **1.0.7 Review-Befund 8 (29.11.):** Tipps, die während eines
  Ebenenwechsels der Tastatur eingehen, werden in der neuen Ebene gedeutet.
  Das ist gewollt: schnelles „Shift, a“ ergibt „A“ (Q2.1: 10 min
  Schnelltippen direkt nach Shift/123 mit richtigem Text). Nur ein Tipp auf
  eine Taste der unteren Reihe ohne Gegenstück entfällt – sicherer als ein
  falsches Zeichen. Nicht geändert.

- **1.0.7 Ersteinrichtung (29.11.):** Die Ersteinrichtung eines wirklich
  neuen Geräts wurde am Board nicht durchlaufen – sie überschriebe Sprache,
  WLAN und Einstellungen des Nutzers. Ersatz: Ablauf ab Desktop mit den
  Einstellungen des Boards (Deutsch); Englisch der Leiste am PC belegt.

- **Review Q2 Rest (29.11.):** Nicht mehr behoben (Zeit bis 15:00,
  Befunde mit geringer Sicherheit, ohne Fehlerbild am Board): (5) die
  gemerkten Gründe der Leiste gelten für alle Tabs gemeinsam; (6) ein Tipp
  auf die Taskleiste während ihres Neuzeichnens kann bei gleichzeitig
  geschlossenem Fenster das nächste Fenster treffen (seit (7) nur noch
  innerhalb von 100 ms nach Beginn des Neuzeichnens); (8) beim
  Ebenenwechsel der Tastatur
  kann ein Tipp auf eine Taste ohne Gegenstück verloren gehen. Ersatz:
  Liste hier, nächster Schritt in 1.0.7.

- **Q2.4 zu gross am Board (29.11.):** Für „Seite zu gross“ gibt es das
  PC-Foto (Testgrenze 20 KB, gleicher Code wie am Board mit 512 KB). Am
  Board war die grosse Testseite (Gutenberg) in Wartung, und Wikipedia
  bricht vor der Grenze ab: der HTML-Abruf endet mit einem Lesefehler –
  vorher blieb die Seite dabei nur weiss, jetzt steht der Fehler in der
  Leiste. Ursache offen; transport_esp.c schreibt Lesefehler jetzt mit
  Rückgabewert und Byte-Zahl ins Log (nächster Schritt: Board-Lauf mit
  Wikipedia, Log auswerten).

- **Q2.1 Absturz nicht nachgestellt (28.11., ergänzt 29.11.):** Auch im
  Browser (Adressleiste 3 min, Seitenfeld 4 + 10 min, PC-Test NetSurf
  64/32 Bit) kein Absturz. In drei Board-Läufen in den Notizen
  (2 + 2 + 10 Minuten Schnelltippen mit allen genannten Mustern) gab es
  keinen Absturz, keinen Neustart, keinen Wächter- oder Stapelfehler; auch
  der PC-Test nicht. Gefunden wurden zwei Fehler, die beim schnellen Tippen
  genau wie ein Absturz ohne Meldung aussehen: Die Tastatur war bei jedem
  Wechsel Shift/123 einen Moment halb leer und nahm keine Tipps an, und
  schnelle Tipps gingen im Kern verloren. Beide sind an der Ursache behoben
  (siehe Q2.1). Grenze des Nachweises: Der Autopilot geht nicht durch den
  echten Touch-Treiber (GT911); dessen Code wurde geprüft (höchstens 5
  Punkte, Grenzen sicher). Ersatz: Sollte der Absturz wieder auftreten,
  bitte notieren, in welchem Programm getippt wurde – das Log der
  seriellen Schnittstelle zeigt dann die Ursache.

- **C5 Social-Preview (28.11., erledigt 29.11.):** Laut Nutzer (29.11.)
  hat er die Werbung und die offenen Punkte selbst erledigt („Hake
  Promotion ab, hab ich separat gelöst“).
  Ursprünglich: Das Bild kann nur in den
  Repo-Einstellungen auf github.com hochgeladen werden (keine API), und der
  eingebaute Browser ist nicht bei GitHub angemeldet. Ersatz: Bild
  `docs/press/social_preview.png` im Repo, Anleitung (3 Schritte) in
  `promo.local/UEBERSICHT.md` und STATUS; der Nutzer lädt es hoch. Ebenso
  Platzhalter, die nur der Nutzer füllen kann: Proton-Adresse,
  Beweis-Link (Video vom Board) für awesome-esp32, eigene Gründe für
  Hackaday.io, YouTube-Mailadressen (nur mit Captcha abrufbar).

- **D2 Ogg-Testdatei (27.11., erledigt 28.11.):** Zuerst gab es keine frei
  lizenzierte Ogg-Datei fürs Repo; Test und Board-Nachweis liefen mit einer
  lokalen Datei. Mit OK des Nutzers (28.11.) liegt jetzt eine CC0-Datei von
  Wikimedia Commons im Repo (`desktop/tests/daten/cc0_daring_heart.ogg`,
  Herkunft in LIESMICH_OGG.txt und THIRD_PARTY_NOTICES); der Test
  `cc0_datei_kaputt_und_abgeschnitten` läuft immer (ganz, 63× abgeschnitten,
  200× mit gekippten Bytes), 64 Bit und i686 grün. Musik-Testdaten am Board
  enthalten sie als „Ogg sample.ogg“.

- **D3 einkompilierte Programme (27.11.):** Geplant war, jedes Programm
  einzeln aus einem Verzeichnis auf GitHub zu laden. Ein eigener Download
  geht nur für Doom und Quake (eigene Abbilder in eigenen Partitionen). Die
  übrigen angebotenen Programme (Pudding-Panik, Würfelwelt, PasswordGen,
  TinyHashView, die T1-Programme) sind in die Firmware einkompiliert;
  einzeln laden ginge nur mit einem Lader für Programmcode zur Laufzeit.
  `espressif/elf_loader` könnte das auf dem P4 (Prüfung O2), ist aber nicht
  umgesetzt (Abweichung O2: zweite Bau-Kette für ELF-Programme, Export der
  Systemfunktionen als Tabelle, Speicher für geladenen Code) – das ist ein
  eigenes grosses Vorhaben, kein Speicher- oder Lizenzgrund.
  Ersatz: der App-Store blendet sie ein/aus (Startmenü, Desktop,
  Einstellungen); sie kommen mit jeder Firmware-Aktualisierung neu, die
  ihrerseits mit SHA-256 geprüft wird. Lizenz: alle angebotenen Programme
  sind GPL-2.0-kompatibel (KolibriOS-Programme GPL-2.0, Doom GPL-2.0,
  Quake GPL-2.0, eigene Programme). „Signiert“ heisst wie beim OTA: HTTPS
  mit geprüftem Zertifikat und SHA-256 aus SHA256SUMS des Releases – eine
  eigene Signatur hat auch das OTA nicht.

- **C2 WLAN 6 bleibt liegen (Nutzer 27.11.):** die C6 wird nicht geflasht.
  Vorbereitet und am PC/über OTA-Selbsttest geprüft ist alles bis zum
  Schreiben der eigenen C6-Firmware; ohne Flash bleibt die C6 bei ihrer
  Werks-Firmware (WLAN 4/5 wie bisher). Ersatz: keiner nötig, WLAN läuft.

- **BR2 Speichergrenzen (27.11.):** 8 der 30 Testseiten (Wikipedia
  „Schweiz“, GitHub, 20min, MeteoSchweiz, heise, Tages-Anzeiger, NZZ,
  YouTube) werden nach 512 KB HTML abgeschnitten, auf etwa 7 Seiten läuft der
  JavaScript-Speicher aus (die Seite erscheint ohne den Teil des Skripts). Der
  Box-Baum braucht ein Vielfaches des HTML; bei 11 MB Browser-Heap (mehr gibt
  der PSRAM ohne Nachteile nicht her, siehe M6) sind diese Seiten am Limit.
  Ersatz: der Anfang der Seite erscheint, der Browser bleibt stabil.

- **M6 weiterer Speicher nur mit Nachteilen (27.11.):** Nach Schritt 1
  bleiben zwei grosse Hebel, beide mit messbarem Preis: (1) zwei statt drei
  Bildspeicher (+1,5 MB) halbieren die Bildrate beim Blättern (gemessen, siehe
  M6) – verworfen; (2) Programmcode aus dem Flash statt aus dem PSRAM (~6 MB)
  verlangsamt den ganzen Code und hält ihn bei jedem Flash-Schreiben
  (Einstellungen, Update) an – nicht versucht. Mehr Browser-Speicher brachte
  bei den 30 Testseiten ohnehin nichts Messbares (+0,5 MB: gleiche Seiten,
  die Seiten füllen jeden Heap). Ersatz: Speicher sparsamer nutzen (M7, M8,
  @icon) statt umverteilen.

- **M8 Meldung bei leerem System-Heap (27.11.):** ist der System-Heap fast
  leer, bekommt auch die Meldung „Programm nicht gestartet“ kein Fenster (der
  Fensterpuffer liegt im System-Heap) – der Grund steht nur im Protokoll, auf
  dem Schirm passiert nichts. Das System bleibt stabil (Nachweis M8). Ersatz
  später: ein beim Start reservierter Puffer für eine Meldung.

- **Q4 interner RAM (26.11.; erledigt 27.11.: Ursache Startboxen der Fäden im System-Heap, behoben, Dauertest 7 ohne Abfall)** – im Dauertest sinkt der freie interne RAM
  um ~7–9 KB je 75 min (schon in 1.0.3, M4); mit 210 KB frei erst nach
  vielen Stunden Dauerlast spürbar. Ursache noch nicht zugeordnet (Heap-
  Spur `leck_lauf.ps1` gruppiert noch belegte interne Blöcke). Ersatz:
  Hinweis im Release-Text; Suche als Teil von M4.
  Spur 26.11. abends (`leck_lauf.ps1`, 2 Runden, Bericht nur lokal – kann
  Speicherinhalte enthalten): 4124 Bytes intern noch belegt in 59 kleinen
  Gruppen; auffällig 2× „thashview“ und 2× „Open file“ (Dialogtitel) nach
  dem Ende von TinyHashView, 4× 356 B mit Zeigern (Task-Blöcke laufender
  Programme?). Kleine Belegungen des System-Heaps liegen am Board im
  internen RAM – Verdacht: Kern-Tabellen, die Namen/Titel beendeter Fäden
  behalten (z. B. `datei::ORDNER` je TID). Nächster Schritt: diese Tabellen
  beim Fadenende leeren, Spur wiederholen.
  Geprüft: `datei::ORDNER` wird beim Fadenende geleert. Wahrscheinlicher
  ist dieselbe Klasse wie beim PSRAM-Leck (M8): Kernfunktionen geben Kopien
  aus dem Kern-Abschnitt an Programme zurück (`aktueller_ordner()`,
  `einhaengungen()`, Titel in `fenster_liste()` …) – sie liegen im
  System-Heap (klein → am Board im internen RAM) und bleiben liegen, wenn das
  Programm ohne Abwickeln endet, während es sie hält. Lösung wie bei
  `shell::symbol`: Kopie im Heap des Programms (Mutex vorher im
  Kern-Abschnitt sperren, `sperre_vorbereiten`), Stellen der Reihe nach.
  Umgesetzt (26.11. abends): `prozess::ins_programm` (Ergebnis des
  Kern-Abschnitts im Programm kopieren, Original sofort frei) für
  `liste`, `neue_abstuerze`, `argumente`, `fenster_liste`, `einhaengungen`,
  `aktueller_ordner`; alle Tests grün. Spur danach: unverändert 4191 Byte,
  weiter 2× „thashview“ – die Quelle ist also eine andere (nächster
  Schritt: wo der Kern den Programmnamen „thashview“ in einen String
  kopiert, z. B. Fenstertitel/Taskleiste/Protokoll; dort suchen).
  Ausgeschlossen (Code gelesen, 26.11. abends): `datei::ORDNER` (beim
  Fadenende geleert), Taskname am Board (Puffer auf dem Stapel), Name beim
  Fadenstart (`&'static str`), statische Tabellen in kern/desktop (keine
  hält Titel). Offen als Kandidaten: die Startbox `lauf`/`start` jedes
  Fadens (im Kern-Abschnitt belegt, Freigabe hängt am Ende des Aufrufs –
  am Board ohne Abwickeln nie), Fenstertitel aus Funktion 71.1 in einem
  zweiten Fenster (Dialog „Open file“). Nächster Board-Versuch: Spur mit
  `heap_trace` und Aufrufstelle (CONFIG_HEAP_TRACING_STACK_DEPTH) statt nur
  Inhalt.
  Engster Kandidat (26.11. spät): die Reste „thashview“ (9 B) und „Open
  file“ (9 B) passen genau zu **einem Eintrag der Fenstertabelle**
  (`fenster::FadenZ`: `name` = Programmname als String, `fenster.titel` =
  Dialogtitel aus `kolibri::dialog::dialog_lauf`) für den Dialog-Faden von
  TinyHashView, der nach dem Programmende stehen bleibt. `Welt::faden_weg`
  entfernt den Eintrag vollständig – also prüfen, ob es für Nebenfäden
  (Funktion 51, `prozess::faden_starten`) in jedem Ende-Pfad aufgerufen
  wird (normales Ende, Ende des Hauptfadens mit laufendem Nebenfaden,
  Zwangsbeenden). PC-Test: TinyHashView mit offenem Dialog schliessen und
  danach `sys::fenster_liste()`/Slots auf Reste prüfen.
  Geprüft (26.11. spät): alle Ende-Pfade eines Fadens (normal, Fehlstart,
  Zwangsbeenden) entfernen den Eintrag der Fenstertabelle. Versuch „Spur mit
  Aufrufstellen“ am Board nicht möglich: Frame-Pointer (nötig auf RISC-V)
  machen den Bootloader zu gross (0x6570 > 0x6000) und – nach Abschalten
  seiner Logs – das App-Abbild zu gross für den 6-MB-Platz; Frame-Pointer
  nur für einzelne Rust-Crates bräuchte eine unfertige Cargo-Funktion.
  Versuch zurückgenommen. Nächster Weg: im Kern einen Zähler je Kopie, die
  beim Fadenende noch lebt (z. B. Titel/Name je Slot zählen und beim
  Aufräumen vergleichen), oder die PC-Tests so laufen lassen, dass ein
  Programm ohne Abwickeln endet (wie am Board).
  **Ursache gefunden (26.11. nachts):** PC-Test im Modus „ohne Abwickeln“
  (`kern::TEST_OHNE_ABWICKELN`: der endende Faden parkt wie am Board, keine
  Destruktoren) zeigt je Programmende ~80 B im System-Heap (Einstellungen,
  PDF, Shell, Matrix, Dateimanager, Netzdemos; TinyHashView 2×). Spur mit
  Backtrace (`kern::spur_starten/spur_offen`, `LECK_SPUR=<programm>` im
  Lecktest): die Startbox `Box::new(move || start())` (prozess.rs
  starte_mit_einmal), die Laufbox `lauf` (starte_faden_fuer) und am Board die
  Box in `kern_board::starten` – alle im Kern-Abschnitt (System-Heap, klein
  → interner RAM). Bei `Box<dyn FnOnce()>` bleibt der Speicher belegt, bis
  der Aufruf zurückkehrt; ein Faden, der ohne Abwickeln endet, kehrt nie
  zurück. Lösung: Programme ohne Box starten (`fn()`-Zeiger statt
  `Box<dyn FnOnce>`), Laufdaten in den `Faden`-Kontext statt in eine
  Closure-Box, und den Speicher nicht zurückgekehrter Boxen beim Aufräumen
  nur freigeben (Layout merken, kein Drop). Danach Lecktest grün und
  Dauertest.

- **Q3 Speicher (26.11.)** – 6–9 der 30 Testseiten brechen ihr JavaScript
  mit „out of memory“ ab und laden ohne JS neu; 8 werden nach 512 KB HTML
  abgeschnitten. Der Browser hat 10,6 MB; neben ihm bleiben im Programm-
  Pool 990 KB, mehr gibt der PSRAM nicht her (M6). Ersatz: JS bis 6 MB,
  solange 3 MB für die Seite frei bleiben (Q3 Schritt 3), Rückfall ohne JS.
- **Q3 DuckDuckGo-Logo (26.11., offen)** – auf html.duckduckgo.com fehlt am
  Board seit der CSS-Vorbereitung das Logo (Hintergrund-PNG wird geladen,
  aber nicht gezeichnet); am PC (64 Bit und i686) erscheint es mit derselben
  Seite und demselben CSS. Ursache nicht gefunden; Suchfeld und Lupe gehen.
  Nächster Schritt: das PNG im PC-Test über HTTP statt als data:-Adresse
  ausliefern (Prüfserver mit Binärdaten).

- **Q3 CSS, nicht nachgerüstet (26.11.)** – `border-radius`, `box-shadow`,
  `transition`, `transform`, `animation`, `filter`, `mask`, CSS Grid
  (`grid-*`, `gap`), `-webkit-*`/`-moz-*`: libcss verwirft sie, und die
  Darstellung von NetSurf 3.11 kennt sie nicht (keine runden Ecken,
  Schatten, Übergänge, kein Grid-Layout). Sie zu parsen änderte nichts am
  Bild; ein Grid-Layout wäre ein eigener Layout-Teil in NetSurf. Ersatz:
  die Seiten fallen auf Blöcke untereinander zurück (wie vorher).
  `var()`, `calc()`, `rgb()`-Schreibweise und logische Eigenschaften
  werden vorbereitet (PLAN Q3 Schritt 4) – je Element unterschiedliche
  Werte derselben Variable gibt es dabei nicht (eine Tabelle je Browser).

- **Q4 „€“ auf der Bildschirmtastatur (25.11.)** – die Systemschrift
  (KolibriOS `charUni.mt`) hat nur Zeichen bis U+058A; „€“ (U+20AC) zeigt
  sie als Kästchen, auf der Taste der Sonderebene und im Text. Die Taste
  bleibt, weil „€“ in Dateien und Formularen gebraucht wird (UTF-8 richtig
  gespeichert). Ersatz: keiner – eine eigene Glyphe hiesse die Schrift
  ändern; „…“ auf der Taste ist durch „¾“ ersetzt.

- **Q1 Fund 5 (25.11., erledigt 26.11. – gelöscht mit OK des Nutzers,
  siehe Q1)** – drei Test-Notizen „qasdfghjkl1234567“ aus
  früheren Board-Tests liegen im Notizen-Ordner von ESP32-OS auf der SD-Karte
  des Nutzers. Nicht ohne OK gelöscht (Nutzerdaten-Regel); Frage steht in
  STATUS. Neue entstehen nicht: der Tipp-Teil des S3-Laufs schliesst die
  Notizen mit dem X, das nichts speichert (`fps_lauf.rs`).

- **S3, ≥ 30 fps beim Scrollen noch nicht erreicht (24.11.; erledigt 27.11.: CPU statt PPA im Desktop, Dateimanager 47, Browser 31 Bilder/s):** Programme
  zeichnen schnell genug (Dateimanager nach S2 4,4 ms Compositor je Bild),
  aber die Anzeige zeigt im 55-Hz-Takt: ein Bild, das länger als 18 ms
  braucht, erscheint einen Takt später – zwischen 27,5 und 55 Bilder/s gibt
  es keine Stufe. Beim Blättern braucht der PPA für die geänderten Zeilen
  ~25 ms, deshalb 25–29 Bilder/s (Dateimanager wie Browser). Ersatz: S2
  (Dateimanager so flüssig wie der Browser) erreicht; für ≥ 30 muss der
  Ausgabeweg in der Firmware schneller werden (Vergrössern der geänderten
  Zeilen unter 18 ms) – bleibt als offener Teil von S3 stehen.

- **D1, Umleitung nur für eingebaute Befehle (24.11.):** Gestartete
  Programme haben eine eigene Konsole (eigener Faden); ihre Ausgabe lässt
  sich nicht in eine Pipe oder Datei umleiten. Zeilenenden in Dateien und
  Pipes sind LF (die Shell schreibt sonst LF+CR, auch das upstream-
  `echo >`). Grep sucht Text, keine regulären Ausdrücke.

- **C2 Sicherung beim Update über OTA (24.11.):** Geplant war eine
  byte-genaue Sicherung des C6-Flash (esptool read_flash) – das geht nur
  per Kabel am C6. Über esp_hosted-OTA (Nutzer: ohne Adapter) gibt es kein
  Lesen des Flash. Ersatz: die alte Firmware bleibt unberührt im anderen
  App-Platz (OTA schreibt nur den freien), und die neue C6-Firmware schaltet
  in der Probezeit selbst zurück, wenn der P4 sie nicht erreicht. Nicht
  abgedeckt: startet die neue C6-Firmware gar nicht (Absturz beim Start),
  bleibt nur der Weg per Kabel (`c6_flashen.ps1`); das Abbild ist ein
  unverändert gebautes esp_hosted 3.1.0, das Risiko ist klein.

- **D5 Absturzschutz ohne Speicherschutz (24.11.):** Ohne User-Mode und
  PMP (siehe Antwort zur Isolation) teilen alle Programme einen
  Adressraum. D5 fängt nur den Fehler selbst ab: Was ein Programm vorher
  falsch geschrieben hat (auch in Kern- oder fremde Daten), bleibt kaputt.
  Nicht abgefangen (weiter Neustart): Fehler in Kern-Code, in geschützten
  Abschnitten (Treiber, Netz, Update), in Unterbrechungen, bei
  abgeschaltetem Flash-Cache, `abort()` (zeigt kaputten Systemzustand an,
  z. B. Heap), Wächter (Watchdog), Stapelüberlauf mit kaputtem Stapelzeiger
  (zweiter Fehler im selben Faden). Hält das Programm beim Fehler eine
  System-Sperre (z. B. einen kritischen Abschnitt), kann das System danach
  hängen – der Wächter startet es dann neu.

- **C1 Shell, zwei Dateien angepasst (24.11.):** `cmd/cmd_lsmod.c` fragte
  die Treiberliste mit Inline-Assembler ab (`int $0x40`, 68.31) – jetzt
  über kos_syscall; ESP32-OS hat keine ladbaren Treiber, lsmod meldet das.
  `cmd/cmd_ver.c` las die CPU-Kennung mit x86-`cpuid` – auf dem RISC-V des
  P4 gibt es das nicht, jetzt fester Text „ESP32-P4 RV“. `shell_api.h`
  (libc.obj): eine Grösse ohne Verweis auf den eigenen, noch
  unvollständigen Typ (gcc/clang lehnen das ab, tcc nicht). Alles andere
  unverändert.
- **C1 kmatrix nicht übernommen (24.11., vom Nutzer entschieden: nicht
  einbauen, eigene „Matrix“ bleibt):** kmatrix steht unter
  GPL-3.0-or-later; die Firmware enthält NetSurf (GPL-2.0-only) – beides in
  einem Abbild verletzt eine der Lizenzen. Ersatz: eigenes Programm
  „Matrix“ (GPL-2.0), das die Konsole genauso nutzt.
- **C1 Konsole ohne Zurückblättern (24.11., behoben 26.12., K210):** console.obj hat einen
  Bildschirmpuffer mit Zurückblättern (Standard 300 Zeilen); hier ist der
  Puffer so gross wie der sichtbare Bereich (80×25). Grund: Touch-Bedienung
  ohne Bildlaufleiste, Speicher. Schliessen des Fensters beendet das
  Programm sofort (im Original meldet console.obj „Fenster zu“ und das
  Programm entscheidet) – sonst bliebe am Touch ein Programm ohne Fenster.
  Ebenso kehrt con_exit(0) (Fenster bleibt mit „[Finished]“) nicht zurück:
  Code danach läuft nicht mehr, das Kreuz beendet das Programm.

- **Batterieanzeige gestrichen (Nutzer 23.11. nachts, bestätigt 24.11.: von mir entschieden):** Akkuanzeige in
  der Taskleiste und Strommessung des Akkus (Teil von P5) entfallen; Standby
  bleibt als C3.
- **Z2 Kamera-App gestrichen (Nutzer 23.11. nachts, bestätigt 24.11.: von mir entschieden):** kein Kameramodul am
  Board; nichts begonnen.

- **O2, ELF-Lader nicht umgesetzt (23.11.):** `espressif/elf_loader` kann
  auf dem P4 Programme von der SD aus dem PSRAM ausführen (geprüft, siehe
  O2). Umgesetzt wird er nicht: Alle geforderten Programme laufen statisch
  eingelinkt (wie Auftrag 7 vorsieht); Nachladen von der SD bräuchte eine
  eigene Bau-Kette für ELF-Programme (ESP-IDF `project_elf`) und eine
  exportierte Tabelle der KolibriOS-Systemfunktionen. Ersatz: statisch
  eingelinkte Programme; der Weg für später steht in O2.
- **S1, Pudding-Panik ohne Home-Taste des Rahmens (23.11., S-Review):**
  Auftrag 13.8 nennt „mit der Home-Taste zurück“. Pudding-Panik hat seit der
  Konsole eine eigene Steuerung (Pause-/Menü-Knopf, der Rahmen zeichnet für
  dieses Spiel keine Home-Taste, `eigene_home_taste`), oben links liegt
  Spielinhalt. Ersatz: der Eintrag „ZUM DESKTOP“ im Hauptmenü des Spiels
  (vorher „ZUR KONSOLE“), am Board per Touch nachgewiesen (S1).
- **S5, Spieldaten per WLAN herunterladen (23.11.):** Der Auftrag lässt
  „von der SD-Karte laden oder per WLAN herunterladen“ zu; umgesetzt ist die
  SD-Karte. Für das Herunterladen fehlt eine Quelle der Rohdateien: die
  Shareware gibt es offiziell nur als Installationsarchiv (Doom 1.9:
  ZIP mit aufgeteilten Installer-Dateien, Quake 1.06: ZIP mit LHA-Archiv),
  das das Gerät nicht entpacken kann; Spiegel mit losen Dateien sind nicht
  offiziell. Ersatz: Hinweis mit Lizenz und Ablageort (S5).
- **S5, Doom-Erststart von der SD am Board (23.11.):** Die Übernahme der WAD
  von der SD auf die interne Partition (`doom_board::wad_laden`) wurde am
  Board nicht erneut ausgelöst – dafür müsste die vorhandene WAD des
  Nutzers auf der internen Partition gelöscht werden (Regel: keine
  Nutzerdaten anfassen). Der Weg ist unverändert seit B0; Quake liest bei
  jedem Start von der SD (S4).
- **A5, Pause im Musikplayer (23.11., A-Review):** Nimmt die Pause die
  ungespielten Frames zurück, während der Audio-Faden gerade einen Block
  mischt, wird dieser Block (höchstens 256 Frames ≈ 12 ms) nach „Weiter“ ein
  zweites Mal gespielt. Ein sperrfreier Ring ohne diese Lücke bräuchte ein
  Quittieren je Block durch den Audio-Faden; für 12 ms in einem seltenen
  Fall bleibt es beim einfachen Ring (Datenstruktur sonst korrekt, siehe
  Review).
- **B8, markierter Bereich am Board (23.11.):** Markieren und Kopieren geht
  (Text landet in der Zwischenablage des Systems, „Text kopiert“). Am Board
  reicht die Markierung aber vom Seitenanfang bis zur Stelle, an der der
  Finger aufsetzte, statt entlang des Fingers. Die Ereignisse an NetSurf
  stimmen (Log: Drücken bei 30,179, Bewegung bis 195,179, Loslassen); am PC
  markiert dieselbe Folge genau die Zeile (PC-Test `text_kopieren`, auch mit
  vorherigem Tippen auf die Titelleiste). Ursache noch nicht gefunden; in
  B10 nicht behoben (dort gingen die Abstürze und leeren Seiten vor) –
  bleibt offen.

- **P2, Bildbetrachter mit 8 statt 12 MB (23.11., O4):** Im
  Abnahme-Durchlauf startete der Bildbetrachter aus dem Dateimanager nicht
  mehr (12 MB Heap, frei waren neben Dateimanager und Diensten ~11,8 MB;
  der Dateimanager meldete fälschlich „bildbetrachter fehlt“). Jetzt 8 MB
  Heap; vor dem Dekodieren prüft er, ob Datei und Bild hineinpassen, und
  meldet sonst „Bild zu gross für den freien Speicher“ (vorher beendete ein
  zu grosses Bild ihn mit „Speicher voll“). Grösste Bilder damit knapp
  0,85 MP (das Bild doppelt plus 1 MB müssen im Heap frei sein); die
  Formatgrenze 2,1 MP bleibt. Seit 23.11. (Nachtrag P2) gilt das nur noch
  für GIF und BMP: grössere JPEG/PNG werden beim Dekodieren verkleinert
  (bis 48 MP am Board nachgewiesen); progressive JPEG brauchen mehr
  Speicher (12 MP gehen, 48 MP werden mit „Bild zu gross“ abgelehnt).
  Der Dateimanager nennt den wahren Grund eines Startfehlers.
- **B7, Grenzen der Web-Funktionen (23.11.):** Was NetSurf 3.11 von sich
  aus nicht kann und für B7 nicht nachgebaut wurde:
  - `load` kommt am Ende der Umwandlung, nicht erst nach allen Bildern
    (NetSurf lädt Bilder danach weiter); DOMContentLoaded kommt richtig
    früh.
  - fetch/XMLHttpRequest nur mit GET, HEAD und POST (NetSurfs Abruf kennt
    keine anderen Methoden; andere → TypeError), kein synchrones XHR, von
    den Antwortköpfen nur Content-Type. Eigene Anfrageköpfe (headers bei
    fetch, setRequestHeader) schickt NetSurfs Abruf nicht mit, ein
    POST-Rumpf geht immer als application/x-www-form-urlencoded (JSON-POSTs
    also mit falschem Typ). Cookies gehen immer mit (credentials lässt sich
    nicht abstellen) – darum liest eine Seite fremde Antworten nur mit
    genauer Freigabe ihrer Herkunft und Access-Control-Allow-Credentials.
  - In iframes beziehen sich innerWidth/innerHeight, Rollen und
    history.go(0) auf das Hauptfenster.
  - `history.pushState`/`replaceState` merken nur den Zustand; die Adresse
    ändert sich nicht, `popstate` kommt nicht (NetSurf kennt keine Adresse
    ohne Laden). back/forward/go/length gehen über NetSurfs Verlauf; eine
    Seite steht dort erst, wenn sie fertig geladen ist.
  - `getComputedStyle` liefert display, visibility, position, color,
    background-color, font-size, width und height aus NetSurf, alle übrigen
    Eigenschaften nur aus dem style-Attribut.
  - `change` kommt bei Kästchen, Optionsfeldern und Auswahllisten, bei
    Textfeldern nicht (dort `input` je Zeichen und `submit`); NetSurfs
    Felder haben keinen Platz für den Wert beim Fokuswechsel. Ein
    abgebrochener Klick auf ein Optionsfeld wird nicht zurückgenommen
    (Kästchen schon). `focus`/`blur` kommen nur von focus()/blur() aus
    Skripten, nicht beim Antippen.
  - sessionStorage gilt je Seite (nicht je Tab), `print()` meldet nur
    „kein Drucker“ (ESP32-OS hat keinen Druckdienst), Elemente sind nicht
    über ihre id als globale Variablen erreichbar.
  Ersatz: keiner nötig für die geforderten Punkte (DOM, Ereignisse, Timer,
  fetch/XHR, localStorage, Speichergrenze); die Liste ist der Stand für
  spätere Arbeit.

- **B5, Scrollen mit 30 Bildern/s nicht erreicht (23.11.):** Gefordert
  (Nutzer, Nacht 23.11.) waren mindestens 30 Bilder/s beim Wischen.
  Erreicht: ~12 Bilder/s im Wikipedia-Artikel (vorher 2–4), gemessen je
  Wischbewegung am Board. Warum: Bei jedem Bild muss der sichtbare Teil der
  Seite (630 × 210 Bildpunkte, 265 KB) im PSRAM verschoben werden; das
  kostet mit der CPU 22–36 ms – auch mit memcpy statt memmove, weil die
  Anzeige-Kette (Skalieren 640×360 → 1280×720, Ausgabe 55 Hz) den PSRAM
  gleichzeitig stark belastet. Versuch mit dem DMA-Kopierer (GDMA,
  esp_async_memcpy, in Bändern ganzer Zeilen): die Übertragungen in den
  PSRAM wurden nicht fertig gemeldet, der Kopierer lehnte nach wenigen
  Bändern alles ab → wieder entfernt. Nach ~2 Stunden nach den Regeln der
  Nacht übersprungen. Ersatz: alle gefundenen Bremsen sind behoben (siehe
  B5). Weg zu 30 Bildern/s: NetSurf direkt in den Fensterpuffer des Kerns
  zeichnen lassen (spart eine volle Kopie je Bild) und das Verschieben über
  die PPA-Einheit (2D-DMA) statt der CPU – je ein eigener Kern-Eingriff.
  **Erledigt mit O1 (23.11.): 32,2 Bilder/s** – die Ursache war eine andere
  (die Anzeige liess beim Warten auf den PPA keine Programme laufen), siehe
  O1.

- **B2, Rückfallebene ohne JavaScript (22.11.):** Gewünscht war „die Seite
  ohne JavaScript anzeigen“. Automatisch (Zeitgrenze 12 s, JS-Speicher-
  grenze) wird JavaScript an Ort und Stelle abgeschaltet statt die Seite
  neu zu laden – am Board passten die alte Seite (mit JS) und die neu
  geladene zusammen nicht in den 10-MB-Heap (gemessen: 10,3 MB → Fehler-
  seite). Folge: `<noscript>`-Inhalte erscheinen dabei nicht. Der Knopf
  „Ohne JS“ lädt die Seite wirklich ohne JavaScript neu (dann mit
  `<noscript>`). JS-Speichergrenze am Board 2 MB statt 4 MB.
  **Seit B10 (23.11.) aufgehoben:** Die automatische Rückfallebene lädt die
  Seite jetzt ohne JavaScript neu (wie der Knopf) – im 20-Seiten-Test blieben
  viele Seiten nach dem Abschalten an Ort und Stelle leer. Möglich, weil jedes
  Dokument jetzt eine eigene JS-Laufzeit (2 MB) hat.

- **K1 Beenden von aussen ist in K1 kooperativ:** Ein Programm endet bei
  seiner nächsten Systemfunktion. Zwangsweises Beenden hängender Programme
  ist Pflicht in A6 (Vorgabe Nutzer).
- **K1 Absturzschutz gilt für Rust-Paniken und Speicher voll,** nicht für
  CPU-Ausnahmen (z. B. Zugriffsfehler in C-Code): diese starten das Board
  neu. Warum: gemeinsamer Adressraum ohne MMU-Schutz (Auftrag 7). Ersatz:
  D12 – Neustart in den Desktop mit Meldung, welches Programm abstürzte.
- **K2 → K6: Funktionen 70/80 (Dateien) und 68.27 (Datei laden)** werden mit
  dem Dateisystem in K6 umgesetzt und dort nachgewiesen. Warum: Sie hängen an
  der Pfadabbildung (SD, interne Partition), die K6 festlegt; so entsteht
  kein doppelter Code.
- **K2 Mauszeiger-Funktionen 37.4–37.8:** mit D10 umgesetzt; der Zeiger ist
  nur im Touchpad-Modus sichtbar (sonst gibt es bei Touch keinen Zeiger).
- **K2 Gesamtumfang 18/26/48/68:** umgesetzt sind 18.2/3/7/13/16/17/18/21,
  26.9/10, 48.0/2/3/4/5/6/7, 68.12/13/20. Weitere Unterfunktionen (z. B.
  18.25 „immer oben“ für die Taskleiste, 48.8 Skin laden, 68.19 DLL laden)
  kommen mit dem Punkt, der sie braucht (D1, K4, K7), und werden dort
  nachgewiesen.
- **Schrift 8×16 deckt wie im Original nur Codepunkte < 1419 ab** (Latein,
  Griechisch, Kyrillisch); z. B. „–“ und „€“ erscheinen als Kästchen – wie
  in KolibriOS.
- **K3 C-Programme brauchen `-Wno-int-conversion` (GCC 14):** Der Original-
  Header weist Zeiger an `uint32_t`-Felder zu; der Original-Compiler (tcc)
  erlaubt das. Header bleibt unverändert, nur die Warnstufe ist angepasst.
- **K3 C-`malloc`:** in K7 gelöst – der libc-Aufsatz leitet malloc/calloc/
  realloc/free auf Funktion 68 (Programm-Heap) um.
- **K4 Taskleisten-Grafik:** Die KolibriOS-Taskleiste (@taskbar) ist ein
  eigenes Programm; ihr Aussehen kommt aus den Systemfarben `taskbar` /
  `taskbar_text` des Skins (dtp, jetzt geladen) und eigenen Symbolen. Die
  Taskleiste selbst wird mit D1 gebaut und dort nachgewiesen.
- **K4 `.skn` ohne kpack:** Original-Skins im Image sind kpack-gepackt; der
  Kern liest ungepackte `.skn` (wie `skn_bauen.py` sie erzeugt) und lehnt
  gepackte mit Meldung ab. Funktion 48.8 mit Dateipfad kommt mit K6
  (Dateisystem); aus dem Speicher geht sie jetzt (`sys::skin_setzen`).
- **K6 symbolische Verknüpfungen (70.11/70.12):** Die abgebildeten
  Dateisysteme sind FAT; wie der FAT-Treiber von KolibriOS liefern sie
  Code 2 („nicht unterstützt“).
- **K6 Speicher nur im Desktop-Start eingehängt,** solange die Konsole der
  Standard ist (Spiele brauchen den internen RAM); ab D1 immer.
- **D2 Touch-Faktor 2 und alte Programme:** Programme mit festen
  Koordinaten (z. B. basic_gui: Knöpfe bei y = 30) zeichnen in den doppelt
  hohen Kopf (48 px). Entscheid: Faktor 2 bleibt (Kopf/Schliessen ≥ 7 mm
  geht vor); Programmknöpfe liegen im Stapel über den Kopfknöpfen und
  bleiben antippbar. Programme, die 48.4 (Skinhöhe) abfragen, passen sich an.
- **K7 Umfang nach Bedarf:** nicht umgesetzt (kein gewähltes Programm braucht
  sie): box_lib menubar, pict_button, pathview; libimg `img_encode`
  (Speichern) und Exoten-Formate (ICO, TGA, PCX, TIFF …); libini
  `ini_get_shortcut`. Kommen mit dem Programm, das sie braucht.
- **K7 JPEG:** Baseline (auch erweitertes Huffman) wird dekodiert;
  progressive/arithmetische JPEG → Fehler „Format“. Restart-Marker sind
  umgesetzt, aber ungetestet (Pillow erzeugt keine). Bildbetrachter (P2)
  nutzt Hardware-JPEG, Grenzen siehe dort.
- **K7 dialog.c:** Das Original-Beispiel ist nur mit tcc übersetzbar
  (`(rgb_t)uint`-Cast); Ersatz `kolibri/c/test_dialog.c` mit gleichem Ablauf.
- **K7 Umlaute in Textfeldern:** Funktion 2 liefert cp866-Codes (ohne ä ö ü).
  Erweiterung: al = 3 → Unicode in Bits 16–31 (unsere box_lib, Bildschirm-
  tastatur D8). Felder mit UTF-8-Schrift nehmen so alle Zeichen; cp866-Felder
  (ältere Programme) nur cp866-Zeichen – wie im Original.
- **K2-Korrektur (bei K7 gefunden):** Funktion 37.1 rechnet wie der
  KolibriOS-Kern (`gui/mouse.inc`) immer relativ zum Arbeitsbereich.
- **Mehrere C-Programme in einem Binary:** `kolibri/werkzeuge/praefix.py`
  erzeugt Hüllen `c/gen/<name>.c`, die globale Symbole umbenennen
  (Originalquellen bleiben unverändert).
- **D3–D7 Gesten-Zuordnung (Entscheid):** Bewegung in den ersten 300 ms
  ist Wischen (Scrollen); wer in alten Programmen mit gedrückter Taste
  ziehen will (Schieberegler, Markieren), hält 300–600 ms und zieht dann.
  Zoom ist eine ESP32-OS-Erweiterung (`sys::zoom_holen`), KolibriOS kennt
  kein Zoom-Ereignis; alte Programme sehen nur ein Mausereignis.
- **D8 Tastaturtasten senden keine Scancodes** (Bits 16–23 = 0); Programme
  im Scancode-Modus (66.1 = 1) bekommen nur ASCII/Unicode. Alle gewählten
  Programme arbeiten im ASCII-Modus.
- **Systemfenster nehmen die Maus für sich:** Druck über Tastatur, Taskleiste
  oder Kontextmenü (Ebene ≥ 1) erreicht nur dieses Fenster (wie in
  KolibriOS, wo das angeklickte Fenster aktiv würde).
- **Prioritäten am Board:** Programme 3, Anzeige-/Eingabeschleife 5 – ein
  rechnendes Programm kann die Bedienung nicht blockieren.
- **P1 Dateimanager nativ statt portiert:** KolibriOS hat keinen
  Dateimanager in C (KFM/KFar sind FASM, Eolite ist C--) → nach Auftrag 1.5
  selbst im KolibriOS-Stil (Eolite als Vorbild, Originalsymbole). „Öffnen“
  startet Bildbetrachter/Notizen/Musik nach Endung – diese Programme kommen
  mit P2/A1/A5, bis dahin meldet der Dateimanager „… fehlt“. Blättern per
  Wischen (D5) und Bildlaufanzeige, keine eigenen Pfeilknöpfe.
- **P2 Bildbetrachter nativ:** KolibriOS-Bildbetrachter (kiv) ist FASM →
  selbst im KolibriOS-Stil (Auftrag 1.5). Bilder bis 2,1 Megapixel
  (RGBA im 12-MB-Programm-Heap), grössere → Meldung statt Absturz.
  Hardware-JPEG liefert YUV444, RGB rechnet die Software (die
  DMA2D-Farbumrechnung nutzt TV-Bereich und übersättigt, gemessen).
  Progressive JPEGs: Hardware nur Baseline → seit B0b der Software-Dekoder.
- **P3 NTP erst mit WLAN:** Die Uhr wird in P3 von Hand gestellt; der
  NTP-Abgleich braucht das Netz und ist als W3b in Block D eingeplant.
- **P3/P5 Akku nicht messbar:** Die Platine lädt den Akku, misst die
  Spannung aber an keinem GPIO (`firmware/src/board.rs`). Die Akku-Seite
  sagt das; mit einem Spannungsteiler an GPIO 21 (`BATTERY_SUGGESTED`)
  zeigt sie Prozent. Braucht eine Lötarbeit des Nutzers. Entscheid Nutzer
  21.11.: Spannungsteiler wird später eingelötet → dann in `board.rs`
  `BATTERY = Some(BATTERY_SUGGESTED)` setzen, Teiler mit Multimeter
  abgleichen, Akku-Seite und Taskleiste (P5) am Board nachweisen.
- **P3 Einstellungen in einer ini statt im NVS:** `/sys/settings/esp32os.ini`
  auf der internen FAT (KolibriOS-Stil, mit libini); bleibt wie NVS über
  den Neustart erhalten (Nachweis Boot-Log). Ohne Strom steht die Uhr bei
  1970 – dann gilt die zuletzt gesicherte Zeit (alle 10 min, beim Stellen,
  vor „Neustart“), bis NTP sie stellt.
- **P3 Hintergrundbild halb aufgelöst:** gespeichert als 320×180 RGB565
  (115 KB), weil die interne Partition nur 1 MB hat; mehr Platz mit B0.
- **P3 Sprache und offene Fenster:** Beim Umschalten zeichnen alle Fenster
  neu; Fenstertitel der Shell-Dialoge (z. B. Info) wechseln erst beim
  nächsten Öffnen (Funktion 0 übernimmt den Titel nur einmal).
- **P4 WLAN-Schritt mit W3:** Die Ersteinrichtung fragt bis Block D nur
  Sprache, Tastatur und Uhrzeit ab; der WLAN-Schritt kommt mit W3 dazu.
- **P5 wartet auf Nutzer (22.11.):** Aufwachen per PWR-Knopf: unbekannt, ob
  der Knopf an einem GPIO hängt; Entwicklungs-Build `ESP32OS_KNOPFSUCHE=1`
  protokolliert jeden Pegelwechsel – braucht einmal BOOT/PWR drücken.
  Strommessung im Standby: kein Messgerät vorhanden. P5 bleibt bis dahin
  offen; der Rest ist umgesetzt und nachgewiesen.
- **Startmenü: Beispiele unter „Mehr Programme…“ (22.11.):** Am Board hatte
  das Menü mit Bildschirmfoto 11 Einträge und ragte über die Taskleiste;
  Beispielprogramme (Beispiel-GUI, Steuerelemente, Bild-Demo) sind jetzt
  ein Untermenü.
- **B0 vorgezogen (22.11.):** vor Block D statt vor B1 – das WLAN passte
  nicht mehr in die factory-Partition (96 %).
- **B0 Quake-PAK auf der SD:** Mit zwei OTA-Plätzen für ESP32-OS ist im
  Flash kein Platz für die 18,7-MB-PAK; sie liegt auf der SD-Karte unter
  `ESP32-OS/quake/pak0.pak` (passt zu Auftrag 12.8). Quake braucht die SD.
  Am Board 25–28 FPS statt 27,5 (SD-Zugriffe) → in S4 prüfen (PAK in den
  PSRAM laden).
- **B0 Updates nur für ESP32-OS:** Rollback/OTA gilt für esp32os_a/b; Doom-
  und Quake-Programm bleiben eigene Plätze (melden sich ebenfalls als gültig).
- **W1 esp_hosted 3.1.0 als gekürzte lokale Kopie (22.11.):** Die
  Registry-Fassung enthält Beispiele/Tests mit Pfaden über 260 Zeichen; der
  Komponenten-Manager scheitert unter Windows beim Kopieren. Ersatz:
  `werkzeuge/komponenten_holen.py` (feste Version, SHA-256, ohne
  Beispiele/Tests/Doku, nach `C:\ec\v3.1.0\espressif__esp_hosted`),
  eingebunden per `override_path`. 3.x statt 2.x, weil der 3.x-Host laut
  Anleitung auch mit alter C6-Firmware (0.0.6+/1.x/2.x) arbeitet.
- **W7 vor W1 gezogen (22.11.):** Ohne PSRAM-Puffer bekam esp_hosted keinen
  internen DMA-Speicher (19 KB frei nach dem Start der Anzeige) – die
  Antworten des C6 gingen verloren. Die Option heißt in 3.x
  `EH_HOST_PORT_DMA_PREFER_SPIRAM` (nicht `ESP_HOSTED_MEMPOOL_PREFER_SPIRAM`)
  und wirkt auf dem P4 erst mit einer kleinen Anpassung an esp_hosted
  (`komponenten_holen.py`, prüft den Originaltext).
- **W3 PHY-Modus (22.11.):** Die C6-Firmware (0.0.0) kennt die Abfrage des
  ausgehandelten PHY-Modus nicht. „802.11ax (HE)“ im Log kommt darum aus den
  Fähigkeiten des Zugangspunkts (Wi-Fi 6) bei einem C6, der 802.11ax kann –
  das Log sagt das dazu. Mit neuer C6-Firmware (W2) fragt der Treiber den
  ausgehandelten Modus ab.
- **W1 Reserve für das WLAN (22.11.):** Die Bildpuffer nahmen je nach
  Startreihenfolge fast den ganzen internen RAM; dann hing der WLAN-Start
  still. Jetzt lassen sie 64 KB frei (`hw::INTERN_RESERVE`), ein Wächter
  meldet einen hängenden Start nach 15 s. Die Lage der Bildpuffer blieb
  dabei gleich (61/61 KB intern, 40 KB PSRAM).
- **W5 wartet auf W2 (22.11.):** iTWT ist umgesetzt, die C6-Firmware 0.0.0
  kennt die iTWT-Anfrage aber nicht. Mit neuer C6-Firmware erneut prüfen.
- **W2 wartet auf dich (22.11.):** Die C6-Firmware ist 0.0.0; ein Update
  vom P4 aus (OTA über SDIO) gibt es erst ab C6-Firmware 2.6. Mit 0.0.0 geht
  es nur per Kabel am C6 (Nachtregel 3: nicht ohne nachgewiesenen Rückfall).
- **B0b vor U1 gezogen (22.11.):** U1 braucht für den Nachweis ein Release
  auf GitHub (O8, erst mit deinem OK zum Pushen) – wartet also auf dich.
- **W8 eigenes Messwerkzeug statt iperf (22.11.):** Auf dem PC gibt es kein
  iperf; `werkzeuge/durchsatz.py` + `src/durchsatz.rs` messen TCP/UDP in
  beide Richtungen, der PC baut alle Verbindungen auf (keine Firewall-Regel).
  Dabei gefunden: Empfang brach unter Last ab (alte C6-Firmware streamt
  ohne Modus-Meldung) → Anpassung an esp_hosted (dynamische Puffer).
- **W9 http.obj, Funktion 77 (22.11.):** http.obj (HTTP-Client-Bibliothek)
  baue ich nach, sobald ein gewähltes Programm sie braucht (Auftrag 2.4:
  „nur so weit, wie gewählte Programme sie brauchen“) – der Browser bringt
  seinen eigenen Abrufer mit. Funktion 77 ist in KolibriOS Futex/Pipes
  (kein Netzwerk) und kommt mit dem ersten Programm, das sie nutzt.
  `socketpair` (75.10) gibt es mit lwIP nicht (Fehler EOPNOTSUPP).
- **C-Programme: exit() (22.11.):** `exit()` aus einem KolibriOS-C-Programm
  hätte die Host-libc und damit das ganze System beendet; jetzt beendet es
  nur das Programm (Funktion −1, `kos_exit`).
- **W9 Funktion 74/76 teilweise (22.11., Review):** lwIP führt keine Zähler
  je Gerät → 74.6–9/11–16 und 76-Zähler liefern 0; 74.2–4 (Gerät
  zurücksetzen/anhalten/Zeiger) → −1. 76: IPv4-Adresse/Maske/Gateway/DNS
  und die MAC des C6 werden gelesen; Setzen (76.3/5/7/9) → −1, die
  Adressen kommen per DHCP; ARP 76.5.3–7 → −1. Bei TCP gilt ein `bind`
  vor `connect` nicht (std::net verbindet ohne vorheriges Binden; die
  lokale Adresse wählt lwIP).
- **W3 WPA3 (22.11., Review):** Am Board stand nur ein WPA2-Netz zur
  Verfügung (Testnetz); WPA3/SAE ist eingestellt (PWE beide), mit einem
  WPA3-Netz aber nur in der Simulation geprüft.
- **U1, Rückfall ohne defektes Release (23.11.):** Ein absichtlich
  defektes Abbild wird nicht als GitHub-Release veröffentlicht (es stünde
  öffentlich und würde von allen Boards gefunden). Belegt ist der Rückfall
  stattdessen so: Abbilder mit falscher Prüfsumme oder ohne gültigen
  ESP32-Kopf werden nicht installiert (`u1_board_log.txt`), und ein
  installiertes Abbild, das sich nicht als gültig meldet, setzt der
  Bootloader zurück (B0, `ESP32OS_OTA_TEST`).
- **Einstellungen mit 6 statt 12 MB Heap (23.11., U1):** In v1.0 fand
  „Einstellungen“ nach dem Hochfahren keinen 12-MB-Block im PSRAM
  (grösster freier Block 12 288 KB, gebraucht 12 MB + Stapel) → „Start
  einstellungen: Fehler 30“, das Programm öffnet nicht. Jetzt 6 MB;
  Hintergrundbilder lädt `bildbetrachter::laden` passend zum freien
  Speicher (12-MP-Foto: `desktop/tests/hintergrund_gross.rs`). Am Board
  geöffnet (U1-Lauf). Im veröffentlichten v1.0 steckt der Fehler noch –
  Bugfix-Release v1.0.1 nur mit deinem OK. → v1.0.1 veröffentlicht (23.11.).
  Boards mit 1.0 kommen nicht über die Einstellungen an das Update, sie
  brauchen das Kabel (espflash oder Web-Flasher); so steht es im
  Release-Text von 1.0.1. Ausserdem: ein Programm mit
  12 MB direkt beim Start (Entwicklungsweg `ESP32OS_START`) liess die erste
  Bildpuffer-Anforderung des Desktops scheitern (Neustart); mit 6 MB und
  in v1.0 ohne Autostart tritt das nicht auf.
- **U1 wartet auf O8 (22.11.):** Update a→b und der Rückfall mit einem
  defekten Release-Abbild brauchen ein echtes GitHub-Release (Push nur mit
  deinem OK). Flash-Schreiben aus Fäden mit PSRAM-Stapel (alle Programme)
  löste beim OTA ein Assert aus (Abbildprüfung/otadata über mmap) – der
  Schreibteil läuft darum in einem kleinen Task mit internem Stapel.
- **Einstellungen gingen einmal verloren (22.11.):** Ein Absturz des
  (damals fehlerhaften) Update-Tests fiel in das Sichern der Uhrzeit nach
  dem NTP-Abgleich; die ini wurde gekürzt und nicht mehr geschrieben →
  Standardwerte und Ersteinrichtung. Jetzt schreibt libini absturzsicher
  (`.neu`, Gegenprobe, ersetzen; Rückfall beim Laden). Deine Werte am Board
  habe ich wiederhergestellt (Deutsch, Helligkeit 10, Bildschirm aus 120 s,
  Ruhe 300 s, Touchpad aus, Layout CH, Lautstärke 6, Verlauf blau).
- **B1 zurückgestellt, A6 vorgezogen (22.11.):** Der NetSurf-Port (NetSurf
  + libcss, libdom, hubbub, libparserutils, libwapcaplet, libnsutils,
  libnsfb, für RISC-V und die i686-Tests) dauert mehrere Tage und wäre am
  Morgen nur halb fertig und nicht nachweisbar gewesen (Nachtregel 2). A6
  ist von dir ausdrücklich als Pflicht verlangt, hängt nicht am Browser und
  war in der Nacht vollständig nachweisbar. B1 ist der nächste Punkt.
- **A6 Zwangsbeenden nur ausserhalb von Kern und Treibern (22.11.):** Ein
  Faden wird nur angehalten und ausgetragen, wenn er gerade keinen
  Kern-Code und keinen geschützten Abschnitt ausführt (`kern::geschuetzt`:
  WLAN-Suche/Verbinden, Sockets und Namensauflösung, Update, JPEG-Einheit –
  dort hält er Sperren oder Treiber, die nicht dem Programm gehören) und
  die Sperre seines Heaps nicht gesetzt ist. Sonst wird er nicht angefasst
  und es wird erneut versucht; er endet dort meist selbst (blockierende
  Socket-Aufrufe brechen mit `ECONNABORTED` ab, `pruefe_ende` wartet bis
  nach dem geschützten Abschnitt). Bleibt er > 5 s dort, meldet der
  Taskmanager „liess sich nicht anhalten“, das Programm endet beim nächsten
  Systemaufruf. stdout/stderr der C-Programme gehen auf das Debug-Board
  (Funktion 63, im Kern-Abschnitt) statt an die stdout-Sperre der Host-libc
  (sonst stünde nach dem Anhalten mitten in `printf` jede Firmware-Ausgabe).
  Globale Sperren im Desktop (Anwendungen, Haken, Hintergrund) nur noch im
  Kern-Abschnitt. libc-Funktionen mit globalen Sperren (z. B. `localtime`,
  `getenv`) nutzen die C-Programme nicht; kommen sie dazu, müssen sie über
  den Kern laufen. Review-Subagent (22.11.) fand diese Lücken; alle behoben.
  Am PC lassen sich Threads nicht anhalten: Fenster weg, der Thread läuft
  weiter, Meldung „liess sich nicht anhalten“ (PC-Test); echtes Anhalten
  prüft `kern/tests/zwang.rs` (nachgebildetes vTaskSuspend) und das Board.
  Systemdienste („@…“) lassen sich im Taskmanager nicht beenden.
- **B1 „Seite komplett speichern“ fehlt (22.11.):** NetSurfs
  `desktop/save_complete.c` braucht POSIX-Regex, das weder die MSVC-Laufzeit
  (PC-Tests) noch newlib (Board) hat. Das Framebuffer-Frontend bietet diese
  Funktion ohnehin nicht an, und kein anderer Teil ruft sie. Ersatz: keiner
  nötig; kommt sie später dazu, braucht sie eine Regex-Bibliothek.
- **B1 Zeichensätze (22.11.):** NetSurf erwartet iconv. Ersatz: eigener
  iconv auf den Codecs von libparserutils (UTF-8, UTF-16, US-ASCII,
  ISO-8859-x, Windows-125x …) – dieselben Zeichensätze, die NetSurf beim
  HTML-Parsen ohnehin kennt; andere (z. B. Shift_JIS, UTF-16LE als eigener
  Name) werden wie bei iconv mit Fehler abgelehnt.
- **B1 Ressourcen nicht unter /sys/netsurf (22.11.):** Geplant war, die
  Ressourcen (CSS, Messages, Willkommensseiten) beim ersten Start in den
  Flash zu schreiben. Am Board hängte sich das System dabei dreimal auf
  (Watchdog) bzw. stürzte ab (beide Kerne: ein Kern las eine in den
  Speicher abgebildete Flash-Tabelle, der andere lief auf einem
  PSRAM-Stapel, während ≈200 KB geschrieben wurden). Ersatz: Ressourcen
  im Firmware-Abbild, gelesen über das schreibgeschützte Dateisystem
  /nsres – kein Schreiben, immer passend zur Firmware. Die eigentliche
  Ursache (Flash-Schreiben parallel zu abgebildetem Lesen bei Code im
  PSRAM) ist inzwischen gefunden und mit der Flash-Sperre behoben (STATUS
  „Flash-Absturz“); /nsres bleibt trotzdem – schneller Start, kein
  Verschleiss, Ressourcen passen immer zur Firmware.
- **B1 Browser-Heap 10 MB statt 16 MB (22.11.):** Die Firmware ist um
  2,7 MB gewachsen (NetSurf + QuickJS); der Code liegt am Board als Kopie
  im PSRAM (XIP), der leere Desktop lässt 13,5 MB frei. Mit 16 MB starteten
  die Desktop-Dienste nicht mehr (Fehler 30). Folge: Solange der Browser
  läuft (2,1 MB frei), starten grosse Programme wie Einstellungen und
  Bildbetrachter (je 12 MB) nicht. JS-Grenze am Board 4 MB.
- **Z1 PDF-Betrachter, Grenzen (23.11.):** Eigener PDF-Leser
  (`desktop/src/pdf.rs`) statt MuPDF/pdf.js – beide sind für 8 MB Heap und
  ohne Betriebssystem-Unterbau zu gross. Was fehlt, mit Ersatz:
  - Eingebettete Schriften (Type 1, TrueType, CFF) werden nicht
    gerastert: Text erscheint in der Systemschrift (8×16, Unicode über
    ToUnicode/Encoding) an der richtigen Stelle und in der Breite der
    Originalschrift – lesbar, aber ohne Fett/Serifen/Schriftbild.
  - Keine Beschneidungspfade (W/W*), keine Verläufe (sh, Shading-Muster)
    und Muster: Muster-Flächen grau, Verläufe nicht gezeichnet (ohne
    Beschneidung würden sie die Seite überdecken). Transparenzgruppen und
    weiche Masken im Grafikzustand fehlen; feste Deckkraft (ca/CA),
    /SMask, /Mask und Schablonen von Bildern gehen.
  - Bilder mit CCITT-Fax, JBIG2 oder JPEG 2000 (meist Scans) werden nicht
    entpackt: hellgraue Fläche mit Kreuz an ihrer Stelle.
  - Verschlüsselte PDFs öffnen nicht (Meldung).
  - Dateien bis 4 MB (die Datei liegt ganz im Speicher), gezeichnete
    Seite bis 1,2 MP und nur so gross, wie der freie Speicher zulässt
    (dann bleibt der Zoom kleiner); zu wenig Speicher für ein Bild →
    graue Fläche statt Absturz.
  - Keine Textsuche/-auswahl, keine Links, Formulare, Inhaltsverzeichnis.
  - Linienenden/-ecken angenähert (Rechteck je Strecke), Kurven mit 12
    Stücken.
  - Type0-Schriften nur mit Identity-H (2-Byte-Codes): vordefinierte
    CMaps (z. B. UniGB-UCS2-H) und senkrechte Schrift fehlen; ohne
    ToUnicode gilt Code = Unicode.
  - Sonderfarben (Separation/DeviceN) nur mit Typ-2-Funktion exakt, sonst
    Grau nach der Farbmenge; Lab-Farbtabellen (Indexed auf Lab) ungenau.
  - TIFF-Prädiktor 2 nur bei 8 Bit je Komponente; /Decode bei CMYK-JPEGs
    nicht (der Dekoder liefert schon RGB).
  - Review 23.11. (Subagent): Stapelüberlauf bei tief verschachtelten
    Objekten, endlose Auflösung bei Verweisen auf sich selbst, unbegrenzte
    Speicherbelegung (Flate/LZW/RunLength, Prädiktor, /W, CMaps, q-Stapel),
    Überläufe bei riesigen Massen, exponentieller Seitenbaum, Schriften in
    Formularen, Type3-/FontMatrix, geerbte CropBox, TIFF-Prädiktor,
    /Decode bei JPEG – behoben, je ein Test in `pdf.rs`.
- **Z3 Weitere KolibriOS-C-Programme, Auswahl und Grenzen (23.11.):**
  Übernommen werden nur Programme für die libc.obj-Schicht (`sys/ksys.h`,
  clayer), die per Touch bedienbar sind: PasswordGen und TinyHashView
  (Quellen unverändert). Nicht übernommen, mit Grund: flood-it und clicks
  sind C-- (kein C), reversi/2048 brauchen menuetlibc, fridge/qr_tool
  newlib-kos32, graph ist C++ mit eigener Laufzeit, dino und flpybird sind
  nur per Tastatur spielbar, kmatrix braucht die Konsole (console.obj,
  nicht nachgebaut).
  - `@notify` (Ersatz für notify3, eigener Code): Schalter `p`
    (Fortschrittsbalken) fehlt – das Original wird dafür über einen
    eigenen Steuerkanal gefüttert, den kein übernommenes Programm nutzt;
    die Meldung erscheint ohne Balken. Aus demselben Grund schliesst
    Antippen eine Meldung mit `-dc` doch (sonst bliebe sie für immer).
  - TinyHashView ist 665 px breit, der Bildschirm 640: rechts fehlen 25 px
    (die Knöpfe „Copy“/„Compare“ ragen hinein, bleiben antippbar; das
    Programm meldet selbst „Low screen resolution“). Die Quelle bleibt
    unverändert.
  - Beide Programme zeichnen ab der Fensterecke (ohne Flag „relativ“); die
    Titelleiste des ESP32-OS-Skins ist höher als in KolibriOS, daher ist
    ihre oberste Zeile teils verdeckt (PasswordGen: „Password length“,
    TinyHashView: MD5-Zeile) – bedienbar bleibt sie (am Board getippt).
  - TinyHashView setzt den Fokus in sein Hash-Feld: die Bildschirm-
    tastatur geht beim Start auf und deckt das Fenster, bis man „Weg“
    tippt (Verhalten der Tastatur aus B6, gewollt).
- **O8 wartet auf dein OK (23.11.):** Lokal vorbereitet: `VERSION` =
  „1.0 (2026-11-23)“, Release-Paket mit `release_paket.ps1 -Version 1.0`
  gebaut (`-Release`: keine WLAN-Daten, keine Entwicklungs-Schalter, keine
  Spieldaten in den Abbildern, geprüft), Ablage `release/v1.0/` (nicht im
  Repo), Web-Flasher `docs/flasher/`, Release-Text `docs/release/v1.0.md`.
  Veröffentlicht wird erst mit deinem OK (Push-Regeln, CLAUDE.md); offen
  dafür die Lizenzfrage der Abbilder (STATUS „Fragen an dich“). U1
  (Update a→b am Board) folgt dem ersten Release.
