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

- [ ] **N1 Cookie-Fix in urldb.c veröffentlichen** (eingetragen 23.11.2026)
  – die Release-Firmware v1.0 enthält den lokalen Fix, der öffentliche
  Quellcode noch nicht. Der Patch wird veröffentlicht, sobald NetSurf
  geantwortet hat, spätestens am 23.12.2026 (30 Tage). Bis dahin steht im
  Release-Text das schriftliche Angebot „The complete corresponding source
  code, including all patches, is available on request.“ (GPL). Keine
  Details zur Lücke im Repo, in PLAN/STATUS oder Commit-Nachrichten.
  Nachweis: Commit mit dem Patch auf `main`, Release-Text angepasst.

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
- [ ] **Später: drittes Board (Issue #4, Ratty7198)** – ESP32-P4-Core-DEV-KIT
  mit 6,25"-Panel (720×1560) und eigenen Korrekturen; nach PR #3 prüfen, ob
  es sich als weitere Board-Wahl wie beim Guition einfügen lässt.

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
- [ ] **Y6 WLAN-Passwörter unverschlüsselt im Flash** – echte Abhilfe
  (Flash- oder NVS-Verschlüsselung) brennt eFuses, nicht umkehrbar: nur mit
  ausdrücklichem OK des Nutzers. Nutzer 12.12.: „Nein, nichts brennen“ –
  keine eFuses; Punkt bleibt mit dieser Begründung offen, Hinweis bleibt im
  Release-Text.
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
- [ ] **Y8 Hardwaregrenzen** – kein Akku-Messchip (nur optional über einen
  Spannungsteiler, vorhanden), keine Kamera (kein Modul am Board, Z2), C6
  behält die Werksfirmware (C6 nie flashen). Ohne neue Hardware bzw. ohne OK
  nicht behebbar – im Release-Text bleibt der Hinweis.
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

## Abweichungen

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
- **C1 Konsole ohne Zurückblättern (24.11.):** console.obj hat einen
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
