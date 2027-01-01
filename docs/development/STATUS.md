# STATUS – ESP32-OS

Stand: 25.12.2026 (neuester Eintrag direkt unten) – **Gesamtauftrag 24.11.** (ersetzt den vom 23.11.
nachts): Teil A erledigt (v1.0.2 veröffentlicht), Teil B Browser, Teil C
v1.1 (Konsole, WLAN 6, Standby), Teil D Vorsprung (Absturzschutz,
Dateimanager, Shell, Medienplayer, App-Store); nach B, C, D je eine
Stabilitätsrunde und ein Release-Vorschlag. Plan: PLAN.md, „Gesamtauftrag
24.11.“ und Abschnitte I–L.
Repo: dieser Ordner, Branch `esp32-os`; öffentlich wird nur `main`
gepflegt (eigener Anfangscommit, siehe CLAUDE.md).

## 25.12. nachts – H4/H5: Kacheln, zwei Ebenen, Browser nativ

- Der Nutzer will volles Tempo bis Samstag, 26.12., 13:00: drei Helfer
  arbeiten gleichzeitig (Scrollen im Kern in `wt_d`, Durchgang System in
  `wt_b`, Durchgang Programme in `wt_c`), alle ab `163a7eaa`.
- Bildausgabe: zwei nie unterbrochene DMA-Ketten (holen und bringen), gemessen
  12,95 ms je Vollbild am Waveshare; Übergänge holen das zweite Bild
  mit und mischen nur noch im internen RAM; grosse Flächen blenden in
  Achtel- statt Viertelstufen.
- Firmware mit dem nativen Browser liess sich nicht linken
  (`rust_eh_personality` fehlt): Auslöser waren `extern "C-unwind"`-Zeiger als
  Rückruf; jetzt `extern "C"` (laufen im Kern-Abschnitt, dort endet kein
  Programm).
- Waveshare neu gesichert und zweimal gleich gelesen
  (`sicherung/waveshare_20261224f`).
- 25.12. 03:10: Messung k5 (beide Boards, 0 Abstürze): Guition 80, Waveshare
  572 ausgelassene Bilder. Ursachen gefunden und im Arbeitsbaum behoben
  (`wt_h`): Rollen legte zwei Bilder mit der CPU übereinander; die Bildausgabe
  kopierte und verglich nach einem Tipp ganze Fensterbilder; ein Fenster blieb
  unter dem Finger stehen, während sein Programm malte. Messung k6 läuft auf
  beiden Boards zugleich (`beide.sh`). Einzelheiten: `NATIV.md`.
- 25.12. 03:50: Messungen k6 und k7 (je 7 min, rund 155 Abläufe, 0
  Abstürze): Waveshare 312, dann 153 ausgelassene Bilder; Guition 5, dann 3.
  Planen läuft jetzt neben dem Zeichnen, Mischen als Vektorbefehl in Feldern.
  Selten gebrauchte Teile von ESP-IDF sind auf Grösse übersetzt (50 KB
  weniger Abbild). Unabhängige Prüfung der Bildausgabe: elf Fehler gefunden und
  behoben (mögliche Hänger beim Drehen und Minimieren, Bildreste, doppelt
  freigegebene DMA-Kanäle). Nächste Messung: k8.
- 25.12. 04:35: k8 und k9 gemessen (0 Abstürze). Waveshare 169, dann 109
  ausgelassene Bilder von 5333, Guition 4 von 4486. Ursache beim Schliessen:
  Der Kern zeichnete das Fenster, dessen altes Bild zuerst stehen bleibt,
  noch dreimal ganz; behoben im Arbeitsbaum (`b9cf3f02`). Dabei gefunden:
  Beim Seitenwechsel rechneten Kacheln am Rand der Kante mit einer anderen
  Deckung (schmale Streifen); behoben, mit Test. Stand des Arbeitsbaums mit
  allen Helferarbeiten: `4478e6bc`. Nächste Messung: k10.
- 25.12. 05:00: k10 gemessen: Waveshare 28 ausgelassene Bilder in 153
  Abläufen (vorher 109), Guition 3; Öffnen, Schliessen, Menüs, Seitenwechsel
  und fast alle Fensterzüge am Waveshare 0. Übrig: App-Store rollen (13),
  Kalender ziehen (6), je eins beim Rollen. Sieben Helfer arbeiten: Rollen im
  Kern, Animationen im Bildtakt, Startzeit, Speicher am Waveshare (Browser und
  Bildbetrachter starten dort nicht), Programme, sofortige Antwort beim
  Antippen, Dauertests. Als Nächstes: Fotos aller Bildschirme, dann k11.
- 25.12. 06:05: k11 gemessen (0 Abstürze): **Guition 0 ausgelassene Bilder**
  von 4558 in 159 Abläufen (Ausgangswert 1299), Waveshare 23 von 5701 (2696).
  Start: Desktop nach 720 ms (vorher 1440) bzw. 518 ms. Übrig am Waveshare:
  App-Store rollen und das erste Bild beim Ziehen grosser Fenster; dafür
  zeichnet das Rollen nun nur noch, wo vorher oder nachher etwas steht. Der
  Browser startet am Waveshare weiter nicht. Gemeinsamer Stand aller Helfer:
  Arbeitsbaum `wt_h`. Nächste Messung: k12.
- 25.12. 06:55: k12 am Guition: wieder 0 ausgelassene Bilder (4378 in 155
  Abläufen), 0 Abstürze, Flash läuft mit 80 MHz. Das Abbild fürs Waveshare war
  24 KB zu gross; selten gebrauchter Code ist jetzt auf Grösse übersetzt.
  Zusammengeführt (Ref `refs/lokal/basis`, Arbeitsbaum `wt_l`): Vorrat beim
  Fensterziehen, Antippen mit sofortiger Antwort, Fensterbilder packen bei
  knappem Speicher (Browser am Waveshare), Nachrichten, Wetter und Radio laden
  nebenher, Spiele in Displaypunkten, Animationen der kleinen Spiele in jedem
  Bild, volle Höhe am Guition, Passwörter, Tastatur schliesst mit dem Fenster.
  Als Nächstes: k13 auf beiden Boards, dann Spiele messen.
- 25.12. 07:20: **k13 fand nicht statt**: Das Abbild war auf beiden Boards zu
  gross (Waveshare 6 310 368 von höchstens 6 225 920 Byte, Guition 6 134 976
  von 6 094 848). Das eigene Sortieren und Zahlenlesen sparte weniger, als die
  neuen Animationen brauchen. Zwei weitere Wege, beide in `refs/lokal/k14`:
  kurze Befehle „Zcb“ für Rust und C (Datenblatt ESP32-P4 v1.3, 4.1.1.1) und die
  Standardbibliothek auf Grösse. Berichtigung: Das zweite galt hier als
  wirkungslos, weil Cargo „did not match any packages“ warnt. Am Compileraufruf
  nachgesehen (`cargo build -v`), kommt `opt-level=s` bei `core`, `alloc` und
  `std` sehr wohl an. Zusammen brachten beide nur 21 KB (6 289 360 Byte,
  allerdings schon mit dem neuen Blättern darin).
- 25.12. 07:45: **Abbild 110 KB kleiner, passt wieder** (Waveshare 6 179 664
  Byte, 46 KB Luft): Rust liess den Linker Aufrufe nicht kürzen
  (`+relax` in `firmware/.cargo/config.toml`), 25 515 Aufrufe waren 8 statt 4
  Byte lang; nachgezählt sind es jetzt 0. Weitere Reserve, falls nötig: 49 818
  Aufrufe gehen weiter als 1 MB, die Hälfte davon zu den gemeinsamen Routinen
  zum Sichern der Register. Lägen die in der Mitte des Codes, wären viele kurz.
  Messungen laufen ohne Aufsicht: `kette14.sh` (k15, zweiter Ablauf, unter
  Last), dann `kette16.sh` (k16 mit Bildern/PDF am Finger, Reglern, Meldungen
  und fünf Fehlern bei Speichernot; danach die Spiele am Guition).
- 25.12. 08:00: k15 am Waveshare gemessen (0 Abstürze, der **Browser startet
  dort erstmals**, mit 8,7 MB): 205 von 5760 Bildern ausgelassen, schlechter
  als k11 (23 von 5701). Davon neu: Blättern im Kalender 75 (das
  Zusammensetzen der zwei Seiten kostet bis 80 ms je Bild), Ziehen, Öffnen und
  Schliessen von PDF, Bildbetrachter und Browser 120 (Speichernot, zum Teil
  liefen sie vorher gar nicht). Die übrigen 10: App-Store ziehen 6, Start 2,
  Wetter und Sudoku je 1. Gefunden und im Stand k16
  behoben: Der abgelegte Schreibtisch wurde je Zeile immer ab dem linken Rand
  gelesen (`gepackt.rs`, jetzt mit Verzeichnis). Start 3014 statt 720 ms:
  Der grössere Programmspeicher liess der JPEG-Einheit keinen Block für das
  Hintergrundbild, die Software brauchte 2,7 s (behoben: Puffer aus dem
  Programmspeicher). Offen: Kalender (Helfer g).
- 25.12. 08:20: k15 am Guition: 30 von 4496 Bildern ausgelassen, alle im
  Kalender. Fensterwechsel und Übersicht: Guition 10 von 818, Waveshare 45 von
  701 (längste Bildarbeit 180,5 ms). Ursache: Rahmen wurden unter der Sperre
  der Fensterwelt gezeichnet. Behoben (3958f6f5, 1f23dc4a im Arbeitsbaum,
  Kerntests grün). `schau_8` war ein echter Fehler (Seite blieb um 2 Punkte versetzt
  stehen), behoben. Neu im Stand k16: weiche Ränder mit Vektorbefehlen, echtes
  Rauschen vom Start für Passwörter und Schlüssel, PDF und Bilder am Finger,
  Regler und Musik in vollem Takt, fünf Fehler bei Speichernot. Der Commit
  „Browser: Seite bis an den Rand“ wartet noch auf eine Korrektur (Helfer f).
- 25.12. 09:45: neues Ziel des Nutzers (ganzes System High-End, selbst
  arbeiten statt vieler Helfer, 5-Stunden-Limit einteilen, am Ende 30 Minuten
  Stresstest). k16 und k17 gemessen (derselbe Code, 1f23dc4a), 0 Abstürze.
  Waveshare 133 und 135 von rund 5830 ausgelassen (k15: 205), Start wieder
  0,79 s (k15: 3,01 s), PDF 0 (34). Offen dort: Kalender 64–68, Browser und
  Bildbetrachter am Titel ziehen je 20–22, deren Öffnen/Schliessen 2–8,
  App-Store 4–9 (die Vektorbefehle für die weichen Ränder rechnen 4-mal so
  schnell, brachten dort aber nichts Messbares). Guition 39 und 36 von 4487,
  bis auf 1 alle im Kalender. Der Fensterwechsel (zweiter Ablauf) ist noch
  nicht nachgemessen. Desktop-Tests: 56 grün, `einmal_offen` rot (zu klären:
  Fensterwechsel-Änderung oder wacklig). Abbild Waveshare 6 210 432 von
  6 225 920 Byte: nur noch 15 KB Reserve.
- Entscheidung: Programme, deren Fenster gerade gezogen wird, malen erst nach
  dem Loslassen (höchstens 3 s später), statt das Fenster anzuhalten.
- 25.12. 11:00: **kritischer Durchgang** durch alle Programme und
  Einstellungen: 68 Funde (K01–K68 in PLAN.md), 28 behoben und getestet
  (Arbeitsbaum `wt_l`, 65ba6c5a), der Rest bei fünf Helfern. WLAN-Helfer
  übernommen (16 Commits). Entscheide: „Sperren nach X“ sperrt nach X, nicht
  mehr, sobald der Bildschirm ausgeht. Für eine vergessene PIN gibt es keinen
  Umweg über die SD-Karte (das wäre eine Hintertür), nur den Hinweis auf das
  Neuaufspielen. „Gerät zurücksetzen“ löscht alles ausser Doom-WAD und
  Quake-PAK. Update startet nicht mehr von selbst neu.
- Zuverlässigkeit dazu: SD-Karte im Betrieb suchen, Neustart nach 90 s ohne
  Bild mit Erklärung, Meldung bei neu angelegtem Speicher, beschädigte
  Einstellungsdatei blockiert das Speichern nicht mehr. Ohne SD-Karte an
  beiden Boards lässt sich das Einhängen im Betrieb nur ohne Karte prüfen.
- k18 (Netz mit Priorität 4): Download am Waveshare 126 statt 398 ausgelassene
  Bilder.
- k19 (4919fbaf, 11:35): Abbild 6 170 128 Byte, passt mit 55 KB Reserve.
  Guition 37 ausgelassene von 4497 Bildern (k17: 36), 36 davon beim Blättern
  im Kalender; zu spät 28 statt 39, Listen im App-Store und in den Nachrichten
  folgen jetzt nach 2 Bildern. Waveshare 265 von 5767 (k17: 135): Der
  Bildbetrachter endete mit „Speicher voll“, die Meldung blieb stehen, und
  jedes Fenster darunter kostete 2 ms mehr je Bild.
- Ursache gefunden (Bisect: 8ab1b30f, Verzeichnis der abgelegten Bilder) und
  behoben (738174df): Der Programmstart prüfte nur den grössten Block, das
  Fenster danach auch den gesamten freien Platz. Test speicher_waveshare
  wieder grün.
- Übernommen: Blättern per DMA (a23fae26, 0b15ce3c, 3c12477c), kleine Spiele
  mit angefangenen Partien (212c364b), WLAN-Rest (d4a2d67f). Die Liste der
  NetSurf-Quellen in C:\ns zeigte seit 08:39 auf einen Helferbaum: k19 hat
  dessen Browser-Anbindung. Helfer benutzen jetzt `NETSURF_QUELLEN`
  C:\nr12\3.11; vor k20 wird die Liste neu erzeugt.
- 11:45: Grosse Spiele übernommen (1c35f54b, 515c2777): Doom und Quake gehen
  nach der Home-Taste angehalten weiter, Helligkeit und Lautstärke des Geräts
  gelten auch dort, bei dunklem Schirm stehen sie. Offen: die beiden Tests
  weiterspielen mit WAD und PAK (Hauptbaum), Firmware am Guition.
- Überlauf im neuen Blättern gefunden und behoben (cb6f1687): Eine Seite ohne Bogen
  rechnete mit einem leeren Ausschnitt.
- Stresstest fertig: werkzeuge/board/stress_ablauf.py, Runden von knapp zwei
  Minuten, 30 Minuten in 7 KB (Autopilot: !runden, !vorn).
- 12:00: Dateien und Werkzeuge übernommen (17 Punkte, 1a3aab38 bis 8990381b),
  18 Testprogramme grün, alle 27 neuen Bilder angesehen. Doom und Quake gehen
  mit echten Spieldaten nach der Home-Taste weiter (Test weiterspielen).
- k19 unter Download-Last: Waveshare 121 von 1107 Bildern ausgelassen (k17:
  398 von 834), Guition 31 von 913 (119 von 844). Neu (d513379a): Der
  WLAN-Treiber holt Pakete erst nach dem Bild ab; Messung last20 folgt.
- Messfehler gefunden (735776d4): Im Autopilot war der Schwung abgeschaltet,
  Ausrollen und Gummiband der Listen waren nie gemessen. Ab k20 zählen sie mit,
  die Zahlen sind mit k19 darum nur für die übrigen Abläufe vergleichbar.
- k20 (735776d4, 12:21): Guition 1 von 4988 Bildern ausgelassen (k19: 37),
  Waveshare 84 von 6458 (k19: 265, k17: 135), je 0 Abstürze. Die Listen in
  Einstellungen und Dateien rollen auch beim Ausrollen ohne Lücke.
- Ursache der meisten übrigen Ausfälle am Waveshare: Das Glas des Fensters
  entstand bei jedem Wischen neu (100 bis 240 ms) und in jeder Lücke in jedem
  Bild noch einmal. Neu liegt es einmal für den ganzen Schirm fertig im Pool
  (kern/src/glasbild.rs); die Taskleiste rechnet es im Leerlauf.
- Zweite Ursache (Browser, PDF, Bilder): Der abgelegte Schreibtisch lag in
  ganzen Zeilen, je Kachel las die CPU quer durch den Speicher (bis 33 ms je
  Bild). Er liegt jetzt in Feldern von 16 × 16 Punkten.
- 13:10, in wt_l übernommen (5e54bca1 und danach): Glas des Fensters einmal
  fertig im Pool, Schreibtisch in Feldern, neun Browser-Commits (Downloads,
  Adressfeld, seitliches Schieben, Auswahllisten, 100 %, Verlauf löschen,
  Startseite, RSS), Hintergrundbild rückt im Pool beiseite (b17a00fa: Browser
  startet auch nach einem Wechsel hell/dunkel), Eingabefelder und Reiter
  leuchten sofort (a94d6427, Test reaktion über 41 Programme).
- Unabhängige Prüfung des Diffs 1f23dc4a..06d5ed1c durch fünf Leser: 28
  Befunde. 22 davon ausserhalb des Browsers, alle behoben (eada6f88), darunter
  Neustart ins Spiel ohne Sichern, „Dateien“ hing beim Wechsel hell/dunkel
  während des Kopierens, Quake verlor den Stand. Neuer Test neustart; ohne die
  Behebung sind neustart und dateimanager rot. Sechs im Browser stehen offen
  (Kommentare in CSS-Variablen, helles Design im hellen System, color-scheme,
  Ordnerliste dunkel, Neuladen trotz angekreuzter Kästchen).
- Kein Riss beim Blättern: Der Test blaettern war unter Volllast rot, weil ein
  Programm sein Fenster gerade gesperrt hielt; die Ausgabe zeigt dann ein Bild
  lang den alten Stand. Der Test unterscheidet das jetzt (30 von 30 grün).
- k21 (06d5ed1c, wie k20 mit Zeilen SPAET): Waveshare 91 von 6463, Guition 1
  von 4989 ausgelassen. Unter Download (last20): Waveshare 103 von 1428,
  Guition 31 von 931.
- GitHub: neue Kommentare in den Pull Requests 8 und 14 beantwortet (vom
  Nutzer freigegeben). Beides nur hinter einem gemeinsamen Bau-Schalter für
  Entwickler, nie in Releases. Warten auf erni4711.
- desktop/tests/blaettern bei Mass 5 ist mit der neuen Unterscheidung
  dreimal von drei grün; der schnellere Blättern-Patch bleibt als Reserve
  liegen, der Kalender braucht ihn nicht mehr.
- k22 (5e54bca1): Guition 1 von 4995 Bildern ausgelassen, Waveshare 88 von
  6508. Kalender beim Blättern 2 statt 19, Browser 3 statt 7. Schlechter: alle
  Listen am Waveshare 1 bis 2 ms je Bild langsamer (App-Store 41 statt 28).
  Ursache: Das Glasbild liegt am Schirm ausgerichtet, die Stücke beginnen an
  den Spalten des Fensters; der Ring schreibt sich den Grund jetzt einmal
  passend ab (1e6ae855).
- Einstellungen, Speicher, Titel (16 ausgelassen): Zwischen zwei Zügen am
  Titel begann das Programm neu zu zeichnen, das Fenster blieb stehen. Es
  wartet nun auch beim Nachfassen (90fca3f0).
- Nachrichten: Tagesschau ohne zwei Umleitungen, rund 1,2 s schneller
  (d09c0c52). Messung zählt nur noch Änderungen am berührten Fenster
  (a0106c1f).
- Noch offen am Waveshare: „einstellungen style ziehen“ antwortet beim ersten
  Wischen nach 6 bis 7 Bildwechseln (vermutlich malt das Programm gerade eine
  Vorschau, `motiv_erneuern`, während das Fensterbild wandert); „appstore
  titel“ erstes Bild 44 ms (der Ring faltet sich ins Fenster, wenn man es
  gleich nach dem Rollen zieht).
- Zweiter Ablauf von k22: Waveshare 9 von 703, Guition 5 ausgelassen, 0
  Abstürze. Neuer grösster Fund (K75): Die Karten der App-Übersicht fuhren am
  Waveshare nur mit rund 11 Bildern je Sekunde. Seither verkleinert sie der
  Compositor selbst (`kern/src/vorschau.rs` `stellen`, `Karten`), in wt_l,
  noch nicht committet und nicht am Board gemessen.
- Glas mit Glanz (Leiste, Seitenleiste, Menü, Übersicht) rechnete jede Zeile
  neu; jetzt nur noch jede vierte bzw. achte (`glas::toenen`, wt_l). Vorher/
  nachher misst `!messen` am Ende des zweiten Ablaufs.
- k23 baute erst nicht: überflüssiges `pub` in `store.rs`, behoben (e391d80d).
  Alle Commits aus wt_m bis dahin sind in wt_l.
- In wt_m, noch nicht committet: Vorschauen im Stil warten, solange ein Finger
  auf der Seite liegt (K73). Test einstellungen grün.
- Bereit als Änderung, noch nicht eingebaut (Notizordner): Schlange zeichnet
  beim Start nur den Satz neu statt alles (pg7.py), Messung trennt Warten und
  Zeichnen (pg8.py; Anlass: Der Grund der Tastatur braucht am Guition 54 bis
  92 ms, gerechnet wären 5).
- **k23 am Board (e391d80d):** Waveshare 44 statt 88 ausgelassene Bilder von
  6417 (App-Store 46 → 11, Speicher 16 → 0), Guition 1 von 4981; zweiter
  Ablauf 6 von 688 bzw. 0 von 1072. 0 Abstürze, 0 SDIO-Fehler.
- **App-Übersicht:** Der Zufallstest fand zwei echte Fehler des neuen Wegs:
  eine Geisterkarte über dem nächsten Programm im selben Platz, und ein Loch,
  wenn ein Fenster kurz nur ein leeres Ersatzbild hat. Beide behoben (Test
  `karten_weg`), Zufallstest in drei Massstäben mit fünf Saaten grün.
- **Tipp verschluckt:** Rollte eine Liste noch aus, hielt jede Berührung im
  selben Fenster sie nur an, auch auf Reitern und Knöpfen daneben. Am
  Waveshare ging so in den Nachrichten der Wechsel auf den zweiten Feed
  verloren. Jetzt gilt der Tipp (Test `tipp_neben_liste`).
- **Neue Messgrösse „gebremst“:** Fehlen einer schnell gerollten Liste die
  nächsten Zeilen, wird sie langsamer, ohne dass ein Bild als ausgelassen
  zählt. `MESSUNG` nennt jetzt, wie viele Bilder lang das so war.
- Rollen zeichnet nur noch die Streifen neu, in denen etwas steht oder stand;
  die Karte am Finger setzt in der Übersicht auch der Compositor (geglättet);
  der gepackte Schreibtisch liegt in dichten Feldern Punkt für Punkt da
  (Anlass: Browser, Bild- und PDF-Betrachter schliessen mit 30 bis 47 ms je
  Bild). Die ersten zwei misst k24, das dritte k25.
- K74 (Titel greifen gleich nach dem Rollen, einmal rund 30 ms): Den Inhalt
  mitwandern zu lassen wäre teurer, weil dann jedes Bild beim Ziehen zwei
  Quellen braucht. Der Weg ist, `r.zeichnen` selbst schneller zu machen (DMA
  für den Grund, zwei Kerne).
- **Öffnen gemessen (k23, vom Start des Fadens bis zum ersten fertigen
  Bild):** Waveshare meist 105 bis 180 ms, Guition 66 bis 120. Ausreisser am
  Waveshare: Bildbetrachter 466, Info 317, Notizen 268, Zahlenschieber 248,
  Radio 227. Rund 93 ms davon ist bei allen dasselbe: Fenster anlegen und mit
  Glas füllen. In wt_m (noch nicht am Board): Liegt der Finger auf einem
  Symbol, füllt der Desktop oder das Startmenü dieses Fenster schon
  (`vorrat.rs`, Test `oeffnen`).
- Fenster am Titel ziehen, Rechnung für den Waveshare: 12,7 ms braucht allein
  das Holen, Drehen und Bringen des ganzen Bilds, 15,14 ms sind Platz. Bei
  Browser und Bildbetrachter kommen 1,7 bis 2,2 ms je Kern für das Auspacken
  des Schreibtischs dazu; das nimmt der Commit 9fa5183a (k25) weg.
- Notizen: Der erste Tastendruck zeichnet nur noch Text und Titel statt des
  ganzen Fensters (Guition 34 ms).
- Alle Roll-, Gesten- und Zufallstests in wt_l grün; `d4_kontextmenue`
  unterscheidet sich nur um den neuen Glasglanz (214 Punkte, höchstens 9
  Stufen) und wird mit den anderen Bildern erneuert.
- **k24 (561a1d3e) gemessen, zwei Rückschritte gefunden.** Guition 4985 Bilder,
  1 ausgelassen, 23 zu spät (wie k23). Waveshare 53 statt 44 ausgelassen, und
  Browser und Bildbetrachter starteten dort gar nicht (-30, kein Speicher).
  1. Die im Voraus gezeichnete Bildschirmtastatur belegt am Waveshare 1,2 MB.
     Der Platz fehlte grossen Programmen beim Start und rollenden Listen
     (Nachrichten und „Stil“ 20 statt 80 Bilder). Jetzt gibt der Dienst sein
     unbenutztes Fenster her, sobald jemand den Platz braucht, und zeichnet es
     in Ruhe neu. `speicher_waveshare` prüft Start und Rollen neben ihr.
  2. Listen nur streifenweise neu zu zeichnen sparte am PC Punkte, am Board
     kostete das Planen 3 bis 4 statt 0,6 ms je Bild: zurückgenommen. Der
     strengere Test dazu bleibt.
- Bildbetrachter: Das Fenster steht sofort, das Bild kommt nach dem Laden
  (vorher am Waveshare 466 ms nichts). „Lädt …“ steht nur bei grossen Dateien.

- k25 (c75179bd) baut: Tastatur weicht, Bildbetrachter mit Fenster zuerst,
  Öffnen unter dem Finger, Fenster ziehen samt rollender Liste, dichte Felder
  roh. Zweiter Ablauf von k24: Waveshare 23 von 720 ausgelassen (Übersicht
  „Karte wählen“ 127 ms, Fensterwechsel 6), Guition 7 von 841. Beide Ursachen
  gefunden (PLAN K80, K81), Behebung in wt_i für k26.

- k25 am Board (vorher k23): Waveshare 46 von 6496 Bildern ausgelassen (davon
  App Store 33), 50 spät; Guition 1 von 4966, 19 spät. Bildbetrachter startet in
  114 statt 466 ms, Browser 146 statt 223, Info 230 statt 317. Zweiter Ablauf
  Waveshare: 10 von 1012 ausgelassen.
- Fürs nächste Bild (k26) gebaut, PLAN K83 bis K89: Kachelvorrat statt halbierter
  Stücke, Ring ins Fenster beim Fassen, Heap-Abfrage ohne Sperre, schnelleres
  Glas und Blättern, ehrlichere Messung der Reaktion. `last25` entfällt, k26
  misst die Last.

- k26 am Board (vorher k25): Waveshare 44 von 6546 Bildern ausgelassen, 27 spät
  (vorher 50); Guition 0 von 4954, 6 spät, höchstens 23 ms. 0 Abstürze. App
  Store: Titel ziehen 2 statt 24, Rollen dagegen 23 statt 9, weil jetzt alle
  Zeilen da sind und der Speicherbus voll ist (PLAN K90). Zweiter Ablauf
  Waveshare: 21 von 971 (vorher 10 von 1012), Ursachen in K92 und K93.
- Entscheid: gezeichnet, geholt und gebracht werden nur noch die Zeilen einer
  Kachel, die sich ändern (43ae2f59). Das spart beim Rollen einer Liste mehr als
  die halbe Fläche, die Bilder sind in allen Massstäben punktgleich.
- GitHub: Vorschlag für den LCD-X mit Chip v3.x beantwortet; Ton, Akkustand und
  SHT3x sind dort auf v1.3 und v3.2 bestätigt (kommt in die README).
- Browser: zwölf Korrekturen aus einem eigenen Baum übernommen (PLAN K99).
- Fotos beider Boards kritisch durchgesehen: Sperrbildschirm blitzt jede Minute
  leer auf, WLAN-Analyse steht während der Suche still, Wetter fragt ohne WLAN
  nach einem Ort (PLAN K103 bis K106). Alle drei behoben, am Board noch zu
  prüfen. Lauf ohne WLAN am Guition: alle Programme sagen „Kein WLAN“ und laden
  nach dem Verbinden (K03 erledigt).
- Entscheid: Der Schirm wartet bis 400 ms auf ein fertiges Bild (vorher 100).
  Ein halbes Bild ist schlimmer als eines, das kurz stehen bleibt.
- Gegenprüfung der zwölf Browser-Korrekturen: sechs Rückschritte in der
  Darstellung gefunden, werden behoben, bevor etwas veröffentlicht wird (K108).
- Absturz der Messfirmware k27 geklärt: Der Vorrang am Speicherbus liess den
  Cache verhungern (K109). Entscheid: Alle bleiben gleichberechtigt; beim
  Wechseln der Fenster war das ohnehin nicht langsamer (0 bis 1 statt 1 bis 2
  ausgelassene Bilder). Vier Lücken aus der Prüfung des Handbuchs behoben (K111
  bis K114): Sicherung, Notizen, verstecktes WLAN, Texte.
- **k28 gemessen, Suchrunde 1 (25.12. abends):** 0 Abstürze auf beiden Boards. Waveshare 20 ausgelassene Bilder in 6102 (k26: 44), Guition 0 in 4953. Fenster und Übersicht am Waveshare 45 in 972: zwei Ursachen gefunden (K115, K116) und im Code behoben. 15 Funde im Code behoben (K118), 35 aus Bildern offen (K119). Messung k30 auf beiden Boards läuft. Nächste Schritte: k30 auswerten, K119, K120, Zweige der vier Helfer übernehmen, dann alles in den Hauptbaum.
- **k30 bis k32 gemessen (25.12. abends):** 0 Abstürze, 0 Neustarts auf beiden Boards. Hauptablauf Waveshare 28 ausgelassene Bilder in 6644 (k30: 29), Guition 1 in 4935. Fenster und Übersicht: Waveshare 18 in 1053 (k30: 35), Guition 1 in 978. Nachrichten behoben (K117).
- WLAN reagiert 30-mal schneller: Der Funkteil bleibt wach, solange der Bildschirm an ist (Ping 62 auf 2 ms, K121). Entscheid: Pausen nur bei dunklem Schirm ohne Verkehr, dann zählt der Akku mehr.
- Gegenprüfung durch einen zweiten Leser: 6 Funde, alle behoben (K124). Nächste Messung k33 mit den schnelleren Karten (K125).
- **k33 bis k35 gemessen (25.12. nachts):** Guition k33 0 ausgelassene Bilder in 4979 (Hauptablauf) und 0 in 983 (Fenster und Übersicht). Waveshare k34 28 in 6535, k35 33 in 6623; davon 25 in der Liste des App-Stores und im Kalender. 0 Abstürze. WLAN mit 2 ms Ping belegt (K121).
- Ursachen am Waveshare jetzt je Bild sichtbar (Stichprobe beider Kerne jede ms, Liste aller Kopien der CPU): geteilte Kacheln an Fensterkanten (K131), Streifen neben Listen (K133), Cache-Pflege (K134), Stillstände der DMA (K132). Die ersten beiden sind behoben.
- Browser, zweite Runde: 18 Korrekturen übernommen (K135). Suchrunde 2 läuft (K137).
- **k36 und k37 gemessen (25.12. nachts):** Waveshare 19 ausgelassene Bilder in 6533 und 20 in 6629 (k35: 33), 0 Abstürze. Programme öffnen im Mittel in 157 statt 177 ms. Die Kachelteilung wirkt (K131), der Vorrang am Speicherbus nicht (K132, verworfen).
- Neue Ursache gefunden: Es fehlt vor allem Programmcode im Cache, nicht Daten (K138). Versuch läuft als k38, dazu Kalender (K139).
- Suchrunde 2 (K137), schnelleres Zeichnen der Programme (K140) und die Gegenprüfung (K141) sind übernommen; 11 Funde im Browser sind in Arbeit.
- **k39 gemessen:** Waveshare 16 ausgelassene Bilder in 6439 (k37: 20), Fensterwechsel und Übersicht 13 statt 22, 0 Abstürze, Programme starten im Mittel in 145 statt 157 ms. Ursache der Stillstände (K132) war das Schlafen beim Warten auf die DMA; behoben.
- **Berichtigt:** Die Zahlen zum fehlenden Programmcode im Cache (K138) stammen aus dem falschen Abschnitt des Bilds. Zähler verschoben; k40 misst mit und ohne den Code im internen Speicher.
- Für k40 dazu: schnelleres Schliessen grosser Fenster (K126), Übersicht in Blöcken (K142). Doku in 32 Punkten berichtigt (K143). Drei Helfer arbeiten: Browser-Funde, Abstürze und Datenverlust, Suchrunde 3.
- **k39 Guition, k40 beide Boards:** Guition 1 von 4929 Bildern ausgelassen, im
  zweiten Ablauf 0 von 985; Waveshare 12 von 6416 (k39: 16) und 13 von 1043.
  Keine Abstürze. Programme starten am Guition im Mittel in 66 ms.
- **Vorausarbeiten:** Was sich ohne Finger bewegt, hat jetzt einen Bildwechsel
  Vorrat; ein einzelnes Bild von 22 ms fällt damit nicht mehr aus (Test). Unter
  dem Finger bleibt es bei zwei Bildwechseln bis zur Antwort. Messung k41.
- **Entscheid:** heisser Code im internen Speicher bringt nichts und kostet
  21 KB (K146), er bleibt draussen.
- **Startzeiten:** Das leere Fenster kam zu früh und bremste die Programme aus
  (K145), behoben.
- Plan durchgesehen: 44 Punkte mit Messwert oder Test abgehakt.
- **k41 gemessen (beide Boards):** Guition 0 von 5052 Bildern ausgelassen, im
  zweiten Ablauf 1 von 991. Waveshare 19 von 6462 und 7 von 1038 (k40: 13).
  Programme starten wieder schnell (App-Store 165 statt 324 ms, K145). Von den
  19 fallen 11 beim Ziehen von Fenstern in voller Grösse an: Dort sind beide
  Kanäle der DMA mit 14 bis 15 von 15,1 ms ausgelastet.
- Ein Neustart am Waveshare war mein Messbefehl (`!messen` wollte 8 MB auf
  einmal), kein Programm. Er bricht jetzt ab, statt neu zu starten.
- Datenverlust und kaputte Dateien: 9 Funde behoben (K150). Neu: K148, K149,
  K151. Der Produktstand wird gerade auf dem Guition gemessen.

- **Produktstand p1 gemessen:** Waveshare 14 von 6429 Bildern ausgelassen, im
  zweiten Ablauf 9 von 1037 (5 beim Wählen einer Karte, K155). Mit vollem
  Download nebenher: Guition 5 von 1111 (vorher 32 von 945), Waveshare 95 von
  909 (vorher 163 von 483) und ein Programm ohne Speicher (K153).
- 33 Nachweisbilder vom Guition, alle angesehen. Dabei gefunden: Webseiten
  bleiben zu lange weiss (K152), dazu zwei Texte (K154).
- **Suche nach Elementen im Browser in C statt JavaScript:** 156 → 9 ms am PC.
- **Stand p2 (26.12., 0:35) im Bau für beide Boards:** Suchrunde 3 (zehn Funde),
  WebP-Bilder, Menüs neben dem Bildschirm, Wikipedia gleich ohne JavaScript,
  gepackte Fenster in Feldern, Karten der Übersicht, Platz für Fenster.
- Nächster Versuch: Die CPU liest beim Ziehen ganzer Fenster einen Teil selbst
  (K159), statt auf die DMA zu warten.
- **p2 gemessen (26.12., 1:00).** Guition: 4907 Bilder, 0 ausgelassen; zweiter
  Ablauf 983/0; unter Download (17 bis 19 Mbit/s) 1086/3. Waveshare: 6370/10
  (p1: 14), zweiter Ablauf 976/6 (p1: 9). Kein Absturz. Rest am Waveshare:
  App-Store rollen und am Titel ziehen, Kalender, Übersicht öffnen.
- **Webseiten (K152):** Ursache im Empfang gefunden (siehe PLAN), Stand „netz“
  geht auf den Guition. In Arbeit bei Helfern: Suchrunde 4, SVG im Browser und
  Tempo der Stile, 60 Bilder für Pudding PANIK (K158).
- **Webseiten, Stand „netz2“ (Guition):** Verschlüsselte Verbindungen stehen
  nach 27 bis 670 ms statt 1300 ms, der Browser lädt von selbst, sobald das WLAN
  da ist, „Schweiz“ ist zu lesen (K161 und K162 erledigt).
- **K159 verworfen:** Holt die CPU einen Teil des Bilds selbst, fallen mehr
  Bilder aus, nicht weniger. Der PSRAM ist der Engpass.
- **In Arbeit:** Startmenü ohne Wartezeit (K165), Übersicht folgt dem Finger
  (K164), Netz und Anzeige am Waveshare (H5).
- **26.12., Startmenü am Waveshare 3 statt 106 bis 147 ms** (K165). Ursache der
  langsamen Starts neben mehreren Programmen: 2,1 MB verlangt, 0,1 gebraucht
  (K166); behoben, am PC unter 1 ms statt 150.
- **Spiele (Guition):** Pudding PANIK 60,8 statt 40 Bilder/s in 512 × 320 (K158),
  die nächste Stufe ist gebaut.
- **Platz:** Daten ohne Verlust 67 KB kleiner (K169), damit passen SVG im
  Browser (K160), Suchrunde 4 (K167) und die Spiele zusammen in die Firmware.
- **Verworfen:** Netzmengen je Bild begrenzen (H5), kein messbarer Gewinn.
- **Entschieden:** Eine weitere Korrektur in Fremdcode bleibt vorerst lokal, bis
  sie gemeldet ist.
- **Stand p3 gemessen:** Guition 5905 Bilder, 0 ausgelassen. Waveshare Hauptablauf 6362 Bilder, 8 ausgelassen (p2: 10),
  Übersicht und Starts 982 Bilder, 4 ausgelassen (p2: 6), unter Dauerdownload mit 22 Mbit/s 35 statt 83 ausgelassene
  Bilder und 31 statt 91 späte Reaktionen. Beide Boards ohne Absturz.
- **Prüfung 4 (K173):** 20 Funde in eigenem Code, alle mit Test behoben (Speicher, Browser, Programme).
- **Browser:** Platz für 35 KB gewonnen, 304 Tests grün. Neuer Fund K174: Die Seite lädt nach dem WLAN jetzt sofort.
- **In Arbeit:** Suchrunde 5 mit drei Helfern (K172), Zeit je Bildstück am Waveshare messen (letzte fehlende Bilder).
- **Stand p4, Guition:** 5901 Bilder, 0 ausgelassen. Unter Dauerdownload 2 von 1131 statt 16 von 1176: Der Grund
  unter einer Liste findet jetzt Speicher. Waveshare wird gemessen.
- **Übernommen in den Hauptordner:** alles seit H1 (227 neue, 388 geänderte Dateien, 359 Bilder). Die volle
  Testreihe läuft, danach folgt das Veröffentlichen.
- **Suchrunde 5, System und Spiele:** 9 Funde behoben. Der wichtigste: Ein Doppeltipp auf „Zurückholen“ ersetzte die
  Einstellungen ohne Rückfrage (K175). Runde 6 läuft (Englisch, volle und leere Listen, rasches Tippen).
- **Entschieden:** exFAT und das Formatieren von Karten bleiben weg (ohne Karte nicht prüfbar, ESP-IDF kann kein
  exFAT). Ein laufender Verbindungsversuch wird nicht abgebrochen: Die Bedienung hält sofort an, nur ein Arbeiter
  bleibt höchstens 8 s belegt.
- **Stand p4, Waveshare:** 5 von 6354 Bildern ausgelassen (p3: 8), unter Dauerdownload mit 8 bis 21 Mbit/s 37 von
  1443. Dabei gefunden: Der Browser startet dort manchmal nicht (K177), auch wenn genug zu räumen wäre. Das geht vor.
- **Alltagsprogramme:** elf Behebungen übernommen (Notizen öffnen mit Tastatur, Kalendermeldung verdeckt nichts, Zeiten
  der Nachrichten in der eigenen Zeitzone, beschädigte Musikdatei hält die übrigen nicht auf).
- **Spiele am Guition (p5):** Pudding PANIK 60,5 Bilder pro Sekunde, Würfelwelt 30,2, beide bei 640 × 384. Die Auflösung
  springt seltener, 8 statt 12 Mal (K158).
- **Der Browser startet am Waveshare auch neben Uhr, Wetter und Notizen (K177).** Er tat es unter Last nicht, weil der freie
  Speicher zerteilt war: Ein Fensterbild lag zwischen den Programmen. Solche Bilder rücken jetzt vorher weg. Am Board noch
  nachzuweisen.
- **Start am Guition:** Das Hintergrundbild nimmt dem System keinen Speicher mehr weg (K178).
- **Suchrunde 5 fertig, Gegenprüfung 5 mit 21 Funden:** die sechs in den Programmen behoben, die im Browser in Arbeit (K172, K179).
- **p6 gemessen, Rückschritt gefunden (K177):** Ein Programm, das Platz braucht, kämpfte beim Start mit der Taskleiste um den
  Speicher. „Bilder“ öffnete in 4,2 statt 0,5 s und blieb im Messlauf offen, darum 68 statt 5 ausgelassene Bilder. Behebung in
  Arbeit, Nachweis mit p7.
- **Rund 38 KB interner Speicher mehr (K180, gerechnet), Einstellungen und Info öffnen schneller (K181).**
- **Suchrunde 6 fertig (8 Commits, übernommen), Suchrunde 7 läuft** (System und Einstellungen; Spiele, Fernsteuerung, Doku).
- **p7 am Waveshare, der bisher beste Lauf:** 6326 Bilder, 3 ausgelassen (p4: 5 von 6354). Der Browser startet jetzt neben Uhr,
  Wetter und Notizen auch unter Dauerdownload (K177), und mindestens 83 statt 33 KB interner Speicher bleiben frei (K180).
- **Drei neue Funde, zwei behoben:** weisses Aufblitzen des Browsers im dunklen Design (K183), knapper Systemspeicher am Guition
  nach grossen Webseiten (K182), schwarze Logos auf dunklen Seiten (K184, in Arbeit).
- **Suchrunde 7:** dritter Helfer für die Alltagsprogramme auf Deutsch und dunkel; bisher 20 Commits übernommen oder geprüft.
- **Testlauf:** Die ganze Suite brauchte über vier Stunden, weil jedes Testprogramm mit der Optimierung über alle Crates gebaut wurde
  und die Tests nacheinander liefen. Neues `alle_tests.py`: ohne diese Optimierung und gleichzeitig, jeder Test im eigenen Ordner.
- **Entscheid:** Eine neue Fassung von Doom oder Quake zeigt der App-Store nicht an (Entfernen und neu Installieren genügt). Der
  Dateiserver geht nicht von selbst aus: Er läuft nur, solange sein Fenster offen ist, und jede Adresse hat einen zufälligen Schlüssel.
- **Ursache der ausgelassenen Bilder am Waveshare gefunden (K185):** nicht der Download, sondern das gepackte Fenster dahinter.
  Die Änderung steht, der Speichertest ist damit aber noch rot. Am Board gemessen wird erst, wenn er grün ist.
- **Browser:** runde Fotos und Karten, weiche Schatten (K186), umgekehrte Bilder (K184), kein dunkler Schleier mehr vor der Seite.
- **p7 am Guition:** 4907 Bilder, 0 ausgelassen, Arbeit höchstens 15,2 ms.
- **Suchrunde 7:** zwei von drei Helfern sind fertig (Alltagsprogramme: 6 Funde behoben). Neue Suite `alle_tests.py` noch nie gelaufen.
- **Browser neben drei Programmen:** Die Ursache des knappen Speichers ist gefunden und behoben (K187), der Speichertest ist grün.
- **Fenster ziehen am Waveshare:** Verdeckte Fenster wurden an den Rändern mitgezeichnet (K189). Behoben, die Messung am Board läuft.
- **Messung p8d:** Guition 4925 Bilder, 0 ausgelassen. Waveshare 6354 Bilder, 7 ausgelassen. Keine Abstürze.
- **Browser:** alle 174 und 192 Tests grün. Neu gehen Rechnungen mit gemischten Einheiten, Kopfzeilen mit `float`, verkleinerte Logos.
- **Erster Lauf der neuen Suite** (Stand p8b): die Fehler stammen von inzwischen behobenen Punkten oder von der Last; der Lauf auf dem Endstand folgt.
- **Suchrunde 9, System:** drei spürbare Funde behoben (K190), Runde 10 läuft.
- **Fenster ziehen am Waveshare, gemessen:** 41 statt 69 ausgelassene Bilder neben dem Browser, 42 statt 73 mit Download (K189).
- **Suchrunden 8 und 9:** dreizehn weitere spürbare Funde behoben (K191, K192). Runde 10 läuft.
- **Platz im Abbild:** 11 KB frei (K193).
- **Doku-Runde:** Anleitung, Web-Flasher und README Schritt für Schritt mit dem Code verglichen, 25 Stellen berichtigt (Schritte im Flasher, Firefox ab 151, Karte im Betrieb, Gerät zurücksetzen in jedem Stil).
- **Stand p10** (mit den Runden 8 und 9): 6 211 504 von 6 225 920 Byte am Waveshare, wird auf beiden Boards gemessen.
- **Browser im dunklen Design am Board belegt** (K183, K184): kein weisses Aufblitzen, Wikipedia mit hellem Schriftzug.
- **Gegenprüfung und rote Tests:** vier kleine Lücken geschlossen, Testuhren berichtigt (K196, K197).
- **p10 am Waveshare:** 5 von 6330 Bildern ausgelassen, unter Last mit Download 44 von 1033, keine Abstürze.
- **Suchrunde 10, System:** drei Funde behoben (K198). Runde 11 läuft mit frischen Lesern (Programme, System, Gerätecode), dazu der Browser mit 20 echten Seiten.
- **p10 am Guition:** 0 von 4905 Bildern ausgelassen, längste Arbeit 16,6 ms. Acht Neustarts am Waveshare: Desktop nach 2,4 s, WLAN nach 6,3 s.
- **Spiele im Dunkeln:** am Guition belegt, nach 5 Minuten dunkel und still, nach 10 Minuten Ruhezustand (K64).
- **Absturz im Dauertest gefunden** (Waveshare, nach 413 s): Jeder Programmstart liess 280 Byte internen Speicher liegen. Ursachen gefunden und behoben, Nachweis am Board läuft (K200).
- **Suchrunde 11:** System mit vier Funden, Browser mit drei, Gerätecode mit einem; alle behoben (K199, K201, K202). Die Programme laufen noch.
- **Suchrunde 11 fertig:** auch die Programme (K203). Runde 12 läuft mit frischen Prüfern und Tagesabläufen statt einzelner Knöpfe.
- **GitHub-Startseite und Pull Requests** (K205, K206): Seite neu, 12 geschlossen, vier Antworten gepostet.
- **Speicherleck am Board widerlegt** (K200): beide Boards im Dauertest ohne Absturz, der freie Speicher bleibt gleich.
- **Suchrunde 12 fertig** (K207 bis K209): zehn spürbare Funde, alle behoben und getestet. Weil es noch Funde gab, folgt Runde 13 mit frischen Prüfern.
- **Konsole blättert zurück** (K210), Gegenprüfung mit einem Befund (K211).
- **Browser am echten Gerät schlechter als am PC** (K213, K215 bis K217): vier Ursachen gefunden (tote Adressen, gesperrte Adressen, Zählskripte, festgehaltener Text) und behoben, der Nachweis am Board läuft.
- **Aussehen aufgefrischt** (K218): Kapseln, farbige Seitenleisten, gleitende Schalter.
- **Suchrunde 13** (K212, K223 bis K225): Doku 6 Funde, System 3 Funde, alle behoben; Browser und Programme laufen noch. Runde 14 (System) hat begonnen.
- **Gegenprüfung** (K222): kein Absturz, kein Leck, fünf kleinere Befunde im Browser, werden behoben.
- **PR 16**: Unser Bau desselben Stands für das 10,1-Zoll-Gerät ist 5 977 744 Byte gross, der von erni4711 6 665 776. Ursache liegt am Bau dort, Rückfrage vorbereitet.
- **Suchrunde 13 fertig** (K226, K227): zusammen 21 Funde, alle behoben. Runde 14 läuft (System, Browser, Programme), dazu eine Code-Durchsicht mit Gegenprüfung.
- **Absturz am Waveshare gefunden** (K228): doppelte Freigabe im Browser, danach Neustart. Behebung in Arbeit.
- **Stichproben am Guition** (K229) zeigen, womit der Browser rechnet: Liste der Stil-Regeln, Schreiben auf den Flash, CSS-Vorbereitung.
- **Nächste Schritte:** Baum `wt_pr` (noch ohne Commit: Neu laden, doppelte Freigabe, Stil einmal lesen) testen, auf refs/lokal/r12g setzen, Liste der Stil-Regeln und Schreiben auf den Flash beheben, auf beiden Boards mit denselben Seiten messen, dann in den Hauptbaum.
- **Speichertest gelöst** (K220): Eine Liste des Systems lag mitten im Platz der Programme.
- **Code-Durchsicht fertig** (K230): 27 bestätigte Funde in 8 Bereichen, zwei Helfer und ich beheben sie.
- **Browser**: Vorschaubilder (K231) und das Umkopieren wachsender Blöcke (K232) kosten Zeit und Speicher, beides wird entfernt. Stand r12h (alle fertigen Korrekturen) wird auf beiden Boards gebaut und mit denselben Seiten geprüft.
- **Suchrunde 14, System**: sechs Funde behoben (K233). Die Runde ist damit nicht sauber, es folgen weitere.
- **Browser-Speicher** (K234): 1 bis 2 MB weniger Verwaltung je grosser Seite. **exFAT** (K235) fertig, bleibt wegen der Patentfrage draussen.
- Entschieden: Weitere Download-Arbeiter im Browser starten nur mit 48 KB freiem internem RAM (Befund B4 aus K222).
- **Absturz durch den Browser behoben, am Board belegt** (K228): sechs grosse Seiten auf beiden Boards, 0 Abstürze, 0 Neustarts.
- **Suchrunde 14 fertig**: 21 Funde (System 6, Browser 9, Programme 6), alle behoben (K233, K236, K237), Kleines in K238. Die Runde war nicht sauber: Es braucht noch zwei Runden ohne Fund.
- **27 Funde der Durchsicht behoben** (K230), dazu Kleines aus Runde 14 (K238): Doom merkt sich die Lautstärke, Formulare lassen sich zurücksetzen, Pflichtfelder melden sich.
- **Mehr Platz im Image** (K239): eingebaute Schriften und Bilder dichter gepackt, nichts gestrichen.
- **Browser am Board nachgemessen** (K217, K221, K222, K229, K232, K234): weniger Rechenzeit, mehr Bilder, 0 Abstürze. Hauptablauf mit demselben Stand: Waveshare 6448 Bilder, 3 ausgelassen; Guition 4986, 0 ausgelassen.
- **Runde 15 behoben, Hauptbaum auf dem neuen Stand** (K220, K240): alle Tests 64 und 32 Bit, FEHLER=0 (kern 224, kolibri 54, desktop, Spiele, netsurf 208; 32 Bit kern 224, kolibri 60, desktop 346, netsurf 230). Image Guition 6 087 696 von 6 094 848 B. Als Nächstes: orf.at (K241), dann Runde 16.
- **Übergabe 27.12., 13:50:** Auf beiden Geräten läuft die normale Firmware, der Nutzer testet (nicht anfassen, bis er fertig ist). Suchrunde 26 und fünf bekannte Schwächen sind fertig und liegen im Hauptordner, noch ohne Commit; es fehlen der ganze Testlauf, die Einträge K242 bis K285 im PLAN, der Push, eine letzte Suchrunde und die Endmessung.
- **Suchrunde 16, Browser**: fünf spürbare Funde, alle behoben (K241 bis K245): Schlagzeilenbilder auf orf.at, ein grosses GIF auf nzz.ch, Seiten ohne Gestaltung nach dem Neuladen, fehlende Texte auf gibb.ch und swissinfo.ch. System (143 Bilder, dunkel und Englisch), Programme (70 Bilder, auch mit 1000 Dateien, 200 Notizen, kaputten und leeren Dateien) und Doku ohne Fund. Wegen des Browsers zählt die Runde nicht als sauber.
- **Suchrunde 17, Browser**: sechs spürbare Funde, alle behoben (K246 bis K251): Farben auf zoo.ch, leere Seite bei stadt-zuerich.ch, Breiten auf uzh.ch, fehlende Logos und Fotos bei wenig Speicher, doppelter Text im Suchfeld. Die Runde zählt darum nicht als sauber.
- **Grenzen im Browser**: Fotos auf heise.de fehlen, die Seite bettet sie nur über eigene Skripte und in 8K ein. Seiten mit mehr als 1 MB Stylesheets (fhnw.ch, brack.ch) erscheinen ohne Gestaltung: 2,3 MB Stylesheet belegen aufbereitet rund 14 MB, das Programm hat 9 bis 10 MB. Versuch, solche Seiten ohne JavaScript oder gekürzt neu zu laden: brachte nichts, zurückgenommen.
- **Suchrunde 18**: Spiele und Programme ohne Fund, im Browser drei spürbare, alle behoben (K252 bis K254): GitHub ohne Gestaltung, verlorene Seite bei ikea.com, leere Seite bei lichess.org. Die Runde zählt darum nicht als sauber.
- **Grenzen im Browser**: espressif.com lädt 1,7 MB Stylesheets und erscheint darum als einfache Liste. Den Fahrplan auf postauto.ch baut ein Modul-Skript, der Rest der Seite ist da. tagesanzeiger.ch leitete nur im Prüfaufbau endlos weiter, weil er Weiterleitungen aufhob; mit geändertem Aufbau lädt die Seite.
- **Suchrunde 19**: drei spürbare Funde im Browser, alle behoben (K255 bis K257): fehlende Inhalte auf Seiten mit jQuery, leere Seite ohne Hinweis, offenes Menü. Die Runde zählt darum nicht als sauber.
- **Grenze im Browser**: letemps.ch lädt ein Stylesheet von 1 MB. Es passt nicht ganz in den Speicher, darum sitzt der Kopf der Seite falsch; der Text ist lesbar.
- **Suchrunde 20**: zwei spürbare Funde im Browser, beide behoben (K258, K259). Skripte brauchen jetzt rund ein Drittel des Speichers von vorher. Die Runde zählt nicht als sauber.
- **Grenze im Browser**: bbc.com, zkb.ch, wetteronline.ch und meteoschweiz.admin.ch laden so viel, dass der Speicher auch danach nicht für ihre Skripte reicht. Der Browser zeigt sie ohne JavaScript und sagt es.
- **Suchrunde 21**: vier spürbare Funde im Browser, alle behoben (K260 bis K263). Die Runde zählt nicht als sauber.
- **Suchrunden 22 und 23** (24 neue Seiten): drei spürbare Funde im Browser, alle behoben (K264 bis K266). Beide zählen nicht als sauber.
- **Suchrunde 24** (12 neue Seiten): ein spürbarer Fund, behoben (K267).
- **Grenze des Speichers**: dw.com ohne das eine grosse Titelbild (JPEG in Durchgängen, braucht über 1,4 MB); theguardian.com ohne Gestaltung (760 KB Stylesheet im HTML), Artikel und Bilder sind da; swisscom.ch teils ohne Gestaltung (1,5 MB Stylesheets); openstreetmap.org ohne Karte (zu grosse Skripte).
- **Suchrunde 25** (27.12., 12 neue Seiten, 144 Bilder der Oberfläche, 20 Programme): Oberfläche und Programme ohne Fund, im Browser drei, behoben (K268 bis K270).
- **Suchrunde 26** (27.12., 12 neue Seiten, Oberfläche, 10 bediente Programme in zwei Stilen): Oberfläche und Programme ohne Fund, im Browser zehn, alle behoben (K271 bis K280) und an den echten Seiten nachgesehen.
- **Neues Ziel vom Nutzer** (27.12. mittags): sparsamer, höchstens ein Helfer; am Ende genügt eine letzte Suchrunde ohne Fund.
- **Beide Geräte mit normaler Firmware zum Testen durch den Nutzer** (27.12.; Sicherungen `waveshare_20261227a` und `guition_20261227a`, Dateien darin gelesen und geprüft).
- **Bekannte Schwächen behoben** (K281 bis K285): Radio mit HLS, Textsuche im PDF-Betrachter, Anmeldung an Seiten mit Passwort, Hinweis auf neue Versionen von Doom und Quake, Platz im Guition-Abbild.
- **Runde 27 des Browsers** (12 neue Seiten): vier spürbare Funde, alle behoben (K286 bis K289). Runde 28 (12 weitere): vier Funde, behoben (K290 bis K293). Runde 29 und 30 (24 Seiten): vier Funde, behoben (K294 bis K297).
- **Letzte Suchrunde sauber** (K298, K299): 12 Webseiten, 135 Systemansichten und 22 Programme ohne neuen spürbaren Fund. Alle 257 Browser-Tests (32 Bit) grün.
- **Alle Tests grün** (27.12., Stand 09d07eb7): 64 Bit kern 225, kolibri 54, desktop 503, Spiele und Konsole 204, netsurf 234; 32 Bit kern 225, kolibri 60, desktop 349, netsurf 259 (zwei Tests nachgebessert, K301).
- **Firmware dieses Standes gebaut**: Waveshare 6.206.688 von 6.225.920 B, Guition 6.085.296 von 6.094.848 B, LCD-X 6.198.768 von 6.225.920 B, Doom und Quake für beide Geräte passen. Geflasht wird, sobald der Nutzer fertig getestet hat; dann folgen Messung, Bilder und der gemeinsame Stresstest.
- **Rückmeldung des Nutzers** (27.12. abends, beide Geräte getestet): „viel besser als davor“, 7,5 bis 8 von 10. Vier Punkte stören: Beim Rollen lädt es sichtbar nach, 20min.ch stürzte beim ersten Mal ab, eine Meldung ist unverständlich, die Widgets fehlten kurz (K302 bis K305).
- **Rollen, Widgets, Tipp beim Rollen, Umlaute, Taskleiste** (K302, K304, K306 bis K308): Ursachen am PC nachgestellt und behoben, Zahlen im Plan. Am Gerät folgt die Messung, sobald der Nutzer fertig getestet hat.
- **Absturz bei 20min.ch** (K303): Am PC über 230-mal nachgestellt, auch mit wenig Speicher und langsamem Netz, ohne Absturz. Zwei Dinge eingebaut: Ein Fehler im Browser beendet nur noch den Browser, auch bei beschädigtem Speicher und vollem Stapel; der Grund steht danach in `SETTINGS/CRASH.TXT`. Mit absichtlich scheiternden Speicheranfragen dann gefunden: Bei vollem Speicher schrieb der Browser an mehreren Stellen in schon freigegebenen Speicher (13 Abstürze in 75 Läufen). Zehn Stellen behoben. Danach 108 strenge und 225 schnelle Läufe ohne Absturz (vorher 10 von 75). Stürzt nur ein Programm ab, steht der Grund jetzt auch in `SETTINGS/CRASH.TXT` (bisher nur nach einem Neustart). Für die Messung am Gerät: Das Protokoll zählt beim Rollen die Bilder mit leeren Reihen (`ROLLEN …`), der Autopilot kann tippen (`!tippen`) und den Vorrat abschalten (`!vorrat 0`).
- **20min.ch und Widgets am Gerät geprüft** (27.12. abends): sbb.ch und 20min.ch im Wechsel, sechs Minuten je Gerät, 0 Abstürze, der freie Speicher bleibt gleich. Die Widgets stehen gleich nach dem Schliessen des Browsers da.
- **Rollen ohne sichtbares Nachladen, jetzt auch am Waveshare** (27.12. nachts): Die Seite vorne bekommt ihren Speicher vor Tastatur und Startmenü-Bild. Personalisieren, Dateien und App-Store: 0 Bilder mit fehlenden Zeilen, 0 ausgelassen (K302).
- **Alle Tests grün** (27.12. nachts): 64 Bit kern 226, kolibri 55, desktop 505, Spiele und Konsole 204, netsurf 235; 32 Bit kern 226, kolibri 61, desktop 349, netsurf 260. Images: Waveshare 6.211.312 von 6.225.920 B, Guition 6.089.024 von 6.094.848 B.
- **Speicherverlust gefunden** (28.12., K309): Jeder Start des Browsers liess ein Schloss im internen Speicher liegen, jeder beendete Faden kleine Zahlentafeln der C-Bibliothek. Am Waveshare bleiben jetzt über 22 Minuten Stresstest genau 99 KB frei (vorher von 99 auf 94 KB).
- **Wort im Browser halten markiert und kopiert es** (K310), am Guition per Touch geprüft.
- **Stresstest 30 Minuten auf beiden Geräten zugleich** (28.12.): Guition bestanden, 37.784 Bilder, 0 ausgelassen. Waveshare nicht bestanden: Nach 24 Minuten endete ein Programm mit „Speicher voll“, danach blieben die Bilder langsamer. Beide Ursachen nachgestellt und behoben (K311, K312); der Test wird mit der neuen Version wiederholt.
- **Umlaute in der Konsole, Leerzeichen am kopierten Wort** (K313, K314): auf den Fotos vom Guition aufgefallen, behoben.
- **Stresstest wiederholt** (28.12.): beide Geräte 30,4 Minuten, 0 Abstürze, Speicher bleibt gleich (Waveshare 99 → 98 KB, Guition 160 bis 166 KB). Waveshare 46.838 Bilder, 327 ausgelassen; Guition 37.617, 0 ausgelassen. Die Auswertung rechnet den Verlust jetzt mit dem Median, weil am Guition in einer Runde gerade ein vorbereitetes Bild im Speicher lag; die früheren echten Verluste findet sie weiterhin.
- **Doom: Home und Neustart** am Waveshare belegt (K43): Karte 11, Spielzeit 761 Tics vor und nach dem Neustart; danach die Daten des Nutzers genau aus der Sicherung zurückgeschrieben und verglichen.
- **`echo` konnte die Konsole beenden** (K315), beim Prüflauf am Guition aufgefallen. Behoben, alle 36 Befehle am Gerät eingetippt.

- **Stresstest mit dieser Version nicht bestanden** (28.12.): Guition fehlerfrei (37.593 Bilder, 0 ausgelassen), am Waveshare endete nach 26 Minuten ein Programm mit „Speicher voll“. Ein neuer Test zeigte denselben Fehler am PC. Ursache behoben (K316), dazu ein Tipp, der nach einem Wisch die falsche Zeile traf (K317). Neue Version, dann alles noch einmal.
- **Stresstest mit dem Endstand bestanden** (28.12., 30 Minuten, beide Geräte zugleich): Waveshare 47.122 Bilder, 336 ausgelassen, Guition 37.747 Bilder, 1 ausgelassen, je 0 Abstürze und kein Speicherverlust. Gewöhnliche Bedienung: Waveshare 7 ausgelassen (24.12.: 2676), Guition 0 (1299), Rollen auf beiden 0. Vier Tests scheiterten am PC nur, während zugleich zwei Firmwares bauten; die Testreihe nennt jetzt den ganzen Grund.
- **Abschluss** (28.12.): Letzte Suchrunde auf beiden Geräten ohne Absturz und ohne neuen Fund (157 Bilder). Alle Tests FEHLER=0 ohne Wiederholung; `widgets` und `startbild` hängen nicht mehr davon ab, wie voll der PC ist. Beide Geräte tragen die normale Fassung mit Doom und Quake, die Daten des Nutzers sind verglichen und da. In PLAN.md ist kein Punkt mehr offen. Release 1.4 wartet auf das Ja des Nutzers.
- **Prüfung mit der ausgelieferten Version** (28.12.): Der PC bedient beide Geräte über ihre Fernbedienung, der Programmcode ist Byte für Byte der ausgelieferte. Dabei drei Fehler gefunden und behoben, die der Autopilot nie traf: Neustart bei Netzzugriff gleich nach dem Einschalten (K318), Browser neben der Fernbedienung spät oder gar nicht (K320), Absturz des Startmenüs neben dem Browser (K321). Standby am Guition: sechsmal, wach nach 0,3 bis 0,45 s, WLAN und Seite bleiben.
- **30.12., 19:30, Abschluss nach dem Release:** Im PLAN ist nichts mehr offen. Bildraten mit dem Stand von 1.4 auf beiden Geräten neu gemessen (K370): Waveshare 1 von 6844 Bildern ausgelassen, Guition 0 von 5015, nichts schlechter. Doom und Quake liefen erstmals am Guition (K369), ohne Karte über eine Messfassung: 60 und 30 Bilder/s, 0 ausgelassen. Danach beide Geräte wieder mit den Dateien des Releases und den Daten aus `sicherung/*_20261230b`; Vergleich: Waveshare 24 Dateien, anders ist nur der Wetterwert; Guition 38 Dateien, alle gleich. Beide starten sauber. Offen sind nur Dinge, die der Nutzer selbst macht: Masse für das Gehäuse, Beitrag auf Reddit, Meldungen an NetSurf und QuickJS-ng.
- **30.12., 16:00, Release 1.4:** Der Nutzer hat zugestimmt („Ja releasen“). Update 1.3 → 1.4 am Guition mit der endgültigen Datei bitgleich bestanden (K368). Am Waveshare nicht wiederholt, weil darauf die Daten des Nutzers liegen; Weg und Speicheraufteilung sind dieselben. Beide Antworten in PR 14 und 16 gepostet. Danach offen: Doom und Quake am Guition ohne Karte (K369), Bildraten mit der veröffentlichten Fassung (K370). Sicherung vor dem Test: `sicherung/guition_20261230b`.
- **30.12., 13:45:** K367 behoben und am Gerät belegt: Stresstest `st20` beide zugleich **bestanden** (Waveshare 35 min, Guition 33 min, 0 Abstürze, kein „Speicher voll“, Speicher gleich), „Bilder, dann News“ 3 von 3. Proben: Standbilder 0 Punkte anders; am Waveshare brach eine Probe ab, weil das WLAN 8 s stockte (kein Neustart). Daten: beide zurück und verglichen (Waveshare: nur der Wetterwert neu; Guition: Danach hat dort jemand den Browser geöffnet, „Zuletzt benutzt“ und 3 Cookies anders). Erste Testreihe: `speicher_knapp` erwartete einen statt drei Versuche beim Räumen, angepasst; weitere 23 fielen unter Last (Virenscanner auf fünf Kernen) beim ersten Mal, laufen am Ende allein. `kacheln_raster` hing ab 13:07: Er zählte seine Programme selbst, unter Last vermutlich zwei mit derselben Nummer; jetzt vergibt der Test die Nummern und wartet höchstens 60 s. Belegt mit 60 Läufen zugleich: alt 40 gut, 9 hingen, 11 rot; neu 60 gut. Ganze Reihe danach: 2180 grün, 17 des Browsers unter fremder Last rot (feste Zeiten; eine Stunde vorher und bei der Wiederholung ab 15:03 alle grün). Zusammen **2197 Tests, 0 rot**. Nebenher: Ein Agent entwirft ein Gehäuse fürs Guition (Wunsch des Nutzers, Ordner `gehaeuse/guition/`, nicht committen); Entwurf fertig, der Nutzer misst nach. Offen: nur noch Antworten des Nutzers (Release, PR-Antworten, Masse).
- **30.12., 09:15:** Spiele fertig (K365, K366), im PLAN ist nichts mehr offen. Waveshare: Pudding PANIK 55 Bilder/s (8 von 2193 ausgelassen, vorher 33 Bilder/s), Doom 55 (0 von 3028, vorher 33), Quake 33, Würfelwelt 33. Guition: 60 und 30. Belege in `docs/nachweise/v14/spiele.txt`.
  - Entscheid: Doom läuft am Waveshare mit 55 Hz. Mit 66 Hz fehlten auch nach allen drei Beschleunigungen noch 15 von 3626 Bildern.
  - Ziehen über drei offene Programme: 23 von 1492 mit, 21 von 1476 ohne Download (vorher 28 bis 34). Grenze ist das Ausgeben (12 von 15,1 ms), steht mit Beweis in SCHWAECHEN.md, ebenso „Dateien“ neben Browser und vier Programmen.
  - Review des ganzen Diffs (3308 Zeilen): nichts Schweres. Behoben: `Weltsperre::warten` gab den geliehenen Vorrang zurück, während es die Welt schon wieder hielt (höchstens ein spätes Bild).
  - LCD-X baut (6,20 von 6,23 MB). Testreihe: 2180 Tests, 0 fehlgeschlagen. `rollen_8` (64 Bit) liess sich im Lauf nicht linken (Datei gesperrt, LNK1104) und lief danach einzeln, grün. Code in f51e4808, Endfassung gebaut (10:23, Waveshare 6,9 KB, Guition 9,6 KB frei), Doom und Quake am Waveshare fotografiert: Bild richtig. Seit 10:38 läuft `kette_bm.sh` (Suchrunde, 31 min Stresstest `st19`, Daten zurück). Danach Nachweise, `main`, hochladen, berichten. Bis dahin tragen beide Geräte Messstände.
- **30.12., 07:05:** News und Kalender fertig (K362, K363), Tearing gemessen (K364). Waveshare 0 von 9081 Bildern ausgelassen, 2 späte Antworten (erstes Bild eines Wischs im Kalender); Guition 0 von 6466 und 0. Quelltext weiter nicht committet.
  - Der Bau wie für ein Release passt wieder: Waveshare 7,8 KB frei, Guition 10,8 KB (Systemteile auf Grösse, `mit_faden` ohne doppelten Code). Danach kam nur noch das Kreuz dazu (`rolle_fassen`).
  - Läuft: `$N/schlussmess.sh ca` (Hauptlauf, Tippen, Spiele auf beiden Geräten). Danach `$N/doom_runde.sh a`: Doom zeigt am Waveshare 33 Bilder/s, in 1.3 waren es 55. Reicht die geduldigere Taktwahl nicht, bekommt auch Doom 55 Hz (`mit_takt` in main.rs).
  - Danach: Ziehen während eines Downloads (`lastlauf.sh waveshare last_ca1`), LCD-X bauen, ganze Testreihe, Commit, Bau wie für ein Release, `kette_bm.sh`, Doku, hochladen, berichten.
- **30.12., 05:25:** Spiele am Waveshare (K366): Ansätze und Messwerte stehen im PLAN. Quelltext weiter **nicht** committet, beide Geräte tragen Messstände.
  - Bleibt: grössere PPA-Aufträge, Schrift während des Vergrösserns, am grossen Display nur die Schrift scharf darüber (`nativ::gross`).
  - Entscheid: Pudding PANIK läuft am Waveshare mit 55 Hz Panel und jedem Bildwechsel (`DPI_SPIEL`), alles andere mit 66 Hz. 33 gleichmässige Bilder/s wären schlechter als 55, und 66 schafft das Vergrössern allein (13 bis 14 von 15,1 ms) nicht sicher.
  - Ton in Stücken: zurückgenommen, brachte nichts. Neu dazu: Buchstaben vorab malen, kleinere Tabellen in Würfelwelt, geduldigere Taktwahl (alles nach der Messung von 05:30, noch nicht am Gerät).
  - Danach: Fotos aus den Spielen prüfen, Messung wiederholen, dann News und Kalender (K362, K363).
- **30.12., 04:05:** Nacharbeit zu vier Lücken (K362 bis K366 im PLAN, offen). Quelltext ist geändert, aber noch nicht committet: Erst die ganze Testreihe. Auf dem Waveshare und dem Guition laufen Messstände, **nicht** die Endfassung; Sicherung für die Rückgabe: `waveshare_20261230a`, `guition_20261227b`.
  - Fertig am PC, am Gerät noch zu messen: News ruht beim Fensterziehen, Kalender rückt sofort.
  - Läuft: Spiele am Waveshare (K366). Die Lösung mit kleinen Stücken im internen RAM war langsamer und ist zurückgenommen; als Nächstes grössere Blöcke für den PPA.
  - Danach: Messung beider Geräte, ganze Testreihe, Bau wie für ein Release (am Waveshare waren nur 1152 Byte frei), Suchrunde, 30 Minuten Stresstest, Daten zurück, hochladen.
- **30.12., 00:00:** Fertig. `main` ist hochgeladen (alles bis K361). Auf beiden Geräten läuft die Endfassung, die Daten sind zurück und mit der Sicherung verglichen: Guition 38 Dateien gleich; Waveshare 24 Dateien, anders ist nur die Zeile des Wetter-Widgets in den Einstellungen, die das Gerät nach dem Start neu holt. Es wartet auf den Nutzer: Release 1.4 (ja oder nein), die beiden Antworten zu den Pull Requests 14 und 16, die Meldungen an NetSurf und QuickJS-ng.
- **29.12., 23:50:** Endfassung mit K359 bis K361 fertig geprüft. Alle Tests grün (2177, FEHLER=0, keiner im zweiten Versuch). Suchrunde auf beiden Geräten (39 Fotos aus Programmen, alle Seiten der Einstellungen, Tipp nach Wisch je 8 von 8, Kreuz beim Laden 23 von 23): kein neuer Fund, kein Absturz. Stresstest `st18` auf beiden zugleich bestanden (35 min, 192 und 256 Programme, 0 Abstürze, Speicher gleichbleibend). Grössen: Waveshare 6.224.768 von 6.225.920, Guition 6.090.576 von 6.094.848, LCD-X 6.208.288 von 6.225.920. Offene Punkte im Plan: keine. Es fehlen nur noch das Zurückspielen und Vergleichen der Daten (`schluss_neu.sh`), Commit, `main`, Prüfung und Push.
- **29.12., 22:25:** Suchrunde mit 130e0111 auf beiden Geräten: alle Programme und Einstellungen durch, kein Absturz, drei Funde, alle an der Fernbedienung oder an Dialogen (K359 stehendes Fernbild, K360 Wisch bei stockendem WLAN galt als langes Drücken und startete ein Spiel, K361 Escape im Dateidialog). Alle drei behoben, Tests `fern` und `einstellungen` mit Gegenprobe grün. Die Messung mit 130e0111 (`h3/*_vergleich.md`) gilt weiter: Seither ändert sich nur die Eingabe aus der Ferne.
- **29.12., 21:00:** Dazu K356 bis K358: sehr grosse Bilder öffnen sich (48 MP in 3,2 s), lange GIF-Animationen laufen ganz und ohne halbe Bilder, fünf Funkeinstellungen am Guition gemessen (keine hilft), ignorierter Doppeltipp am Gerät belegt (73 von 73 unter 0,35 s). Endfassung gebaut, am Waveshare sind noch 112 Byte frei: Wer mehr Code hineinbringt, muss vorher Platz schaffen. Der Code liegt uncommittet im Hauptbaum. Es laufen die Testreihe (`suite_final.log`) und `kette_bk.sh`: Sicherung des Waveshare (`waveshare_20261229f`), Messung mit dem Endstand, Suchrunde auf beiden Geräten, Stresstest `st17`, Daten zurück. Danach Belege, Commit, Push.
- **29.12., 18:30, Abschluss:** K350 bis K355 sind in der Endfassung und auf beiden Geräten geprüft. Alle Tests grün (FEHLER=0). Browser: Tipp nach Wisch 8 von 8 auf beiden; Kreuz beim Laden am PC gesehen im Mittel 1,7 statt 2,3 s (Waveshare) und 0,79 statt 0,86 s (Guition), so schnell wie in Ruhe, der Rest ist die Übertragung; 12 Standbilder nach schnellem Wischen ohne Fehler. Stresstest auf beiden Geräten zugleich: Waveshare 37 Minuten, 192 Programme, Guition 32 Minuten, 224 Programme, 0 Abstürze, kein Speicherverlust. Einmal blieb dabei am Guition das Startmenü vor dem Rechner offen: Das Prüfprogramm tippte zweimal in weniger als 0,35 s auf den Startknopf, das zählt mit Absicht als ein Tipp (K348, mit 40 Paaren nachgestellt). Letzte Suchrunde: 54 Bilder angesehen, kein neuer Fund. Daten auf beiden Geräten zurück; am Waveshare unterscheidet sich nur der Wetterwert, den das Gerät beim Start selbst auffrischt. Offen ist nur, was der Nutzer entscheidet: Release 1.4 und die Antworten zu den Pull Requests.
- **29.12., 16:05:** K350 bis K353 am Guition gemessen (Kreuz 0 von 23 Tipps über 0,1 s), dazu K354 gefunden und behoben. Suchrunde am Guition ohne Fund. Es laufen alle Tests, danach baut die Endfassung; dann frische Sicherung des Waveshare, Gegenproben, Stresstest auf beiden Geräten, Daten zurück. Die Messversion mit K351 und K353 startete einmal neu, Ursache war die Probenaufgabe der Messversion selbst (liest den Stapel eines beendeten Programms), sie ist nicht Teil der Endfassung.
- **29.12., 15:15:** Der Aussetzer am Kreuz des Browsers war ein Fehler im Prüfskript (K349). Beim Nachstellen fielen vier echte Bremsen im Browser auf, K350 bis K353: Kreuz spät beim Seitenaufbau, Fotos ohne JPEG-Einheit, langsame Software-JPEG, Aufräumen des Speichers vor jedem Bild. Der Code liegt uncommittet im Hauptbaum, Einzeltests grün. Es fehlen: letzte Messung am Guition, alle Tests, Endfassung, Stresstest auf beiden Geräten, SCHWAECHEN.md. Warten mit dem Neuanordnen während des Wischens brachte nichts (Bilder mit fehlenden Zeilen 20 von 605 statt 11 von 532) und ist wieder draussen.
- **29.12., 12:30, Abschluss:** In der letzten Suchrunde fiel noch ein Fehler auf: Der Browser verschluckte einen Tipp kurz nach einem Wisch (K349). Behoben, neue Endfassung gebaut, alles damit wiederholt: Testreihe FEHLER=0, Stresstest auf beiden Geräten zugleich ohne Absturz und ohne Speicherverlust (Waveshare 36 Minuten, 192 Programme; Guition 35 Minuten, 256 Programme), Suchrunde durch alle Programme und alle Einstellungen ohne neuen Fund, Daten auf beiden Geräten zurück und verglichen. Offen ist nur, was der Nutzer entscheidet: Release 1.4 und die Antworten zu den Pull Requests.
- **29.12., 09:00, Abschluss:** Endfassung geprüft: Testreihe FEHLER=0 (2155 Tests; danach nur den Vergleich in `rollen_gemeinsam` berichtigt, alle Tests damit nochmals grün), je 34 Minuten Stresstest auf beiden Geräten zugleich ohne Absturz und ohne Speicherverlust (Waveshare 192, Guition 256 Programme), Update von 1.3 auf 1.4 am Guition bestanden, Daten auf beiden Geräten zurück und verglichen. K348 geklärt (Prüfprogramm tippte nach einem alten Bild, kein Fehler des Systems). Alle Punkte im Plan abgehakt. Offen ist nur, was der Nutzer entscheidet: Release 1.4 und die Antworten zu den Pull Requests.
- **29.12., 06:00:** r15bc ist vollständig geprüft: Testreihe FEHLER=0, 31 Minuten Stresstest auf beiden Geräten bestanden, am Waveshare kein Stillstand mehr (K346), Guition 0 ausgelassene Bilder. Im Stresstest wurde 1 von 795 Tipps der Fernbedienung zu langem Drücken: K347, behoben (nur `fern.rs`), Test vorher 2,0 s, jetzt 0,1 s. Endfassung ist `refs/lokal/r15bd`, gebaut als Release-Paket aus dem Hauptordner (`bau_bd.sh`, veröffentlicht nichts). `kette_bd.sh` macht den Rest: Testreihe `suite_bd.log`, Stresstest `st14`, Update-Prüfung `upd17`, Daten zurück (`schluss_bd_w.txt`, `schluss_bd_g.txt`). Danach Belege, Commit, Push. Die Bildmessungen stammen von r15bc: Der Unterschied betrifft nur die Fernbedienung, die beim Messen aus ist.
- **29.12., 04:15:** r15bb gebaut und am Waveshare geprüft (Browser 18 von 18, zu Ende nach höchstens 0,35 s). Die Schlussmessung fand in 3 von 8 Läufen je einen Stillstand von 0,2 bis 0,45 s: K346, belegt mit Mitschrift und Test, behoben. Dazu räumen die eigenen 32-Bit-Tests des Browsers wieder selbst auf (`ns_programm_fertig` beendet nur das echte Programm), sonst scheiterten alle. Endfassung ist `refs/lokal/r15bc`, gleich im Hauptordner. Kette: `kette_bc.sh` (Testreihe `suite_bc.log`, Messen, danach Stresstest `st13`), dann Update-Prüfung, Daten zurück (`schluss_ende.sh`), Commit, Push.
- **29.12., 02:30:** PC am 28.12. um 23:36 hängengeblieben, nichts beschädigt; seither nur eine grosse Aufgabe zugleich und mit niedriger Priorität (`leise.sh`). r15aw machte den Browser-Start schlechter (4 von 8 scheiterten), die Regel ist zurückgenommen. Neu: `ablegen::oben_platz` räumt oben, bevor ein kleines Programm startet (K344), der Browser gibt Verlauf und Cookies dem System und endet sofort (K341, `kern::nachher`), Seiten ohne JavaScript kommen in den Verlauf (K345). Am Waveshare: Browser 8 von 8, Startmenü danach 0,7 bis 1,3 s statt bis 4,8 s; nach „Dateien“ 36 von 36 Mal unter 0,6 s. Letzter Rest: Die Frage nach dem freien Platz wartete auf den Schreiber, jetzt einmal für beide Dateien. Endfassung wird `refs/lokal/r15bb`. Reihenfolge: Bau (`vorrat_lauf3.sh refs/lokal/r15bb bb`), Nachprüfung (`pruef_bb.sh`), Stand in den Hauptordner, Testreihe (`suite_lauf.sh`), Stresstest und Schlussmessung (`schluss_bb.sh`), Update-Prüfung (`upd_vor.ps1`, `upd_nach.ps1`), Daten zurück (`schluss_ende.sh`), Commit, Push.
- **28.12., 23:50:** Die Nachmessung von r15at am Waveshare fand zwei seltene Fälle: Startmenü nach dem Browser einmal erst nach 7,5 s (K341, jetzt gibt der Browser sein grösstes freies Stück sofort zurück) und Browser startet in 1 von 38 Versuchen nicht (K344, mehr Geduld mit besetzten Bildern, kleine Bereiche teilen den Pool nicht mehr). Endfassung ist `refs/lokal/r15aw`, gleich im Hauptordner. Reihenfolge: Bau und Testreihe, Nachmessung (`pruef_aw.sh`), Stresstest und Schlussmessung (`schluss_aw.sh`), Update von 1.3 (H11), Daten zurück (`schluss.sh`), Commit und Push.
- **28.12., 20:30:** Die Nachmessung von r15ar am Waveshare zeigte: K342 geht, K341 half noch nicht (Startmenü nach dem Browser weiter 2,2 bis 3,6 s). Ursache war das Warten in `fenster_setzen`, jetzt räumt ein neues Fenster selbst (am PC 65 ms statt 3 s). Dazu K343: Tipps der Fernbedienung wurden zu langem Drücken. Endfassung ist `refs/lokal/r15at`, gleich im Hauptordner; `datei::starten` wird klein übersetzt, weil Quake am Guition um 128 Byte nicht passte. Drei Tests mit eigenem Wettlauf berichtigt (`heap_abgeben`, `startbild`, Doom-Ton). Es laufen: Bau, ganze Testreihe, Nachmessung (`kette8.sh`); danach Stresstest und Schlussmessung (`kette9.sh`), Update von 1.3 (H11), Daten zurück (`schluss.sh`), Commit und Push.
- **28.12., 17:30:** Beim Messen und Nachprüfen kamen zwei Fehler dazu, beide behoben und mit Tests belegt: App-Store stürzte neben drei Programmen ab (K338), Browser startete in 1 von 4 Versuchen nicht aus dem Menü (K339). Code jetzt `refs/lokal/r15ar` (dazu K340, Startmenü schliesst sofort, und K341, Browser gibt beim Schliessen zuerst die Seite her, K342, Tipp aufs Kreuz beim Ausrollen), gleich im Hauptordner. Ganzer Testlauf mit r15al: FEHLER=0; mit r15ar läuft er. Danach: Browser-Start viermal am Gerät, Stresstest auf beiden, Download (H10), Update von 1.3 (H11), Daten zurück (`schluss.sh`), Commit und Push.
- **Nachmittag 28.12.:** Der Stresstest mit der ausgelieferten Version bestand am Guition (34 Minuten, 214 Programme geöffnet und geschlossen, 0 Abstürze), am Waveshare zeigte er drei Fehler: Browser startet nicht aus dem Startmenü (K335), Bild steht mit Fernbedienung bis 0,4 s (K336), Browser mit weniger Speicher (K337). Alle drei behoben und mit Tests belegt; Code `refs/lokal/r15ak`, gleich im Hauptordner. K335 brauchte einen zweiten Anlauf: Am PC grün, am Gerät nicht, weil dort die Liste der Fenster mitten im Programmspeicher lag. Reihenfolge jetzt: bauen, Fehlerfall am Gerät, Stresstest auf beiden, ganzer Testlauf, Download (H10), Update von 1.3 (H11), Daten zurück (`schluss.sh`), Commit und Push.

## 24.12. nachts – H1: Displays am Maximum gemessen, Entwurf steht

- Waveshare 66,06 statt 55 Hz, Guition 60,46 Hz (Leitung auf 550 Mbit/s nach
  Datenblatt gesenkt). Neu: `dsi_takt.c`, `panelmess`, Entwurf `NATIV.md`.
- Entscheidungen: RGB565 mit Rasterung statt RGB888 (Bandbreite); logische
  Koordinaten bleiben, gezeichnet wird in Gerätepunkten; Guition zuerst.
- Arbeitsbaum für das Ziel: `wt_h` im Notizordner; im Hauptbaum dieselben
  Änderungen, noch nicht committet (Tests und Boards zuerst).
- H2 im Arbeitsbaum fertig (Tests grün), noch nicht im Hauptbaum:
  `game/src/flussmesser.rs`, Zeilen `MESSUNG …` im Log, Autopilot `!mess
  name` und `!zug x0 y0 x1 y1 ms` (Finger bewegt sich in jedem Durchgang),
  `werkzeuge/board/fluss_ablauf.py` (Ablauf aller Programme, 5,5 min) und
  `fluss_auswertung.py` (Tabelle).
- Weiter: normales System auf beiden Boards mit dem neuen Takt prüfen,
  committen, H2 übertragen, H3 messen (zuerst Guition), dann Stufe 2 aus
  NATIV.md: `Puffer` behält `w`/`h` logisch und bekommt `gw`/`gh` und das
  Mass; `Zeichner::sichtbar` liefert Gerätepunkte.

## 24.12. abends – neues Ziel „Höchstleistung“ (H1–H8 im PLAN), 1.4 bereit

- Neues Ziel des Nutzers: beide Boards so flüssig, schnell und schön wie ein
  Gerät von Apple. Native Auflösung, höchste Bildrate, kein Aussetzer. Volle
  Fassung lokal in `.claude/ziel.local.md`. **Kein Release** (steht im Ziel):
  1.4 ist gebaut und geprüft, bleibt aber unveröffentlicht.
- Vorher sieben Fehler aus der unabhängigen Prüfung behoben (Z172).
- Beide Boards gesichert (`sicherung/waveshare_20261224d`, `guition_20261224a`).
- Entscheidung: zuerst messen (H1–H3), dann der Umbau auf native Auflösung
  (H4), weil Bildrate und Touch davon abhängen.

## 24.12. – UI-Feinschliff (Z166–Z171), Pull Requests beantwortet

- Alle Programme nebeneinander angesehen, hell und dunkel, Englisch und
  Deutsch. Behoben: Passwörter und Prüfsummen in glatter Schrift und in der
  Sprache des Systems (Z166), Paare mit den neuen Symbolen (Z167),
  Vorschaubilder in „Datei öffnen“ (Z168), Fenster heissen wie ihr Symbol
  (Z169), die Eingabezeile der Konsole bleibt über der Tastatur (Z170).
- Die Tastatur steht in der Konsole beim Tippen still. Der Affentest fand
  einen Abbruch beim Beenden mitten in einem Dialog, nur am PC (Z171).
- Volle Testreihe grün (1195 Tests), auf GitHub. Beide Boards haben diesen
  Stand und starten ohne Fehler, Waveshare vorher gesichert.
- Offen beim Nutzer: Release 1.4 (Entwurf liegt bereit), Meldung zum
  Cookie-Fix. Offen bei erni4711: Antworten auf #7, #8, #12, #14.
- Mit OK des Nutzers gepostet: Antworten auf #6 bis #14; geschlossen sind #6,
  #9, #10, #11 und #13. Offen bleiben #7 (kleinerer Pull Request erbeten), #8
  (Frage, ob „Dateien über WLAN“ genügt), #12 und #14 (nicht in die Releases,
  höchstens als Entwicklerversion; vom Nutzer bestätigt).

## 24.12. – Alle Pull Requests durchgearbeitet (Z161–Z164)

- Übernommen, jeweils auf den heutigen Stand gebracht: Symlink-Fehler im
  Quellen-Skript (#9), freier Speicher in der Taskleiste (#11, Z161), das
  10.1-Zoll-Board (#6, Z162), der Raumfühler im Wetter (#10, Z163).
- Statt des FTP-Servers (#8) kann „Dateien über WLAN“ jetzt Ordner anlegen,
  umbenennen und löschen (Z164).
- Review durch einen Subagenten: sechs Befunde, alle behoben (PLAN, unter
  Z164), darunter der Papierkorb der Karte, der von aussen noch zu füllen war.
- **Testreihe zu Z157–Z164:** 1188 Tests, FEHLER=0; alle drei Boards gebaut
  (LCD-X 5 968 752 B, Waveshare 5 984 736 B, Guition 5 976 096 B). Mit Z165
  noch einmal: 1189 Tests, FEHLER=0 (5 968 672, 5 984 656, 5 976 016 B).
- Beide Boards laufen mit diesem Stand (Waveshare gesichert nach
  `sicherung/waveshare_20261224b`, Einstellungen und WLAN erhalten). Am
  Guition geprüft: Speicheranzeige, Tipp darauf, „Dateien über WLAN“ ohne
  Karte; 0 Abstürze. Dabei gefunden: der Task-Manager nannte zu wenig freien
  Speicher (Z165).

## 23.12. (Nacht) – Ein Fenster je Programm, Affentest (Z154–Z156)

- Neuer Test `affe`: zufällige Finger in allen Programmen. 31 800 Schritte,
  kein Absturz, kein Hänger. Beim Ansehen seiner Bilder fielen vier gleiche
  Uhren in der Taskleiste auf; daraus wurden Z154 und das Menü der
  Taskleiste (Z156). Später fiel noch eine Notiz auf, die nach einer Pause
  mitten im Wort nur „j“ hiess (Z157), und dass die offene Notiz in der Liste
  oft nicht zu sehen war (Z158).
- Neuer Test `umschalten`: Jedes Programm muss nach einem Wechsel von Sprache,
  Design, Akzentfarbe und Symbolen aussehen wie frisch geöffnet. Er fand die
  alten Titel nach dem Sprachwechsel (Z159).
- **Update von 1.3 über WLAN geprüft** (Guition): 1.3 lud den Stand Z156 und
  startete daraus, Einstellungen erhalten, Platz B Byte für Byte gleich
  (`nachweise/o8/update_1.3_auf_z156.txt`).
- **Testreihe zu Z154–Z156:** 1174 Tests, FEHLER=0 (auch Z151–Z153).

## 23.12. (Abend) – Lesbar auf jedem Hintergrund (Z151–Z153)

- Kontrast jedes Textes über allen Hintergründen gemessen, auch über eigenen
  Fotos (Nacht, Schnee, halb hell und halb dunkel). Im hellen Design stand
  über dunklen Bildern dunkle Schrift auf dunklem Glas. Widgets, Leiste,
  Insel, Übersicht und Symbole nehmen dort jetzt dunkles Glas mit heller
  Schrift; Fenster decken örtlich nur so viel mehr, wie die Schrift braucht.
  Am Guition geprüft (`nachweise/z81/guition_lesbar.jpg`).
- **Review zu Z151:** sieben Funde, alle behoben. Der wichtigste (Z152): Beim
  Zeichnen der Insel konnte das ganze System sehr selten stehen bleiben.
- **Lehre:** Die falsche Reihenfolge zweier Sperren sieht kein Test, solange
  sie nicht zufällig zusammentrifft. Am PC prüft der Kern sie jetzt bei jedem
  Zugriff; so fällt sie im ersten Lauf auf.
- „Automatisch“ dunkel wartet jetzt, bis eine offene Rückfrage beantwortet ist
  (Z153); vorher blieb das Fenster dahinter so lange im alten Aussehen.
- Ein neuer Test war einmal rot und danach über hundertmal grün (auch 16-fach
  gleichzeitig). Belegt ist die Ursache nicht; wahrscheinlich räumte dasselbe im
  Temp-Ordner auf (siehe unten). Das Lesen des Hintergrundbilds wird trotzdem
  zweimal wiederholt, statt bis zum Neustart ein fremdes Bild zu zeigen.
- **Lehre:** In der ersten Testreihe war `bild_menue` (32 Bit) einmal rot: Das
  Foto fehlte im Papierkorb. In derselben Sekunde hatte etwas ausserhalb in
  allen Testordnern im Temp-Ordner die leeren Unterordner gelöscht, auch den
  Ordner `ESP32-OS` der Testkarte; ohne ihn gibt es dort keinen Papierkorb.
  `alle_tests.sh` nimmt jetzt einen eigenen Ordner (`target/tmp`). Und fehlt
  der Papierkorb, sagt die Rückfrage jetzt „endgültig löschen?“.

## 23.12. (Nachmittag) – Musik, Notizen, Suche, Spiele auf Englisch (Z136–Z150)

- Neu: Musik mit Titel, Interpret und Cover, Spulen am Balken, Titelliste
  (Z137–Z139), Seite „Ton“ mit vier Wecktönen (Z140), Notizen auf Glas, die
  sich selbst speichern (Z141), Zeichen in den Menüs (Z142), Suche nach
  Notizen, Terminen und Dateien (Z143), Musik-Widget (Z144), Hinweis bei
  fast vollem Speicher (Z145), Spiele in der Sprache des Systems (Z146).
  Alle am Guition geprüft; Nachweise im PLAN.
- **Fehler, der schon im Stand Z135 steckt (Z147):** Nach dem Blättern in
  Musik, Radio oder Nachrichten gingen Schliessen und Minimieren nicht mehr.
  Behoben im Kern.
- **Dauerlauf mit dem ganzen Stand (Z150) am Guition:** 40 min, 477
  Programmstarts durch alle Stile, kein Absturz, Speicher je Runde gleich
  (`docs/nachweise/z81/guition_dauerlauf_z150.txt`).
- **Drittes Update auf dem Waveshare** (Stand Z150, ohne Autopilot und
  Testwerte): vorher gesichert (`sicherung/waveshare_20261223d`, nur lokal),
  Einstellungen und Netze nach dem Start noch da, „Desktop bereit“ nach
  825 ms, WLAN verbunden, kein Absturz.
- Dazu Namen neuer Notizen mit Zahl statt „(Copy)“ (Z148) und ein möglicher
  Absturz durch riesige Bildbreiten aus C-Programmen (Z149).
- Offene Menüs holen ihr Glas neu, wenn sich dahinter ein Widget ändert (Z150).
- **Lehre:** Ein Tipp, der am Gerät nichts tut, ist erst dann ein Fehler des
  Ablaufs, wenn es belegt ist. Beim ersten Lauf hielt ich ihn dafür; der
  Messlauf mit der Knopfliste des Fensters zeigte den echten Fehler.
- **Lehre:** Fotos und Autopilot laufen nach derselben Uhr, sie steht während
  jeder Übertragung still (1,6 s). Laufzeit einer Szene = letzter Schritt
  + 1,6 s je Foto + 6 s.
- **Lehre:** `uebertragen.py` kennt nur Dateien, die im Git des Arbeitsbaums
  stehen: neue Dateien vorher `git add`.
- README: neue Bilder im heutigen Aussehen.
- Abbilder: Waveshare 5 958 320 von 6 225 920 Byte, Guition 5 949 680 von
  6 094 848 Byte.
- **Testreihe zu Z136–Z150:** 64 Bit: kern 110, kolibri 37, desktop 350,
  pudding-core 63, netsurf 80; 32 Bit: kern 110, kolibri 42, desktop 282,
  netsurf 90. Der erste Durchgang hatte vier rote Tests: ein neues Bild im
  Ordner, dessen Bilder zwei Tests zählen; ein altes Vergleichsbild des
  Kontextmenüs; ein neuer Testschritt, der den Zustand für den nächsten
  verstellte. Danach liefen die Desktop-Tests nochmals ganz; dabei war nur
  `solitaer` rot, weil zwei Reihen gleichzeitig liefen und er eine halbe
  Sekunde zusah. Er wartet jetzt auf den Zug und ist grün.

## 23.12. (Morgen) – Ordner, Tempotest, Tastatur, Uhr, Spiele (Z124–Z135)

- Neu: Wetter und Nachrichten ohne WLAN (Z124), Ordner auf dem Desktop
  (Z125), Tempotest (Z126), schneller laden (Z127: 4,0 → 13,5 Mbit/s),
  bewegtes Wettersymbol (Z128, Z131), Tastatur für zwei Daumen (Z129), Tipps
  mit zwei Fingern (Z130), Timer mit Ring (Z132), Wecker mit Wochentagen
  (Z133), Bewegung in fünf Spielen (Z134, Z135). Einzelheiten und Nachweise im PLAN.
- **Ganze Testreihe zu Z124–Z135:** erster Lauf mit einem roten Test von 331
  auf dem Desktop (`bildschirmfoto_per_uhr_und_menue`), alles andere grün.
  Ursache im Test, nicht im System: Er wartete nur, bis `@notify` läuft; das
  Programm trägt sich aber erst danach in den Verlauf ein (mit 50 ms
  Verzögerung sicher auszulösen). Der Test wartet jetzt auf den Eintrag.
  Zweiter Lauf: FEHLER=0. 64 Bit: kern 110, kolibri 36, desktop 332,
  pudding-core 60, netsurf 80; 32 Bit: kern 110, kolibri 41, desktop 39,
  netsurf 90. Abbilder: Guition 6 040 784 von 6 094 848 Byte, Waveshare
  6 049 488 von 6 225 920 Byte.
- **Zweites Update auf dem Waveshare** (Stand Z135, ohne Autopilot und
  Testwerte): Einstellungen, Speicher-Journal und Netze vorher gesichert
  (`sicherung/waveshare_20261223c`, nur lokal) und nach dem Start noch da,
  „Desktop bereit“ nach 515 ms, WLAN verbunden, kein Absturz.
- **Lehre:** Der Autopilot speist Finger hinter dem Touch-Treiber ein. Was
  `main.rs` und `touch.rs` mit echten Fingern machen, prüft er nicht; dafür
  gibt es `Chip` in `desktop/tests/tastatur_finger.rs`.
- **Lehre:** Ein Einzeltest darf die Sprache nicht umstellen (`sprache::setzen`):
  Sie gilt für alle, parallel laufende Tests schlagen dann zufällig fehl.
- **Lehre:** `uebertragen.py` lässt Erwartungsbilder aus. Vor der ganzen
  Testreihe im Hauptbaum `git checkout <Stand von wt_z78> --
  esp32/desktop/tests/erwartet`, sonst fehlen neue Prüfsummen (`.fnv`).

## 23.12. (Nacht) – Tempo und Oberfläche (Z91–Z123)

- Anlass (Nutzer 22.12.): „es fühlt sich sehr laggy an“. Ursachen und
  Messwerte stehen bei Z95 im PLAN, der Wechsel des Aussehens bei Z115. Dazu
  Oberfläche: Z91–Z94, Z96–Z111, Z113, Z114, Z116–Z118, Z120–Z123.
- **Berichtigung:** „0 Abstürze“ in den Dauerläufen vom 22.12. (Z81) stimmte
  nicht. Die Auswertung kannte die Zeile „ABSTURZ: Programm …“ nicht; 23
  Programme waren mit vollem Speicher beendet worden (das System selbst lief
  durch). Ursachen und Korrekturen: Z112 und Z119. Die Auswertung zählt sie
  jetzt. Die Läufe für Release 1.3 sind nachgeprüft: dort stimmt die Null.
- Waveshare: am Morgen des 23.12. gesichert (`sicherung/waveshare_20261223b`)
  und mit dem ganzen Stand Z91–Z123 bespielt; Einstellungen und WLAN erhalten,
  Abbild 95,9 % seines Platzes.
- Arbeitsbaum: `wt_z78` (nur lokal, losgelöst) ist die Quelle; der Hauptbaum
  bekommt sie übertragen. Offen ist nur der Blick des Nutzers auf Z98
  (Waveshare).
- Dauerlauf mit dem ganzen Stand (Z91–Z123) am Guition: 40 min, 475
  Programmstarts, kein Absturz, Speicher je Runde gleich
  (`docs/nachweise/z81/guition_dauerlauf_z123.txt`).
- **Lehre:** Umgebungsvariablen der Test-Shell (`CARGO_PROFILE_RELEASE_*`)
  machen aus einem Firmware-Bau einen langsamen; Messwerte solcher Läufe
  zählen nicht. `bauen_flashen.ps1` entfernt sie jetzt selbst.
- **Lehre:** Die Schalter der Widgets schalten um und bleiben gespeichert:
  Eine Szene, die sie antippt, wirkt beim zweiten Lauf umgekehrt. Dafür gibt
  es jetzt den Autopilot-Befehl `!widgets BITS`.
- **Lehre:** Die Autopilot-Befehle `!stil`, `!bild` und `!widgets` laufen in
  der Hauptschleife und halten sie beim Schreiben an. Tempo nur mit echten
  Tipps messen (`!knopf`, Szene `stil_tipp`).

## 22.12. (Mittag) – Release 1.3

- **Release v1.3 veröffentlicht** (Nutzer 22.12.: „Mache auch mal einen
  Github Release, … einfach mit denen sachen die sicher schonmal fehlerfrei
  laufen“): der gepushte Stand mit Z12–Z80 und Z82, dazu Z84 (Neustart nach
  zwei WLAN-Suchen, steckte auch in 1.2). Die neue Oberfläche (Z81, Z83) ist
  nicht dabei.
- Geprüft: alle Tests, Dauerlauf am Guition 40 und 35 min (928
  Programmstarts, 0 Abstürze), Starttest beider Boards mit den Release-Dateien, Update über
  WLAN 1.2 → 1.3 am Guition vor der Veröffentlichung (Testquelle am PC,
  echte Release-Datei, bitgleich). Nachweise: `docs/nachweise/v13/`.
- Der erste Dauerlauf fand einen Fehler im gepushten Stand: Radio und
  Fernbedienung standen im Startmenü, starteten am Gerät aber nicht (von
  Hand gezählte Programmtabelle zu kurz). Behoben, mit Test; danach alles
  noch einmal geprüft.
- Waveshare: vor dem Aufspielen gesichert, Einstellungen erhalten, läuft mit
  1.3. Ohne SD-Karte wartet sein Start 3 s auf sie (war schon vorher so).

## 22.12. (Nachmittag) – neue Oberfläche am Gerät geprüft

- **Die neue Oberfläche (Z81, Z83, Z85–Z90) ist fertig, committet und auf
  `main` gepusht**; in einem Release ist sie noch nicht (1.4 nur mit OK des
  Nutzers). Alle Tests: 787 ok, FEHLER=0. Web-Flasher bietet 1.3 an.
- Beide Geräte laufen mit diesem Stand. Waveshare: vorher `daten` und
  Journal gesichert, Einstellungen und WLAN erhalten, Stil „KolibriOS“ wie
  bisher (Umschalten: Einstellungen → Personalisieren → Stil).
- Guition: 36 + 16 min Dauerlauf durch alle fünf Aussehen, 591
  Programmstarts, 0 Abstürze; Szenen `neu`, `tempo`, `bewegung`,
  `sperrradio` (`docs/nachweise/z81/`).
- Zweites Review: vier Befunde behoben, siehe PLAN. Der schwere: ein Tipp
  auf „Entsperren“ traf „Alle schliessen“ der Übersicht darunter.
- **Lehre:** `sys::fensterebene` wirkt erst, wenn das Programm sein Fenster
  hat – vorher tut es nichts und meldet nichts.
- **Lehre:** Der Lecktest meldete TinyHashView – es war die gewollte Liste
  der Mitteilungen (17 Zeichen je Start). `LECK_SPUR` hängt in 32 Bit; ein
  Zähler je Blockgrösse im Allokator zeigte es sofort.
- **Lehre:** Tests derselben Datei laufen in zufälliger Reihenfolge: jeder
  räumt vorher auf (Glas-Hintergrund, Zähler; `gesten.rs`).
- Abbild Guition mit der neuen Oberfläche gut 97 % seines Platzes: grössere
  Neuerungen brauchen vorher Platz.

## 22.12. (Morgen) – Z77 Speicher-Journal, Z78 Sicherung, Z79 Bilderrahmen, Z80 Sperrbild, Z81 neue Oberfläche

- **Z77** fertig: Journal für Dateitabelle und Ordner, Dateitabelle heilen,
  verlorene Cluster freigeben, Uhr im NVS. 120 harte Resets mit dem
  endgültigen Code: 0 Fehler. Guition-Daten danach aus der Sicherung
  zurückgeschrieben.
- **Z78** Sicherung auf die SD-Karte und **Z79** Bilderrahmen: am Guition
  mit den Szenen `sicherung` und `bilderrahmen` geprüft (ohne SD-Karte, ein
  Ordner im internen Speicher spielt die Karte). **Z80** Termin und Wetter
  auf dem Sperrbild (PC-Bilder).
- Z77–Z80 und **Z82** (Browser: „Lädt …“ blieb stehen) sind committet,
  gepusht und auf beiden Geräten (Waveshare 22.12. gegen 8 Uhr, vorher
  `daten` gesichert, Einstellungen erhalten).
- **Z81 neue Oberfläche und Z83 Browser** – Entscheide des Nutzers und
  Aufbau stehen im PLAN. Kurz: Stil „KolibriOS“ = wie früher (Vorgabe am
  Gerät, wenn `style` in der ini fehlt), Liquid Glass und Schlicht mit Logo
  und Namen von ESP32-OS. Entstanden in einem eigenen Arbeitsbaum, danach
  in den Hauptbaum übertragen.
- Lehre beim Verkleinern: `set_source_files_properties(… COMPILE_OPTIONS)`
  im CMake der NetSurf-Komponente überschrieb „-include ns_programm.h“
  (Programm-Heap statt malloc des Systems); der Browser stürzte am Board
  beim ersten Laden ab, am PC war nichts zu sehen. Seither
  `set_property(… APPEND …)`.
- **Z85–Z88** (Glas-Insel, App-Übersicht, Musik auf dem Sperrbild,
  WLAN-Karte) am PC fertig, mit Touch-Tests. Die
  erste Ideenliste (Game Boy, zweiter Bildschirm, Mini-Apps, Smart Home …)
  fand der Nutzer „nicht so cool“ – nicht bauen.
- **Lehre:** Die Quellenliste von NetSurf (`C:\ns\3.11\erzeugt`) gilt für
  alle Arbeitsbäume; ein Release-Bau zog so C-Dateien aus dem UI-Baum. Je
  Baum eine Kopie und `NETSURF_QUELLEN` setzen, oder die Liste vor dem Bau
  neu erzeugen (`NETSURF_LIST_ONLY=1 cargo check` in `O:\esp32\netsurf`).
- **Lehre:** In `sys::malen(|z| …)` ist die Fensterwelt gesperrt – kein
  `sys::…` und kein `bildschirm()` darin (Deadlock). Ein
  Neuzeichnen-Ereignis erledigt nur `sys::fenster`.
- Neue Werkzeuge: `desktop/tests/z81_programm.rs` (jedes Programm in jedem
  Stil als Bild, Umgebung `Z81_SCHRITTE`), Autopilot `!stil`, Szene
  `oberflaeche` (`presse_lauf.ps1`), Dauerprobe über alle Stile
  (`werkzeuge/board/stil_dauer.py` mit `stabil_lauf.ps1 -Autopilot …`).

## 21.12. (Nacht) – Z66 Fortschritt, Z67 Sperre wie Windows, Z70 QR-Code, Z72 Radio

- Z66: „Dateien über WLAN“ zeigt am Gerät Balken, Prozent, Bytes, Tempo;
  die Webseite lädt per XHR mit Fortschrittsbalken je Datei.
- Z67: Energie-Seite neu (Sperren nach / Licht aus bzw. Always-on nach /
  Ruhezustand, Always-on, PIN, Jetzt sperren), „Lock“ im Startmenü unter
  System..., Firmware meldet Leerlauf. Am Guition getestet (Szene
  `sperre_zeit`).
- Z68: alle neun offenen PRs (#6–#14) gelesen, neun Antworten
  entworfen (nur lokal). Posten erst nach OK des Nutzers. Entscheid nötig
  bei #8 (FTP), #12 (nativer Code von der SD-Karte), #14 (ESPHome-OTA).
- Z69: Review Z66 + Z67 behoben.
- Z70: QR-Code für „Dateien über WLAN“ (eigener Encoder `qr.rs`).
- Z71: Benachrichtigungen lagen aufeinander (beendete `@notify` hielten
  ihren Platz) – beim Testlauf aufgefallen, nachgestellt, behoben.
- Z72: Internetradio (`radio.rs`), Umrechner gemeinsam mit dem
  Musikplayer (`musik::Wandler`).
- Z73: Review Z70–Z72 behoben (u. a. QR-Code im dunklen Design, Radio
  verbindet nicht mehr endlos, Musikplayer: Wischen, WAV mit 96 kHz).
- Z74: 486 KB weniger im Abbild (Guition 96 → 88 %), Z49b ist damit nicht
  mehr dringend.
- Z75: Fernbedienung (`fern.rs`, `fern.html`) – Bildschirm im Browser.
- Hinweis zum Arbeiten: Die Suite dauert rund eine Stunde; währenddessen
  Neues in einem eigenen git-Worktree schreiben (kein cargo parallel).
- Offen: Z47(d) Funktest mit LoRa-Modul, Z49b (Flash 95 %) – Entscheid
  Nutzer, N1 am 23.12.2026.

## 21.12. (Abend) – Z58 bis Z63: alle Wünsche vom 20.12. umgesetzt

Erledigt (Nachweis je Punkt in PLAN):
- Z58 Wake-on-LAN, Z59 Nachrichten (RSS/Atom), Z60 Kalender-Termine mit
  Erinnerung, Z61 Dateien über WLAN (Browser am PC/Handy, nur SD-Karte),
  Z62 Review Z58–Z60.
- Z47 Meshtastic als **Beta**: Protokoll, SX1262-Treiber und App am PC
  gegen eine Chip-Nachbildung und ein echtes LongFast-Paket getestet; am
  Waveshare ohne Modul geprüft (Hinweis mit Verdrahtung). Offen: Funk mit
  echtem Modul (Nutzer kauft es).
- Z64 Review Z61 + Z47: 11 Befunde behoben (u. a. Datenblatt 15.1
  falsch herum, Sperre im Programm-Heap am Guition, Dateiserver liess sich
  von einer langsamen Gegenstelle festhalten, Routing-ACK fehlte).
- Z63 Schach: eigene Engine (Perft-geprüft), drei Stufen, Spielen als
  Weiss oder Schwarz, Zurücknehmen, Umwandlung per Menü, Partie bleibt
  gespeichert.

Offen / Fragen an den Nutzer:
- **Z49 (b)** Partitionen: die Firmware füllt die App-Partition inzwischen
  zu gut 94 % (Waveshare). Für weitere grössere Programme wäre (b) nötig
  (einmal per USB flashen, Daten bleiben).
- Z47 (d): Funktest, sobald das LoRa-Modul da ist.
- N1 (Cookie-Korrektur) bis 23.12.2026 veröffentlichen.

## 21.12. (Morgen) – Z53 dunkles Design, Z54 Suche, Z55 Desktop anordnen

Erledigt und gepusht (Nachweis je Punkt in PLAN):
- Z53 dunkles Design (Einstellungen → Anzeige → „Dunkel“).
- Z54 Startmenü: „Suchen...“ zuerst (zuletzt benutzte Programme, Suche
  nach englischem und deutschem Namen); „Neustart“ steht jetzt unter
  „System...“.
- Z55 Desktop anordnen wie bei Android: langer Druck auf Symbol oder
  Widget → „Desktop anordnen“, Teile mit dem Finger ziehen, die anderen
  rücken nach, Tippen beendet. Mit Widgets ist der Desktop jetzt ein Raster
  6 × 4 (beide Boards fotografiert).

In Arbeit / nächste Punkte:
- Z56 Sperrbildschirm neu gestaltet, Z57 Review von Z53–Z55 (5 Befunde,
  alle behoben) – gepusht. Als Nächstes: Wake-on-LAN, RSS, Kalender-Termine, Dateien über WLAN, Meshtastic
  (Beta), Schach.
- Z49 (b) wartet weiter auf die Entscheidung des Nutzers (Empfehlung:
  vorerst nicht nötig).

## 21.12. (früh) – Z51 Sperrbildschirm, Z52 Review, Z49a Platz, Z53 dunkles Design

Erledigt und gepusht (Nachweis je Punkt in PLAN):
- Z46 Netzwerk-Werkzeuge, Z48 Akkuanzeige (Waveshare, GPIO20), Z50 Widgets
  (Uhr, Wetter, Akku, Wecker auf dem Desktop).
- Z51 Sperrbildschirm: Einstellungen → Energie → „Sperrbildschirm“,
  „Always-on“ (gedimmte Uhr, wandert jede Minute), „PIN“ (4–8 Ziffern, nur
  Prüfsumme gespeichert). Entsperren per Wisch oder Knopf, mit PIN über
  Ziffernfeld. Am Waveshare getestet (Schoner sperrt, Wecken, Entsperren).
- Z52 Review von Z38–Z51 (11 Befunde, alle behoben): u. a. Wisch auf dem
  Sperrbild ging an die App darunter; „Wecker stoppen“ auf dem Sperrbild;
  Neustart umging die PIN; Wetter-Kachel holt in eigenem Faden.
- Z49 Teil (a): Desktop-Code auf Grösse optimiert – Guition −404 KB
  (jetzt 92 % statt 98,8 % voll), gleich schnell (Start 503 ms, Musik in
  Echtzeit). Teil (b) Partitionen bleibt offen (siehe unten).

In Arbeit / nächste Punkte:
- Z53 dunkles Design (Einstellungen → Anzeige → „Dunkel“): fertig und am
  PC getestet; volle Testreihe und Flashen laufen.
- Danach: Suche im Startmenü + zuletzt benutzt, Wake-on-LAN, RSS,
  Kalender-Termine, Dateien über WLAN, Meshtastic (Beta), Schach.

Frage an den Nutzer: **Z49 (b)** – Partitionen umbauen (doom/quake-Slots
kleiner, App-Slots grösser)? Mit (a) ist wieder genug Platz; (b) braucht
einmal Flashen per USB, Spielstände/Daten bleiben. Empfehlung: vorerst
nicht nötig.

## 20.12. – Z23 bis Z46 gepusht (JavaScript-Anbindung, UI-Runde 4)

- Z23 und Z24 (18 Befunde der Browser-Anbindung) sind committet, `main`
  gepusht, beide Boards mit normaler Z24-Firmware (Desktop bereit nach
  514/510 ms). PR 6/7: Antworten mit OK des Nutzers gepostet.
- Z25: Robustheit der JavaScript-Anbindung (c/js_quickjs.c,
  c/neu_layout.c, build.rs) – 14 Punkte plus ein neu gefundener Fehler
  (Auswahlliste in einem Formular bekam beim Neu-Layout ihre Optionen
  doppelt), Review-Befunde behoben, voller Lauf FEHLER=0. Nachweis in
  PLAN Z25; beide Boards danach mit normaler Z25-Firmware.
- Z26: UI-Vorschläge 5 (Malen), 10 (Schreibmodus Notizen), 4/11
  (Taskleiste); Z27: Vorschlag 15 (Browser-Werkzeugleiste 40 px). Damit
  sind alle Vorschläge der UI-Durchsicht umgesetzt oder begründet nicht
  (Sudoku 28 px, siehe Z23).
- Z28: Review-Befunde zu Z26/Z27 behoben (Schreibmodus nur mit eigenem
  Textfokus u. a.); Z29: Rechner zeigt die laufende Rechnung („12 × 3,5
  =“); Z30: Taskleisten-Symbole zwischengespeichert. Alles gepusht
  (`main` 54f1220), beide Boards mit normaler Z30-Firmware (Desktop
  bereit nach 503/509 ms, kein Autopilot).
- Z31: Kalenderwochen (ISO) im Kalender; Z32: Laufzeit im Info-Fenster;
  Z33: Musik mit Zufall und Wiederholen; Z34: Bestzeit im Minenfeld;
  Z35: Tipp auf die Uhr der Taskleiste öffnet den Kalender; Z36: Fahnen
  auf allen Minen nach dem Sieg (NetSurf-Test zwischenspeicher_grenze: 12 s).
- Z37: Review von Z29–Z36 (Subagent) – nichts Hohes; behoben: Musik-Zufall
  vor dem ersten Titel, Neu-Mischen ohne Doppel, defekte Titel nie
  wiederholt, Laufzeit über 497 Tage, Kalender am Programm erkannt.
- Z38: Dateimanager zeigt den freien Speicher des Geräts; Z39: Sudoku „Zurück“;
  Z40: Diashow im Bildbetrachter; Z41: Notizen „Löschen“ (Papierkorb);
  Z42: Wetter zeigt den Stand der Messung; Z43: Zahlenschieber „Zug zurück“;
  Z44: Rechner kopiert das Ergebnis per Tipp; Z45: WLAN-Analyse (neu).
  Z46: Netzwerk-Werkzeuge (neu). Offen: Z48 Akku (GPIO20), Z47 Meshtastic mit LoRa-Modul (Nutzer
  kauft ein SX1262-Modul für die Stiftleiste; Plan in `LORA.md`). Am Board
  prüfen: Akkuspannung laut Schaltplan an GPIO20 (BAT_ADC).
- Hinweis: beim Flashen baut `bauen_flashen.ps1 -Nur alle` neu – während
  des Flashens keine Quellen ändern (einmal so passiert, Guition hatte
  kurz einen nicht committeten Stand; danach mit Z29 neu geflasht).
- Offen: N1 (Cookie-Fix veröffentlichen, spätestens 23.12.).

## 19.12. (21:40) – Übergabe: Z22 gepusht, Z23 fertig aber nicht committet

- Z21 und Z22 (UI-Runde 1/2) sind committet und gepusht.
- Z23 (Datum/Zeit-Felder, Solitär „Rückgängig“, Tastatur nach „Weg“ per
  `sys::textfeld_angetippt`) liegt im Arbeitsbaum; PLAN/CHANGELOG sind
  geschrieben, die Firmware baut für beide Boards. Der volle Testlauf lief
  bei Abbruch (Nutzungslimit) noch (Ausgabe im Scratchpad `alle_z23.txt`).
  Nächster Schritt: `alle_tests.sh` erneut, Bilder prüfen (p3_zeit,
  w3b_zeit*, solitaer sind gewollt geändert), committen, pushen, Boards
  flashen (normale Firmware).
- Danach Z24: 18 Befunde der Browser-Anbindung (Bericht im Scratchpad
  `bericht_netsurf_rust.md`); Plan: #3/#4/#9/#10/#12/#13/#17/#18/#5/#2/#1
  zuerst, dann #8/#11/#14/#15/#16/#6; #7 (Gesamtfrist) bricht grosse
  Downloads – als Abweichung eintragen.
- PR 6/7: Antwortentwürfe in `.claude/pr_antworten/` warten auf das OK des
  Nutzers zum Text.

## 19.12. (Abend) – Z20 gepusht, Z21 Dekoder/Spiele/Firmware behoben

- Z20 PDF-Betrachter: alle Suiten FEHLER=0, committet und `main`
  gepusht (19:20).
- Z21: Befunde der Reviews kolibri-Bibliotheken, Spielekonsole und
  Firmware behoben (Liste und „bewusst nicht geändert“ in PLAN Z21).
  Alle neuen Tests grün, alle 20 Gegenproben schlagen ohne den Fix fehl.
  Drei Tests waren dabei zu schwach und wurden geschärft (zweites IHDR
  mit richtiger Prüfsumme, CMYK-Testbild mit Schwarzanteil, Zeitgrenze
  beim PNG mit Nullen); der Doom-Speichertest prüfte den falschen Ordner
  (`saves/`), korrigiert.
- Z21 auf beiden Boards (normale Firmware, Desktop bereit nach 502/509 ms),
  voller Testlauf FEHLER=0. `malen_fuellen.png` wich im vollen Lauf einmal
  ab (kurzer Wischstrich, Zeitverhalten unter Last), zwei Einzelläufe
  danach pixelgleich – nicht erneuert.
- `alle_tests.sh` endet jetzt mit der Fehlerzahl als Rückgabewert (bisher
  immer 0; gefunden vom Beitragenden in PR 7).
- PR 6 und PR 7 (gleicher Beitragender, PR 7 enthält PR 6 und viel mehr:
  native Auflösung, Apps von der SD, Schriften, FTP, ESPHome-OTA): Review
  per Subagent, Antwortentwürfe in `.claude/pr_antworten/` (nicht im
  Repo). Wichtigste Befunde: interne Partition wird auf allen Boards nicht
  mehr formatiert, FTP ohne Passwort mit Zugriff auf Einstellungen/OTA-
  Passwort/Apps, `.vscode` mit persönlichem Pfad, Konflikte mit `main`.
  Posten erst mit OK des Nutzers zum Text.
- Offen danach: Browser-Befunde (Anbindung 18, C/JS 14; C/JS-Einzelheiten
  bleiben vertraulich), UI-Vorschläge aus `bericht_ui.md`.

## 19.12. (Mittag) – Kernschicht behoben, weitere Reviews laufen

- Nutzer (11:24): „kannst auch laut sein“ → Builds und Tests wieder mit
  allen Kernen und normaler Priorität.
- Nutzer (11:30): bis 14:00 nur die „intensive“ Arbeit (Reviews, Fixes
  schreiben), das Testen (Testläufe, Flashen, Board-Prüfung) nach 14:00.
  Dazu UI-Verbesserungen. Nicht ans Nutzungslimit stossen (das
  5-Stunden-Fenster läuft bis ca. 16:20, im Auge behalten).
- Z19 (Kernschicht) lokal committet: alle 9 Testsuiten FEHLER=0, Firmware
  baut für beide Boards (Waveshare 5 864 464, Guition 5 867 776 Byte).
  Beide Boards damit geflasht (normale Firmware, 11:53 und 11:56):
  „Desktop bereit“ nach 521 bzw. 509 ms, kein Autopilot, keine Panik.
  `main` danach gepusht.
- Z20 PDF-Betrachter: Review-Bericht liegt vor (Hänger und Speicher bei
  präparierten PDFs, Querverweise, `s`/`b`), Fixes in Arbeit.
- Laufende Reviews (Subagenten, nur lesend): Firmware; kolibri-Bibliotheken
  und Dekoder (mit ogg/midi); NetSurf-Frontend und Transport; NetSurf-C-Teil
  (JS, CSS, Layout); Spielekonsole (Doom/Quake/Würfelwelt-Anbindung,
  Spielstände). Berichte im Scratchpad der Sitzung, Befunde danach wie
  Z15–Z19: prüfen, beheben, Test mit Gegenprobe.

- **Nutzungslimit (wichtig):** fünf parallele Review-Subagenten haben das
  5-Stunden-Fenster in 15 Minuten von 23 % auf 77 % gefüllt (Reset ca.
  16:20). Nutzer (11:50): ein anderer Chat hat Vorrang. Seither **keine
  Subagenten** mehr; Nutzer (12:00): „Jetzt langsam weiter“ → ein Schritt
  nach dem anderen, wenige Aufrufe, lange Läufe im Hintergrund.
- Alle fünf Review-Berichte sind da (im Scratchpad der Sitzung als
  `bericht_*.md`, nicht im Repo): kolibri-Bibliotheken 22 Befunde (v. a.
  GIF/PNG/JPEG-Dekoder, libini, boxlib), Browser-Anbindung 18, Browser
  C/JS 14 (nur ein Teil der Dateien gelesen), Spielekonsole 10, Firmware
  14. **Noch kein Befund nachgeprüft oder behoben.** Reihenfolge danach:
  Z20 PDF fertig, dann Dekoder, Spielekonsole, Firmware, Browser.
- UI: 15 Vorschläge aus den Bildschirmfotos liegen vor (`bericht_ui.md` im
  Scratchpad), noch nichts umgesetzt (Nutzer 11:35: „Mache auch
  UI-Verbesserungen“).
- Z20 PDF-Betrachter behoben (Zeitgrenze je Seite, Speichergrenzen,
  Querverweise neu aufbauen, `s`/`b`, Hinweis „incomplete“ im Titel),
  Nachweis in PLAN. Ab 18:30 weiter mit Opus 5.5 (Nutzer: /model).

## 19.12. (Nacht) – Z12 Umrechner

- Nutzer schläft („wähle einfach die logischste und beste Wahl“), Wunsch:
  wenig Lärm → Builds und Tests nur noch mit 2 Kernen und niedrigster
  Priorität (`CARGO_BUILD_JOBS=2`, Prozess „Idle“).
- Z12 Umrechner neu (8 Bereiche), am PC und auf beiden Boards geprüft;
  beide Boards laufen mit dieser Firmware (normal, ohne Autopilot).
- Z13 Solitär: „Zurück“ wirkt jetzt auch beim selbsttätigen Abräumen
  (Touch-Test mit Gegenprobe). Z14 Umrechner merkt sich Bereich und
  Einheiten (Board-Test Guition). Beide Boards laufen mit dem Stand von
  Z14 (Waveshare 94,0 %, Guition 96,1 % des Update-Slots).
- Z15/Z16: Fehlersuche (Subagent, nur gelesen) in Spielen und
  Alltagsprogrammen, Befunde behoben (Malen, Stoppuhr, Rechner, Notizen,
  Wetter, Uhr), je mit Touch-Test; zwei Befunde trafen nicht zu (leere
  Ortssuche, doppelter Wecker bei der Zeitumstellung). Beide Boards laufen
  mit dem Stand von Z16 (Waveshare 94,1 %, Guition 96,1 %).
- Z17: Fehlersuche in Dateimanager, Musik, Bildbetrachter, Einstellungen,
  Taskmanager, App-Store, konfig – kein Datenverlust an Nutzerdateien;
  behoben: halbe Kopie bei Fehler, Papierkorb-Herkunft über 64 KB,
  „1:1“ bei kleinen Bildern, Speicherfehler im App-Store, Textbreiten.
  Beide Boards laufen mit dem Stand von Z17.
- Z18: Fehlersuche in den Desktop-Kernteilen – Ersteinrichtung setzte
  die NTP-Zeit zurück, Taskleiste „+N“ für überzählige Fenster, Akku
  „100%“, lange Wörter in Systemmeldungen, Plätze der Benachrichtigungen.
  Beide Boards laufen mit dem Stand von Z18 (Waveshare 94,2 %, Guition
  96,2 % des Update-Slots).
- Z19: Fehlersuche in der Kernschicht (`esp32/kern`) – Absturz durch
  15.2, Einfrieren durch 65/73, System-Heap voll durch Zwischenablage
  und Knöpfe, Pfade mit '\'/Laufwerk, hängendes Senden, 37.1, 70.x,
  68.20, Update-Prüfung behoben; neue Tests `kern_grenzen`,
  `netz_senden_abbruch`.
- PR 6: Antwortentwurf gegen den echten Diff geprüft (alle Aussagen
  stimmen), aber **nicht gepostet** – öffentlicher Kommentar im Namen des
  Nutzers mit meinem Wortlaut, wartet auf sein OK.

## 19.12. – C2 gestrichen, PR 6 Antwort entworfen

- **C2 WLAN 6 gestrichen** (Nutzer: „Nein das lassen wir weg“): keine
  eigene C6-Firmware; Eintrag unter „Abweichungen“ in PLAN.md.
- PR 6: Nutzer will eine Antwort an den Autor; Entwurf (Aufteilung,
  Wirkung auf alle Boards, Absicherung, Lizenzen, Nachweise) liegt dem
  Nutzer vor, gepostet wird erst nach seinem OK.
- N1 (Cookie-Fix): noch keine Antwort von NetSurf; Veröffentlichung wie
  geplant spätestens 23.12.

## 18.12. (abends) – Z11 Solitär, PR 6 gelesen

- **Release v1.2 veröffentlicht** (Nutzer 18.12.: „Ja pushe es und mache
  weiter“): Paket nach den letzten Tests neu gebaut, Release-Prüfung
  sauber, Starttest beider Boards mit genau diesen Dateien (beide laufen
  jetzt damit), Tag `v1.2` auf dem Release-Commit von `main`, Web-Flasher
  neu veröffentlicht.
- Update über WLAN am Guition aus dem veröffentlichten Release geprüft:
  Testabbild „1.1“ findet v1.2, lädt und prüft 5 844 816 Byte in 57 s,
  startet aus esp32os_b; Inhalt bitgleich mit `guition-esp32os.bin`
  (`docs/nachweise/v12/update_guition_1.1_auf_1.2.txt`). Das Guition läuft
  jetzt mit 1.2 aus Platz B.
- Touch-Tests nachgeholt: Paare gewinnen, Sudoku ganz lösen, Rekord der
  Schlange (feste Saat, je 3 × grün).
- Z11 Solitär (Klondike) neu, am PC und auf beiden Boards geprüft;
  Guition jetzt 95,9 % des Update-Slots (~250 KB frei).
- PR 6 (Waveshare LCD-X 10.1") nur lokal gelesen, nichts gepostet:
  Board-Teil sauber hinter einem Feature, FTP-Server und Speicher-Seite
  wirken aber auf alle Boards; offene Fragen zu Sicherheit und Lizenzen
  (Einzelheiten nur lokal); Tests/Firmware-Bau nicht belegt. Empfehlung an
  den Nutzer: aufteilen (Board / FTP / Sensor). Entscheidung beim Nutzer.

## 18.12. (später) – Z4–Z8: Sudoku, Vier in einer Reihe, Stoppuhr, Schlange, Paare

- Nutzer: „Mache weiter“, dann Ziel „weiter machen, bis dir nichts mehr
  zur Verbesserung einfällt“.
- Neu (alle Startmenü → Spiele, ausser der Stoppuhr): Z4 Sudoku (eindeutige
  Rätsel, drei Stufen, Hinweis), Z5 Vier in einer Reihe gegen den Computer
  (Alpha-Beta, drei Stufen), Z6 Stoppuhr als vierter Reiter der Uhr
  (Runden), Z7 Schlange (Wischen/Tippen/Pfeile, Rekord), Z8 Paare
  (Gedächtnisspiel mit Systemsymbolen, Bestwert).
- Alle am PC per Finger getestet (eigene Touch-Tests), an keinem Board
  (keins angesteckt) – Abweichung in PLAN.md.
- Grösse mit Z1–Z8: Waveshare 5 983 504 Byte (96,1 %), Guition
  5 986 432 Byte (98,2 % des Update-Slots, ~108 KB frei). Weitere grosse
  Programme nur, wenn vorher Platz gespart wird.
- Review (Subagent) ohne harte Fehler, Befunde behoben; voller Testlauf
  FEHLER=0 (64 desktop 123 Tests).
- Z9: Firmware ohne Namensauflösung der Stapelspuren (std-Feature
  `backtrace-trace-only`): −168 KB, Guition 95,5 % (276 KB frei), Waveshare
  93,4 %.
- Abends beide Boards angesteckt (Waveshare COM3, Guition COM6): Board-Test
  Z10 per Autopilot – alle neuen Programme und die Stoppuhr laufen auf
  beiden Boards, `absturz_test` wird mit der Z9-Firmware sauber gemeldet,
  System läuft weiter. Nachweise in `docs/nachweise/z/`. Danach normale
  Firmware auf beiden Boards. Abweichungen zu Z1–Z9 damit erledigt.
- Test `bildschirmfoto_per_uhr_und_menue` vergleicht die Pixel bis zu 2 s
  lang statt einmal (war einmal rot während eines Neuzeichnens).

## 18.12. – Z: Malen, Zahlenschieber, Minenfeld

- Nutzer: frei das OS verbessern, „coole Sachen“ hinzufügen.
- Z1 Malen (Desktop-Symbol) und Z2 Zahlenschieber (Startmenü → Spiele),
  dazu im Kern `sys::zeichenflaeche_setzen` (Finger malt sofort statt zu
  wischen). PC-Touch-Tests und Waveshare-Autopilot grün; Guition noch
  nicht geprüft (nicht angesteckt, Abweichung).
- Board-Test hat eine Datei auf der SD-Karte des Waveshare angelegt:
  `/sd0/1/Zeichnungen/Zeichnung_2026-12-18_13-34-31.png` (nur neu
  angelegt, nichts überschrieben). Waveshare läuft wieder mit normaler
  Firmware (94,6 % der Partition).
- Danach (Waveshare abgesteckt): Z1b Füllen in Malen, Z3 Minenfeld – am
  PC per Finger geprüft, am Board noch offen. Startmenü höchstens 15
  Einträge (Malen am Board unter „Mehr Programme“).
- Grösse mit Z1–Z3: Waveshare 5 911 136 Byte (94,9 % von 6 225 920),
  Guition 5 914 192 Byte (97,0 % des Update-Slots 0x5D0000, 180 KB
  frei) – beim Guition wird es eng für weitere grosse Programme.
- PR 6 (Waveshare LCD-X, fremder Beitrag) noch nicht geprüft.

## 14.12. – Y9, Y10 erledigt; Release 1.1

- Nutzer: nur Y9 wichtig, dann releasen; vorher 180° mit Doom, Quake,
  Würfelwelt und Pudding-Panik prüfen – dann Erlaubnis für das Release.
- Y9: NetSurf ist GPL-2.0 *only*; durch Entscheidung erledigt (Hinweis im
  Release-Text, Quellcode am Tag, Angebot des vollständigen Quellcodes).
- Y10: alle vier Spiele gedreht am Waveshare (Lauf y10s/ws5), neuer
  Autopilot-Befehl `!drehen 0|1`; `bildschirmfoto.py` überschreibt Fotos
  gleicher Nummer nach einem Neustart nicht mehr.
- Version 1.1: README, CHANGELOG, Web-Flasher (Guition-Adressen 0xBC0000/
  0xD80000, WLAN-Update ab 1.1), `docs/release/v1.1.md`.
- Offen bleiben bewusst (Nutzer 14.12.): Y6 (keine eFuses), Y8
  (Hardware), JBIG2/JPEG 2000.

## 13.12., Abend – Y2, Y3, Y4, Y7 erledigt

- Y2 abgehakt: Neuladen ohne JS läuft aus der Ereignisschleife (Planer
  brauchte nach dem Speicherfehler malloc → Guition-Hänger), Läufe
  y2/gu2 und y2/ws8. Wikipedia bleibt gekürzt (Messwert 29,9 MB).
- Y3 abgehakt: border-radius, box-shadow, Grid (als Flex mit Breiten),
  transition springt; libdom-Klassenwechsel-Fehler behoben. Grenzen unter
  Abweichungen.
- Y4: eingebettete Schriften (TrueType/CFF/Type 1), CCITT G3/G4,
  Dateien über 4 MB blockweise; PC-Tests grün, Test-PDF
  `tests/pdf/schrift.pdf` (`werkzeuge/test_pdf_y4.py`, DejaVu frei).
  JBIG2/JPEG 2000 nicht (Abweichung). Board Waveshare (Lauf y4/ws2):
  beide Test-PDFs richtig (Autopilot `!ende` neu, Testdaten
  `PDF_Test/schrift.pdf`, `gross.pdf` wird beim Start erzeugt).
- Review (Sonnet): Befunde zu bösartigen PDFs/CSS behoben (Rekursion in
  Schriften, Fenstergrössen beim Teil-Lesen, CCITT, CSS-Unterlauf,
  Schatten-Grenzen), Y3-Abweichungen vervollständigt.
- Y7 abgehakt als Messung + Entscheidung „nicht umsetzen“ (alle 16 PMP-
  Einträge von ESP-IDF gesperrt, kein Benutzermodus für P4).
- Abbilder zu gross für die OS-Plätze (Guition 24,6 KB, Waveshare mit
  PDF-Testdaten 4,9 KB) → QuickJS auf beiden Boards mit -Os: Guition
  96,1 %, Waveshare (mit PDF-Testdaten) 95,9 %.
- Zwei PDFs des Nutzers aus Downloads wurden für eine Sichtprüfung nur
  lokal geöffnet; Probe-Bilder gelöscht, ab jetzt nur eigene/öffentliche
  Test-PDFs.
- Beide Boards tragen wieder normale Firmware (Waveshare 94,1 %, Guition
  96,2 % des OS-Platzes); C6 nicht angefasst.
- Offen: Y10 Guition-Doom braucht die SD-Karte im Guition (Nutzer).
  Y6/Y8/Y9 beim Nutzer; N1 vertraulich bis 23.12.; C2 (C6 flashen) und
  R12 (Release) nur mit OK.

## 13.12., Mittag – Y1, Y5 erledigt; Y10 fast; Y2 in Arbeit

- Y1 abgehakt (beide Boards, Nachweise in PLAN.md): eigentliche Ursache
  bei 20min.ch war die verlassene JS-Seite, die im Cache weiterlud
  (`hlcache.c`-Kopie gibt sie frei, `script.c` bricht ihre Skript-Abrufe
  ab), dazu Bildcache-Grenze, `loading="lazy"`, Bild-Reserve 2 MB und
  verkleinertes Dekodieren grosser Bilder (Abweichung eingetragen).
- Y5 abgehakt (README). Y10: Waveshare komplett inkl. Doom gedreht;
  Guition alles ausser Doom (SD-Karte steckt im Waveshare) – offen,
  Abweichung eingetragen. Drehung ist auf beiden Boards wieder aus.
- Y2: HTML-Grenze jetzt nach freiem Heap (`c/abruf.c`: min. 512 KB,
  Reserve 5,5 MB, max. 4 MB), Speicherfehler einer JS-Seite → ohne JS neu
  laden (`ohne_js.c`, Hook in `browser_window.c`-Kopie). Board-Messung:
  20min.ch jetzt ganz (835 KB); Wikipedia „RISC-V“ ohne JS bei 4 MB
  Reserve 776 KB, dann beim Scrollen „Speicher voll“ → Reserve 5,5 MB.
  Messwert: Wikipedia ohne JS braucht 29,9 MB Heap (PC i686), Board 10,5 MB.
  Offen: ohne JS manchmal Fehler 20 bei ~324 KB statt gekürzter Anzeige
  (Details in PLAN Y2). Nichts davon committet; alle_tests noch nicht
  gelaufen. Proxy (Port 8899) läuft evtl. noch im Hintergrund.
- Guition-OS-Partition 99,2 % voll (48 KB frei)! Waveshare 97,1 %.
- Auf den Boards läuft Autopilot-Firmware – am Ende normale Firmware
  flashen (beide), C6 nie.
- Danach: alle_tests, Firmware beide Boards, Review-Subagent, Commit,
  Push; dann Y3, Y4, Y7.

## 13.12. – X2–X4 fertig, gepusht; weiter mit Y

- X1–X4 abgehakt (Nachweise in PLAN.md X). Guition: 2-h-Extremtest Lauf 6
  alles richtig (Seed 20261206, 186 Szenarien, 0 Abstürze/Neustarts/
  Hänger). WLAN-Update Guition: erfolg, sha, abbruch, fremd, defekt am
  Board bestanden. Waveshare-Gegentest (X4) Lauf 8: alles richtig (81/81).
- In X4 behoben: Doom lädt die WAD von der SD (Abweichung), Spiel-Tipper
  ab Spielschleife, 50 ms vor dem Neustart ins Spielabbild, Hänger-Zählung
  bei Spielwechseln, grosse Programme starten notfalls mit kleinerem Heap
  (Browser neben Musik am Waveshare), Diagnose bei „Speicher voll“,
  Startmenü schloss sich bei Fokuswechsel ohne Tipp bzw. nie beim Tipp
  auf den Desktop.
- Beide Boards tragen wieder die normale Firmware (kein Autopilot, keine
  Testquelle); C6 nicht angefasst. OS-Partition fast voll: Guition 98,4 %,
  Waveshare 96,3 % – bei Y beachten.
- Offen beim Nutzer: Y6 (nichts brennen – bleibt offen), Y8/Y9 laut Plan.
  Nächster Punkt: Y1.

## 07.12. – Wochenabschluss, weiter am Samstag 12.12.

- Auftrag (Guition): X2 Extremtest 2 h, X3 WLAN-Update Guition, X4
  Gegenprüfung Waveshare, dann pushen (PLAN.md X2–X4). Kein Release, kein
  Web-Flasher, C6 nie flashen.
- X2: 17 Fehler behoben (Liste in PLAN.md X2). Lauf 5: alle 186
  Szenarien, 0 Guru/Panic/Neustarts/Hänger, aber 3× Browser-Absturz.
  Gefunden und behoben: libcss-Doppelfreigabe (Bloom) + Kern lehnt doppelte
  Freigaben ab + Absturzmeldung mit Rücksprung und Stapeladressen.
  Board-Kurztest danach: Absturz bleibt, jetzt mit Stapel →
  `fbtk_text.c:589` `strcmp(NULL)` von `browser_window.c:4219`. **Da
  weitermachen.** Werkzeuge: `werkzeuge/board/extrem_lauf.ps1` (Guition
  COM6, Waveshare COM3), Auswertung `extrem_auswertung.py`; Mini-Ablauf
  „Szenario 70 ×6“ mit `werkzeuge/board/mini_szenario.py` (aus `extrem_autopilot.txt` eines vollen Ablaufs), dann `extrem_lauf.ps1 -Ablauf <ordner>`.
- Die SD-Karte des Waveshare steckt im Guition (Tests nur im eigenen
  Testordner); für X4 zurück ins Waveshare. Auf dem Guition läuft noch die
  Extrem-Firmware.
- Gepusht am 07.12.: die behobenen Fehler (Stand esp32-os), X2–X4 offen.

## 05.12., abends – PR #3 übernommen, Release 1.0.8

- Waveshare mit 1.0.8 grün (Start, Wikipedia, App-Store, Dauertest 30 min:
  0 Abstürze). PR #3 in esp32-os und main übernommen (aramix Autor bzw.
  Co-Autor), Release 1.0.8 (`docs/nachweise/v108/`).

## 05.12. – PR #3 (Guition) halb fertig, wartet auf das Waveshare

- Zweig `guition` (lokal, nicht gepusht): PR #3 übernommen und integriert,
  Guition getestet (0 Abstürze, Fotos in `docs/nachweise/pr3/`), Review
  behoben. Original-Firmware des Guition gesichert in `sicherung/`.
- Weiter: Waveshare an USB TO UART anschliessen → Tests wie 1.0.7
  (`q21_lauf.ps1 -Browser` mit Wikipedia, `d23_lauf.ps1` App-Store) und
  `m4_lauf.ps1 -Minuten 30`; wenn grün: `guition` in `esp32-os` übernehmen,
  pre-push, main pushen; PR-Kommentar zeigen (nicht posten).
- README-Zeile „Adafruit Blog“ (Press) liegt noch im Stash `adafruit-readme`.

## 29.11., abends – Release 1.0.7

- Fehlerseite des Browsers folgt der Sprache, Logzeilen während Fotos
  bleiben erhalten, Leistenzustand je Tab, Taskleisten-Knöpfe nach Slot.
  Wikipedia am Board ohne Abbruch (Ursache des einmaligen Abbruchs offen,
  Abweichung), Review-Befund 8 bewusst nicht geändert (Abweichung).
- Alle Tests grün, Board-Kurztest 0 Abstürze, Paket und Datenschutz-Check
  sauber (`docs/nachweise/v107/`); Veröffentlichung siehe
  `webflasher_1.0.7.txt`.

## 29.11., 17:20 – 1.0.7 vorbereitet (nicht veröffentlicht)

- Meldungsleiste im Browser folgt der Sprache, Englisch Standard (Foto
  `docs/nachweise/v107/meldungsleiste_englisch.png`).
- Neuer-Nutzer-Ablauf am Board ohne Absturz; 3 Fehler notiert
  (`docs/nachweise/v107/neuer_nutzer.txt`), nicht behoben.
- VERSION 1.0.7, CHANGELOG, Release-Entwurf; veröffentlicht wird erst mit
  deinem OK.

## 29.11., 16:05 – Release 1.0.6 veröffentlicht

- Mit deinem OK, ohne neuen Dauertest. Alle Tests grün, Paket gebaut,
  Datenschutz-Prüfung der 9 Dateien sauber, GitHub-Release v1.0.6
  (neuestes), Web-Flasher liefert 1.0.6 (`docs/nachweise/v106/`).
- Release-Text nennt ehrlich: Q2-Korrekturen, Meldungsleiste (nur
  Deutsch), Ko-fi; bekannte Probleme inkl. Wikipedia-Abbruch am Board.
- Spenden (vorher am 29.11.): FUNDING.yml (Ko-fi), README-Abschnitt,
  Footer-Link im Web-Flasher; was nur du einstellen kannst, steht in
  `promo.local/sponsors.md` (lokal).

## 29.11., 15:05 – Q2 Qualität 1.0.6: Stand bei Arbeitsende

- **Q2.1** Tastatur Schnelltippen (Notizen und Browser, je 10 min am Board,
  0 Abstürze, Text richtig) – erledigt; den ursprünglichen Absturz konnte
  ich nicht nachstellen (Abweichung), behoben wurden verlorene Tipps und
  die halb gezeichnete Tastatur.
- **Q2.2** hellblaues Aufblitzen – erledigt (Log-Nachweis, Startfarbe,
  kein Bild vor dem ersten Fenster, halbe Fenster werden gehalten).
- **Q2.3** weitere Bildfehler – erledigt: 7 Fehler mit Foto vorher/nachher
  (`docs/nachweise/q2_3/q23_liste.txt`); Startmenü am Board 20 von 20
  Tipps, am Ende zu.
- **Q2.4** Browser-Meldungsleiste – erledigt („Lädt … N KB“, „Seite zu
  gross“, „JavaScript-Speicher voll“, „Fehler beim Laden: …“; Fotos PC und
  Board in `docs/nachweise/q2_4/`). „Seite zu gross“ nur am PC fotografiert
  (Abweichung).
- **Review Q2** (Subagent): 5 von 8 Befunden behoben, je mit Test (Schirm
  zeigte beim Halten kurz einen alten Stand; Programm, das ohne Pause neu
  zeichnet, stand still; Iframes zählten als neues Laden; rote Leiste
  blieb ohne Fehlerseite; alte Knöpfe galten bis 12.2). 3 offen mit
  geringer Sicherheit (PLAN, Abweichung „Review Q2 Rest“).
- **Q2.5** Dauertest 75 min am Board – erledigt: **0 Abstürze, 0
  Neustarts, 0 Startfehler**, interner RAM 218 → 214 KB (−4 KB)
  (`docs/nachweise/q2_5/`). Zweiter Lauf mit den Review-Korrekturen 1
  und 3: ebenso 0 Abstürze, 0 Neustarts, −4 KB. Korrekturen 2, 4, 7 nur
  mit Tests und Firmware-Bau (nicht im Dauertest).
- Offen: Ursache des Lesefehlers bei Wikipedia am Board; Review-Rest;
  thashview-Text englisch (KolibriOS-Original). Kein Release gemacht.

## 29.11., 01:30 – Vorfall bei einem Testlauf (behoben)

- Ein Schnelltipp-Lauf im Browser traf das Textfeld der Testseite nicht
  (NetSurf zeichnete es nur 168 px breit); die Tastatur kam nicht, und die
  Tipps landeten 4 Minuten im Browser und auf dem Desktop. Dabei wurden
  Dateimanager, Einstellungen, Musik, Notizen und Info geöffnet.
- **Geändert wurde nur die Helligkeit (8 → 6)** – wieder auf 8 gesetzt
  (einmaliger Entwicklungsschalter `ESP32OS_HELLIGKEIT_SETZEN`, Log
  „Helligkeit 8 gespeichert: true“). Alles andere geprüft und
  unverändert: Sprache, Bildschirm aus, Ruhe, Lautstärke, Layout,
  Hintergrund, 3 bekannte WLAN-Netze; SD-Karte (16 vollständige Listen der
  Wurzel gleich, 26 Einträge), Papierkörbe leer, interner Speicher gleich.
- Lehre (gilt ab jetzt): vor jedem langen Tipp-Lauf ein kurzer Vorlauf mit
  Foto, das die Tastatur an der erwarteten Stelle zeigt; Koordinaten aus
  einem echten Board-Foto.

## 29.11., 00:40 – Q2.2 erledigt, Q2.1 wieder offen (Browser)

- **Q2.2 hellblaues Aufblitzen:** Ursache am Board im Log nachgewiesen –
  nach dem Einschalten 166 ms lang ein Bild nur aus dem Kern-Hintergrund
  0x3A6EA5 (hellblau), weil noch kein Fenster da war. Behoben (Startfarbe
  überall, kein Bild vor dem ersten Fenster). Ausserdem zeigt der Kern ein
  Fenster nicht mehr halb gezeichnet (wartet bis zum Ende des Neuzeichnens,
  höchstens 100 ms). Nachweis `docs/nachweise/q2_2/`.
- **Q2.1:** Du schreibst, der Tippfehler kam im **Browser** vor – Punkt
  wieder offen, nächster Schritt: Schnelltippen im Browser nachstellen.
- **C5:** von dir separat erledigt, im PLAN vermerkt.

## 28.11., 20:10 – Q2 Qualität 1.0.6 begonnen (Q2.1 Tastatur)

- Q2.1–Q2.5 im PLAN (89ba3b1). C5 fertig, `main` gepusht (93dfd6e).
- **Q2.1 bisher:** Schnelltippen am Board nachgestellt (Autopilot
  `werkzeuge/board/q21_lauf.ps1`, 20 Tasten/s, zwei Finger, Rollover,
  Tippen direkt nach Shift/123, Enter, in einer ungespeicherten Notiz).
  In 2 × 2 Minuten **kein Absturz und kein Neustart** im Log – aber zwei
  echte Fehler gefunden:
  1. **Tipps gingen verloren:** Der Kern hatte je Fenster nur *einen*
     Platz für einen gedrückten Knopf; kam der nächste Tipp, bevor die
     Tastatur den vorigen abgeholt hatte, war er überschrieben (nach 2 min
     standen nur 5–40 Zeichen da). Jetzt eine Warteschlange (32).
  2. **Halb gezeichnete Tastatur sichtbar:** Jeder Wechsel Shift/123
     zeichnete die ganze Tastatur neu („Neuzeichnen beginnen“ löschte alle
     Knöpfe, Grund füllen, 60 Tasten neu) – Fotos zeigen die Tastatur halb
     leer, Tipps in dieser Zeit gingen ins Leere. Jetzt wird jede Taste an
     ihrer Stelle übermalt, die Knöpfe bleiben bestehen.
  **10-Minuten-Lauf mit beiden Korrekturen: 0 Abstürze, 0 Neustarts,
  Tastatur in allen Fotos vollständig, Schlussfoto „esp32 os test“** –
  Q2.1 abgehakt (`docs/nachweise/q2_1/`).
  Hinweis Tests: einmal wich `d8_tastatur` nur in der Taskleiste ab
  (Eintrag „Notiz“ nicht hervorgehoben, Zeitfrage unter Last der ganzen
  Testreihe); allein 3× und in der Wiederholung der ganzen Reihe grün. Ein „Absturz ohne
  Meldung“ liess sich mit dem Autopiloten bisher nicht auslösen;
  vermutlich war das, was man sieht, die halb leere, nicht reagierende
  Tastatur. Der Autopilot geht nicht durch den echten Touch-Treiber
  (GT911); dessen Code ist geprüft (höchstens 5 Punkte, Grenzen sicher).

## 28.11., abends – C5 vorbereitet (nichts abgeschickt)

Alles liegt lokal in `promo.local/` (nicht im Repo). Einstieg:
`promo.local/UEBERSICHT.md`.

- **30 Stellen** (`kontaktliste.md`): 8 Subreddits (r/esp32, r/osdev,
  r/itrunsdoom, r/coolgithubprojects, r/rust, r/embedded, r/RISCV,
  r/quake), 11 Mails/Formulare (Adafruit, Elektor, Make, Golem, The
  Register, Embedded Rustacean, Changelog, atomic14, Jeff Geerling,
  bitluni, This Month in Rust OSDev), 7 Communities (Show HN,
  KolibriOS-Forum, OSDev-Forum, Rust Users Forum, esp32.com Showcase,
  Hackster.io, Hackaday.io), 4 awesome-Listen (awesome-esp32,
  awesome-esp-rust, awesome-embedded-rust, awesome-os; awesome-rust erst
  ab 50 Sternen).
- Je Stelle: Weg, Regeln, fertige englische Nachricht (locker,
  kleingeschrieben, angepasst). Nur Fakten aus dem Repo (`fakten.md`).
- **Zeitplan** ab Mo 30.11., höchstens 2 Reddit-Posts pro Tag.
- **Einsetzen musst du:** `PROTON-ADRESSE` (9× in mails.md), einen
  Video-/Foto-Link vom Board für awesome-esp32, 1–2 Sätze „why“ für
  Hackaday.io, die YouTube-Mailadressen von atomic14/bitluni.
- **Wichtig:** Mehrere Stellen lehnen KI-Projekte ab (OSNews, r/opensource,
  r/programming); darum sagt jede Nachricht offen, dass Claude Code
  geholfen hat. Reddit-Regeln konnten nicht direkt gelesen werden – vor
  jedem Post die Sidebar lesen.
- **Repo:** 9 Topics ergänzt, GIF oben in der README, Social-Preview-Bild
  `docs/press/social_preview.png`. **Hochladen musst du selbst:** Settings →
  Social preview → Edit → Upload → die Datei wählen.

## 28.11., 16:30 – 1.0.5 veröffentlicht

- Dauertest 9 auf dem Release-Stand: 75 min, **0 Abstürze, 0 Neustarts**,
  interner RAM 218 → 214 KB (`docs/nachweise/q4/dauertest9.txt`).
- Release **v1.0.5** auf GitHub (neuestes, 9 Dateien), main f19bc48;
  README, CHANGELOG, Pressemappe auf 1.0.5.
- **Web-Flasher liefert 1.0.5** (geprüft: manifest 1.0.5, alle Abbilder
  gegen SHA256SUMS OK; erster Deploy-Versuch schlug bei GitHub fehl, der
  zweite ging) – `docs/nachweise/v105/webflasher_1.0.5.txt`.
- C4 abgehakt. Jetzt: **C5** (Werbematerial in `promo.local/`, nichts wird
  abgeschickt).

## 28.11. – weiter nach Wochenlimit

- Deine Antworten: Doom – du hast keine `DOOM1.WAD` und hast nichts daran
  gemacht. Doom startet deshalb nicht (Hinweis „Spieldaten fehlen“ im
  Desktop); es gibt kein Doom-Pressefoto. Die Ursache des Löschens vom
  23.11. bleibt offen (siehe Befund unten). Das Programm Doom selbst ist
  installiert (App-Store-Test, bytegleich zum Release).
- OK für die Ogg-Testdatei: CC0-Datei von Wikimedia Commons eingebaut,
  Abweichung „D2 Ogg-Testdatei“ damit erledigt.
- Neuer Punkt C5 (bekannter machen) nach C4 im PLAN – beginnt erst nach
  Release 1.0.5 mit deinem OK und Web-Flasher 1.0.5.

## Halt 27.11., 17:55 – Wochenlimit erreicht (100 %, Halt ab 97 %)

- Abgehakt seit 15:25: **D2** (Ogg am Board), **D3** (Doom entfernt und aus
  Release v1.0.4 neu geladen, bytegleich), **SD** (40 min, 0 Abstürze).
- Review-Subagent Teil D: 5 Befunde behoben (9f08fa4: OTA-Sperre, halbes
  App-Abbild löscht Kopf, Startplatz geschützt, Ogg-Speicher ohne Abbruch,
  Ausrichtung). Offen als Hinweis: `d23_lauf.ps1` entfernt Doom ohne
  vorherige WLAN-Prüfung (nur Testwerkzeug).
- Alles auf `esp32-os` committet, nicht gepusht (main hat nur die
  Pressefotos).
- Nächster Punkt: **R12/C4 1.0.5 vorbereiten** – Paket, letzter Dauertest,
  Release-Check, dann dein OK. Dazu: Browser-Pressefoto mit „No JS“ neu,
  Doom-Foto nach WAD, freie Ogg-Datei (dein OK zum Download).

## Übergabe 27.11., 15:25 (Wochenlimit 94 %, Halt bei 97 %)

- **Pressefotos veröffentlicht** (dein OK): `docs/press/` auf main, 11 Bilder
  und README (englisch). Offen: Doom-Bild (WAD fehlt, siehe Befund unten),
  Browser-Bild noch mit „Ohne JS“ (Beschriftung ist jetzt übersetzt –
  `netsurf/c/ohne_js.c`, `build.rs`; Bild neu nach PC-Bau von netsurf, der
  die Board-Quellen erzeugt). Skript: `werkzeuge/board/presse_lauf.ps1`.
- **D3 App-Store:** Code fertig (Programm, Katalog, Kern-Schnittstelle
  `Abbilder`, Firmware `GitHubAbbilder`, update.c ohne Startplatz-Wechsel),
  Entfernen von Doom/Quake mit Bestätigung, PC-Test `desktop/tests/appstore.rs`
  grün, Abweichung „D3 einkompilierte Programme“ in PLAN. Am Board: Programm
  läuft (Pressefoto). Offen: Board-Nachweis Entfernen/Download per Autopilot
  (`werkzeuge/board/d23_lauf.ps1`, Lauf 2) – erst wenn die Doom-WAD wieder da
  ist (sonst ist Doom nach dem Download nicht prüfbar).
- **D2 Ogg:** Code und Tests fertig, am Board spielt eine Ogg-Datei
  (Pressefoto, lokale Datei über `ESP32OS_OGG_TEST`). Offen: frei
  lizenzierte Ogg-Datei fürs Repo (braucht dein OK zum Download) und der
  Log-Nachweis (`d23_lauf.ps1 -OggDatei …`).
- Neu: Wetter-Argument `zeigen:Breite:Länge:Name` (zeigt ohne zu speichern),
  `ESP32OS_SPRACHE` (feste Sprache im Entwicklungs-Build), `ESP32OS_DATEN_LISTE`
  (Inhalt von /daten ins Log), englisches Test-PDF `quickstart.pdf`.
- Danach: Stabilitätsrunde nach Teil D, dann 1.0.5 (Paket, Dauertest, dein OK).

## Befund 27.11., 14:30: Doom-Daten im internen Flash gelöscht

- Beim Pressefoto von Doom: `DOOM1.WAD` fehlt intern (`/daten/doom/`) und auf
  der SD (`ESP32-OS/doom/`) – Doom startet nicht. Du hast nichts daran
  gemacht.
- Nur gelesen (Diagnose-Build `ESP32OS_DATEN_LISTE`, `espflash read-flash`
  der Partition `daten`): der ganze Ordner `doom/` fehlt (WAD und
  Spielstände). 3989 von 4096 Sektoren der Partition sind gelöscht (0xFF),
  keine Spur der WAD – die Partition wurde ganz gelöscht bzw. neu angelegt,
  nicht nur ein Eintrag verloren.
- Zeitraum: zuletzt geladen 23.11. 12:23 (Log o4_3_doom); ältester Eintrag
  im neuen Dateisystem 23.11. 21:30; um 18:30 (O8, Web-Flasher 1.0.1) waren
  die Einstellungen noch da. Also zwischen 18:30 und 21:30 am 23.11.
- Kein Code der Firmware löscht die Partition (geprüft: Löschen nur im
  Dateimanager/Papierkorb, Flashtest nur in esp32os_b, Update nur in den
  Programmplätzen). Möglich: „Erase device“ im Web-Flasher oder Formatieren
  nach einem fehlgeschlagenen Einbinden (`format_if_mount_failed`, ohne Log
  in diesem Zeitraum). Nicht abschliessend geklärt.
- Dazu: `/daten/settings` liefert beim Auflisten ~140 Einträge, die sich
  nicht öffnen lassen (EINVAL) – Hinweis auf beschädigte Verzeichnisdaten.
  Die Einstellungen selbst (esp32os.ini, .bak) sind lesbar.
- Wiederherstellen geht nur mit der WAD: `DOOM1.WAD` nach `ESP32-OS/doom/`
  auf die SD legen, Doom kopiert sie beim nächsten Start. Die Spielstände
  sind verloren. Bis dahin kein Doom-Pressefoto.
- Nebenbefund: Entwicklungs-Build mit `KONSOLE_START=doom` direkt nach dem
  Flashen → esp32os wurde vor dem Gültig-Melden verlassen, der Rollback
  verwarf ihn, doomapp ohne Spieldaten startete danach immer wieder neu.
  Nur im Entwicklungsweg; das nächste Flashen behob es. Spiele für Fotos
  künftig per Tipp starten.

## Release 1.0.4 veröffentlicht (27.11., 09:05 – mit deinem OK)

- Tag `v1.0.4` auf main 684e829 (geprüfter Stand), GitHub-Release mit allen
  9 Dateien (als „latest“ markiert).
- Web-Flasher aktualisiert (Workflow-Lauf erfolgreich) und geprüft: die
  Seite liefert Manifest „1.0.4“, alle 6 Abbilder bytegleich zum Release
  (`sha256sum -c` gegen SHA256SUMS: OK, Manifest identisch).
- README: 1.0.4, Web-Flasher installiert 1.0.4, Zahlen und Dauertest.

Als Nächstes (dein Auftrag): 1.0.5 – zuerst der Review von PR #3, dann M7,
M6, M8 nach PLAN.

## 1.0.5 – Stand 27.11., 11:30

- **M7 erledigt:** Browser-Heap mit Treap (First-Fit nach Adresse in
  O(log n)); 30 Testseiten am Board ohne Stillstand, ohne „Speicher voll“,
  0 Neustarts. Gleiche Verteilung wie vorher (kein Mehr-Verschnitt).
- Am Board läuft jetzt der Entwicklungsstand (1.0.4 + M7), nicht mehr die
  Release-Firmware.
- **M8 erledigt:** 40 min Stabilitätsrunde mit absichtlich fast leerem
  System-Heap (600 KB): 0 Abstürze, 1178 Ablehnungen statt Absturz.
  Abweichung: bei ganz leerem System-Heap erscheint die Meldung „Programm
  nicht gestartet“ nicht (nur im Log) – PLAN „Abweichungen“.
- **M6 abgeschlossen:** zwei statt drei Bildspeicher würden 1,5 MB für den
  Browser bringen, halbieren aber die Bildrate beim Blättern (47 → 27,5) –
  gemessen und verworfen; Programmcode aus dem Flash nicht versucht (bremst
  alles). Als Abweichung in PLAN.
- Teil M ist damit fertig. **Für Teil C und D brauche ich deine
  Entscheidungen:** C2 (eigene C6-Firmware flashen), D2 Ogg (Vorbis-Dekoder
  als Fremdcode herunterladen, z. B. stb_vorbis, Public Domain/MIT), D3
  (was soll der App-Store anbieten). Ohne sie gehe ich an BR2 (Browser
  weiter verbessern), dann SD-Stabilitätsrunde.
- **BR2 abgeschlossen** (30/30 Seiten ohne vorzeitiges Ende; die 8
  abgeschnittenen Seiten und JS-Speicherfehler sind speicherbedingt, als
  Abweichung). **Vorlauf zur SD-Runde** auf dem Stand mit Treap-Heap: 40 min
  alle Programme, 0 Abstürze (`docs/nachweise/sd/vorlauf_treap.txt`). Die
  SD-Runde selbst folgt nach Teil D.
- **Deine Entscheidungen 27.11.:** D2 Ogg mit stb_vorbis (aktuell, offizielles
  Repo) – eingebaut; C2 bleibt liegen (Abweichung); D3 App-Store mit Spielen,
  PasswordGen, TinyHashView und den laufenden KolibriOS-Programmen aus T1,
  nur GPL-2.0-kompatibel, mit Prüfsumme, über GitHub Releases; BR2-Grenze ok;
  1.0.5 erst nach D2, D3 und der SD-Runde, dann OK erbitten.
- **PR #3:** nichts posten. Nach dem Push von aramix erledigt: Konflikte,
  Updater; C:/ec mit Rückfall ok. Offen: Änderungsvermerk im Kopf von
  esp_lcd_st7701_mipi.c, cmake_utilities fest pinnen. Mergen erst mit dem
  Guition-Board und Test beider Boards; bis dahin nichts am Web-Flasher.
- Fehlerbilanz seit 1.0.3 (deine Frage): 38 gefunden, 34 in 1.0.4 behoben;
  offen waren DuckDuckGo-Logo, M7 (jetzt behoben), „€“ auf der Tastatur,
  einmaliger Tonausfall beim Start (ES8311, nicht nachgestellt).

## Review PR #3 (aramix, Guition JC4880P443C_I_W) – 27.11., 09:40

**Empfehlung: Änderungen anfragen** (nicht aufteilen nötig; nicht gemergt).
Die Arbeit ist sorgfältig und für Waveshare am Board ohne Rückschritt –
vor dem Übernehmen braucht sie aber diese Punkte.

Geprüft:
- **Diff vollständig gelesen** (52 Dateien, +2523/−206; davon ~1600 Zeilen
  mitgelieferter Treiber `esp_lcd_st7701`).
- **PC-Tests auf dem PR-Stand:** alle grün (FEHLER=0), `pudding-core` 51/51
  inkl. der neuen Tests (Bildaufteilung ×1,25, Touch-Umrechnung, Updater
  ignoriert `guition-*`).
- **Board (Waveshare, PR-Firmware):** Boot, Touch GT911 (0x5D), Display
  HX8394, Desktop, WLAN verbunden in 4,5 s, Update-Prüfung beim richtigen
  Repo (HTTP 200, „Version aktuell“ = v1.0.4), abgelaufenes Zertifikat
  abgelehnt; Rundgang aller 19 Programmfenster ohne Fehler, 0 Abstürze.
  Danach wieder die 1.0.4-Firmware aufs Board. Guition selbst nicht
  testbar (Board noch nicht da).

Gut gelöst:
- Board per Cargo-Feature; falsche sdkconfig/Feature-Kombination ist ein
  Übersetzungsfehler. Waveshare bleibt Standard.
- **Updater:** Waveshare wählt genau `…/esp32os.bin`; Guition-Dateien
  heissen `guition-…` und werden nie gewählt (Test). Guition hat kein
  Update über WLAN.
- **Web-Flasher/Pages:** Board muss gewählt werden (keine Vorauswahl), ein
  Board ohne Manifest im Release wird gesperrt; der Workflow prüft die
  Prüfsummen je Board und bricht ohne Manifest ab.
- **Release-Skript Guition:** eigener Ordner, `guition-`-Präfix, prüft auf
  WLAN-Daten, Heimverzeichnis, Benutzername und Spieldaten.
- **Lizenz:** `esp_lcd_st7701` mit SPDX Apache-2.0 (Espressif), voller
  Lizenztext, Herkunft (esp-iot-solution, Commit 61935c3) und Eintrag in
  THIRD_PARTY_NOTICES.

Änderungen anfragen:
1. **Konflikte mit dem heutigen Stand:** README.md und
   `firmware/src/foto.rs` (Fotopause des Autopiloten); dazu ein Konflikt,
   den Git nicht meldet: die CPU-Ausgabe (S3, `pipeline.rs`) fragt
   `l.scale == 2` ab – das Feld heisst im PR `scale16`; sie muss auf
   `scale16 == 32` ohne Ränder umgestellt werden und bei ×1,25 aus bleiben
   (sonst baut es nicht bzw. Guition gäbe falsch aus). Bitte auf den
   aktuellen Stand bringen. Hinweis für uns: `main` ist ein Spiegel von
   `esp32-os` – übernommen wird auf `esp32-os` (mit Nennung des Autors),
   nicht per Merge-Knopf.
2. **Fester Pfad `ESP32OS_EC = "C:/ec"` in `.cargo/config.toml`:** ein
   lokaler Windows-Pfad als Vorgabe für alle; besser wie unter macOS/Linux
   im Bau-Skript setzen (`bauen_flashen.ps1`) und in `idf_component.yml`
   mit klarer Fehlermeldung, wenn er fehlt.
3. **Apache-2.0 §4(b):** `esp_lcd_st7701_mipi.c` ist geändert (Init-Folge
   ersetzt, Lesen der Panel-ID entfernt) – im Dateikopf braucht es einen
   sichtbaren Änderungsvermerk. Ausserdem: woher genau stammt die
   Init-Folge (Guition-Demo) und unter welcher Lizenz steht sie? Bitte
   Quelle nennen.
4. **Updater-Falle bei eigenem Repo:** baut jemand Guition mit
   `ESP32OS_UPDATE_REPO`, lädt der Updater `esp32os.bin` – aus dem
   offiziellen Repo wäre das das Waveshare-Abbild (Bildschirm dunkel).
   Besser: Dateiname je Board (`guition-esp32os.bin`) im Updater, oder
   Guition + `ESP32OS_UPDATE_REPO` als Übersetzungsfehler.
5. **Reproduzierbarkeit:** der mitgelieferte Treiber zieht
   `cmake_utilities: 0.*` ungepinnt aus der Registry – bitte feste Version
   (oder die Abhängigkeit entfernen, sie dient nur dem Versionsmakro).

Fallstrick beim Testen (für den Rebase): PR-Stand und Hauptstand bauen
über dasselbe Laufwerk `O:` in denselben Bauordner `C:\eo`, und NetSurf
schreibt seine Dateiliste in den gemeinsamen Ordner `C:\ns\3.11\erzeugt`.
Nach einem PR-Bau übernahm Cargo die PR-Fassung von `pudding-core`
(Dateizeiten), und die Liste zeigte auf den Worktree. Abhilfe: Dateizeiten
der Quellen neu setzen, `cargo test --release --no-run` in `esp32/netsurf`.

Nicht in diesem Review: Guition-Hardware (Ton, SD, Quake laut PR selbst
ungetestet). Einen Kommentar auf GitHub habe ich nicht geschrieben – sag,
ob ich die Punkte als Review-Kommentar posten soll.

## Zusammenfassung (26.11., 21:00 – Abschluss dieser Sitzung)

**Fertig (mit Nachweis, gepusht):** Q1 Rundgang, Q2 Wetter-App, Q3 Browser
(JS-Fehler 61 → 17, CSS var/calc/rgb/logische Eigenschaften, 30/30
Testseiten ohne vorzeitiges Ende), SC-Stabilitätsrunde (40 min, Konsole,
Ruhezustand, 0 Abstürze). Q4: Review behoben, PSRAM-Leck (~1 MB/h, schon
in 1.0.3) gefunden und behoben, Dauertest 75 min mit 0 Abstürzen und
stabilem System-Speicher. Release 1.0.4 gebaut und geprüft (release/v1.0.4,
docs/release/v1.0.4.md) – **nicht veröffentlicht**. Neu angefangen: D2 MIDI
im Musikplayer (PC-Tests grün).

**Offen:** Q4 – internes RAM-Leck ~9 KB/75 min (schon in 1.0.3, Ursache
eingegrenzt, nicht gefunden; nächster Schritt Heap-Spur mit Aufrufstelle).
S3 (≥ 30 fps beim Blättern), D2 Ogg und Board-Nachweis, SD, R12. Funde M7
(Browser-Heap langsam), DuckDuckGo-Logo am Board.

**Deine Entscheidungen:**
1. Release 1.0.4 freigeben? (einziger bekannter Mangel: das kleine
   interne Leck wie in 1.0.3)
2. C6-Firmware flashen für C2 (WLAN 6)?
3. D3 App-Store: was soll installierbar sein?
4. Ogg: Fremdcode (Vorbis-Dekoder) herunterladen und einbauen?

## Jetzt

- **26.11., 19:00 – Halt auf Wunsch (PC wird gewartet):** alles committet
  und gepusht. Internes Leck: Korrektur `ins_programm` drin, aber Spur
  unverändert (Reste „thashview“) – Quelle weiter suchen (PLAN „Q4 interner
  RAM“). Danach Dauertest, Q4 abhaken; dann S3, D2. Release 1.0.4 wartet auf
  dein OK (Paket in release/v1.0.4).

- **26.11., 20:30 – Übergabe (Kontext fast voll):** gepusht main 53df144.
  Dauertest 4 bestanden bis auf das interne RAM-Leck (−9 KB/75 min). Spur
  dazu gelaufen: Reste u. a. „thashview“/„Open file“ nach Programmende →
  Verdacht Kern-Tabellen je Faden (datei::ORDNER …), siehe PLAN
  „Q4 interner RAM“. Nächster Schritt: Tabellen beim Fadenende leeren,
  leck_lauf wiederholen, dann Q4 abhaken. Danach S3, D2. sdkconfig.defaults
  von leck_lauf wiederhergestellt (git status sauber prüfen).

- **26.11., 18:30:** SC-Stabilitätsrunde bestanden (40 min, Konsole,
  Ruhezustand, 0 Abstürze) und abgehakt. PSRAM-Leck gefunden: Symbolkopien
  des Startmenüs im System-Heap (am Board ohne Abwickeln nie frei) –
  behoben; dabei eingeführter Mutex-Fehler (Neustart im ersten Versuch von
  Dauertest 4) ebenfalls behoben. Läuft: Dauertest 4 (75 min), alle Tests.
  Commit d8f4ef1 (nicht gepusht) enthält den Mutex-Fehler – erst nach dem
  Korrektur-Commit pushen.

- **26.11., 17:00 – Übergabe (Kontext 76 %):** Dauertest 3 (75 min): 0
  Abstürze, 0 Neustarts, kein Programm blieb offen – aber NICHT BESTANDEN
  wegen Lecks: interner RAM −9 KB (bekannt, M4) und System-PSRAM ~1 MB/h,
  und zwar im Kern-Allokator am Board (freier PSRAM + „Kern-System“ =
  konstant), in Stufen von ~108 KB je Runde, immer in Zeitfenstern mit den
  Notizen; am PC (Test `leck_system`, auch mit SD-Ordner) kein Leck.
  Nicht committet: Kern loggt beim Ende eines Programms den Zuwachs des
  System-Heaps („System-Heap: X endete, +N KB“, prozess.rs aufraeumen);
  Lecktest mit SD-Ordner. Läuft: SC-Stabilitätsrunde (38 min, mit
  Ruhezustand) als Board-Lauf mit dieser Zuordnung, alle Tests.
  Nächste Schritte: SC auswerten (Zeilen „System-Heap:“), Verursacher
  beheben, Dauertest 4; dann Q4 abhaken, Release-Paket neu bauen, OK
  erbitten. Danach S3, Teil D (D2 Ogg/MIDI).

- **26.11., 13:30 – Q3 abgehakt, Q4 läuft.** Q3: br11 30/30 Seiten, 0
  vorzeitig, JS-Fehler 61 → 17; offen: DuckDuckGo-Logo am Board
  (Abweichung). Test-Notizen gelöscht (3 Dateien, Log in
  docs/nachweise/q1). Release-Paket 1.0.4 lokal gebaut und geprüft
  (nicht veröffentlicht), Release-Text docs/release/v1.0.4.md.
  Dauertest 1 (75 min): **nach 53 min Neustart** – zwei nie geschlossene
  Wetter-Apps (Autopilot schloss das leere Fenster nach abgebrochener
  Ortssuche nicht) leerten den System-PSRAM, danach abort() bei 9 KB.
  Behoben: Wetter-App endet, wenn die erste Ortssuche ohne Ort abgebrochen
  wird; kein Programmstart unter 512 KB System-Heap (M8, Test). Läuft:
  Dauertest 2, alle Tests.

- **26.11., 09:20 – gepusht main bc1ae0c.** Auf origin/main lag dein PR
  „Add community health files (#2)“ (CODE_OF_CONDUCT, CONTRIBUTING,
  SECURITY, Vorlagen) – in esp32-os übernommen, Spiegel-Commit darauf
  (kein Force). Q3 Schritt 5 (document.currentScript) committet; br8:
  22 geladen, 8 abgeschnitten, 0 vorzeitig beendet; var() 8677 → 577.
  Einmal schlug `browser_im_kern_fenster` (i686) unter Last fehl (paralleler
  Firmware-Bau), einzeln und in der ganzen Suite danach grün. Läuft: br9.

- **26.11., 07:30 – Q3 weiter:** CSS-Vorbereitung eingebaut (var(),
  calc(), rgb(), logische Eigenschaften), committet 6567ee0. Board br6:
  CSS-Lücken var() 8677 → 597, calc() 1055 → 348, rgb() 468 → 90; JS-Fehler
  22 → 16 (out of memory 8 → 5). Fund: nach Seite 20 blieb der Browser
  wieder verwaist (Faden stand 30 s mit gesetzter Heap-Sperre), Seiten 21–30
  starteten nicht. Behoben im Kern: Anhalten trotz gesetzter Sperre, Heap
  wird verworfen (Belegen null, Freigeben nichts), Halter der Sperre im Log;
  Test `verworfener_heap_wartet_nicht`. Läuft: alle Tests, Board br7.

- **25.11., 23:10 – Halt (5-Stunden-Limit erreicht), NICHTS COMMITTET:**
  Arbeitsbaum enthält: Review-Korrekturen 1–7 (PLAN Q4), JS-Reserve jetzt
  je Laufzeit (js_quickjs.c; i686-Tests js_reserve_im_heap und
  ohne_js_rueckfall_speicher grün), CSS-Zählung (css_luecken.c, Kopie von
  libcss language.c, Test css_luecken_gezaehlt grün), Schalter
  ESP32OS_TESTNOTIZEN_LOESCHEN (noch nicht am Board gelaufen), README
  (Wetter-Foto, Standby-Zeile). Board-Lauf br5 (JS-Reserve je Fenster –
  war falsch: 8× out of memory statt 3) und CSS-Liste: var() 8677, -webkit
  1267, calc() 1055, border-radius 889 … (scratchpad br5/tabelle.md, noch
  nach docs/nachweise/br kopieren). Neu und NOCH NICHT eingebunden/übersetzt:
  `esp32/netsurf/c/css_vorbereitung.c` (var()/calc()/rgb()/logische
  Eigenschaften); geplante Feinkorrektur an `letzte_regel` (Tiefe 0) noch
  offen. Nächste Schritte: css_vorbereitung.c prüfen und über Kopien von
  content/handlers/css/css.c (process/convert/destroy) und select.c
  (inline) einbinden, Test, alle Tests, Firmware bauen, committen, Board-
  Lauf br6; dann Test-Notizen löschen (Dev-Build), m4-Dauertest, 1.0.4.

- **25.11., 21:45 – Nachtauftrag:** Q3 und Q4 fertig, 1.0.4 vorbereiten
  (nicht veröffentlichen), dann S, C, D. Kein Release, kein Web-Flasher,
  kein C6-Flash. Test-Notizen auf der SD löschen erlaubt. Läuft: Board-Lauf
  30 Seiten (JS-Reserve, CSS-Zählung), alle Tests nach den 7 Review-
  Korrekturen.

- **25.11., 22 Uhr – Übergabe:** gepusht main cedfbfa. Q1: Funde 1–4,
  6–8, 10, 11 behoben (Tastatur 31–33 Bilder/s, Randfälle-Test), offen nur
  Fund 5 (Test-Notizen, Frage) → Q1 kann abgehakt werden (Ersteinrichtung/
  Spiele-Start per PC-Tests, Board-Fotos `docs/nachweise/q1/`). Q2 erledigt.
  Q3: JS-Fehler 61 → 14; nächster Schritt: „out of memory“ (JS-Grenze 2 MB,
  `NS_JS_SPEICHER` in netsurf/build.rs) vorsichtig erhöhen und mit
  br_lauf messen; Diagnose „Zwangsbeenden … verwaist“ im Log beobachten.
  Dann Q4: Review-Subagent, 60-min-Dauertest (m4_lauf), Release-Vorbereitung
  1.0.4, OK erbitten. Board an COM3.

- **25.11., 21:40 – Übergabe:** Q3 Schritt 2 gepusht (JS-Fehler 61 → 14).
  Q1 Tastatur: schnelles Tippen am Board 15,9 Bilder/s, 174 725 px je Bild
  → nächster Schritt: Ursache der grossen Neuzeichnung je Tastendruck in den
  Notizen finden (PLAN Q1 Fund 7). fps_lauf hat die Phase
  „tastatur_schnell“ (noch nicht committet). Danach Q1-Randfälle, Q3
  Speicher für JS, Q4. Board an COM3.

- **25.11., 20:20 – Übergabe:** Q3 Schritt 1 (ES-Module überspringen) am
  Board gemessen: JS-Fehler 61 → 10. Neuer Stabilitätsfund: Browser nach
  Seite 20 „Verwaist“ (Faden nicht anhaltbar), Bereich bleibt im Pool →
  weitere Browserstarts „kein Speicher“. Nächstes: Grund je Faden loggen
  (kern/src/prozess.rs `zwangsbeenden`, Rückgabe Verwaist), br_lauf
  wiederholen, beheben. Danach Q3 weiter (Eigenschaften undefined, out of
  memory → mehr Heap), Q1-Rest, Q4. Board an COM3.

- **25.11., 19:30:** Q2 Wetter abgehakt (Board-Foto Zürich mit echten
  Daten), S1 abgehakt (Board: Median 26 ms, max 82 ms), Q1-Fotos nachher.
  Q3 Schritt 1: ES-Module überspringen (40 von 61 JS-Fehlern der 30
  Testseiten) – Test grün; BR-Lauf am Board für Nachher läuft. Nächste
  Schritte Q3: fehlende `Image`, `performance.timing`, `hasFeature`,
  Webpack-Worker-Chunks; dann Q1-Rest (Tastatur-fps, Randfälle), Q4.

- **25.11., 18:40 – Übergabe (Q-Auftrag):** Gepusht main 2a70783 (Wetter-App
  Q2 am PC fertig, Q1-Funde 1–4, 6, 8 behoben, WAV), Autopiloten neu
  (d003bc6, Menü jetzt drei Spalten). Board wieder an COM3. Läuft:
  `s5_lauf.ps1` → `scratchpad/q1_nachher` (19 Programme inkl. Wetter;
  liefert Q1-Nachher-Fotos und S1-Zeiten „Taskleiste: Eintrag N ms“).
  Nächste Schritte: (1) Auswertung: S1 abhaken, wenn alle Zeiten < 1 Bild
  (~35 ms); Fotos nach docs/nachweise/q1/; (2) Wetter am Board: Foto mit
  echten Daten (Autopilot: Wetter öffnen, Ort suchen) → Q2 abhaken;
  (3) Q1 Rest: Tastatur-fps mit schnellem Tippen messen, Randfälle;
  (4) Q3 Browser (JS/CSS-Lücken loggen, br_lauf); (5) Q4. Offene Fragen:
  Test-Notizen löschen?, D3 App-Store. Nutzer: 90-%-Grenze ignorieren.

- **25.11. nachmittags – Auftrag „Q: Qualität“ eingetragen** (PLAN,
  Abschnitt Q vor C/D). **Board nicht erreichbar:** am PC ist nur COM1 zu
  sehen, kein USB-TO-UART-Port (sonst COM3) – Board-Läufe (S1-Messung,
  Q1-Fotos) schlugen beim Aufspielen fehl. Bitte das Board an „USB TO
  UART“ anschliessen. Am PC erledigt: Q1-Funde 1–4 behoben (Startfehler
  sichtbar, Konsole ohne Fehlermeldung, Musiktext, Taskleisten-Titel), WAV
  im Musikplayer (D2). Wochenlimit 85 %.
  Nutzer 25.11.: „ignoriere die 90 % Grenze“ – Arbeit geht über 90 % weiter.

- **25.11., 6:10 – v1.0.3 veröffentlicht** (GitHub Release v1.0.3, main
  baa6f42, 9 Dateien; Web-Flasher bleibt 1.0.1). Vorher: SB am Board 40 min
  0 Abstürze, Paket geprüft. Board um 6:00 freigegeben (normale Firmware
  1.0.3), kein COM3-Zugriff mehr. Offen: M4 (Leck −7 KB/h), M6, S1-Board,
  S3 (≥ 30 fps), BR2, C2, SC/C4, D2, D3, SD/R12, T2, N1.

- **25.11., ~5:30 – OK des Nutzers für v1.0.3 („Ok veröffentliche“).**
  Vorgehen: Stabilitätsrunde SB abwarten (0 Abstürze Bedingung), Paket
  `release_paket.ps1 -Version 1.0.3`, Release-Check, `gh release create
  v1.0.3` auf main. Web-Flasher bleibt auf 1.0.1.

- **25.11., 2 Uhr:** S5 abgehakt (Board-Fotos aller 18 Programme vorher/
  nachher, `docs/nachweise/s5/`). Browser-Absturz behoben, Lecksuche lief
  danach ohne Absturz durch (3,6 KB in zwei Runden, Zuordnung offen).
  Gepusht: main dcf62e4. Läuft: M4 Lauf 6 (bis ~3:25). Danach: C3/D5
  Board-Nachweise. Wochenlimit 81 %.

- **25.11., 1 Uhr:** M4 Lauf 5: 0 Abstürze in 75 min, intern aber −8 KB.
  Lecksuche zweimal durch denselben Browser-Absturz (nach 629 s) beendet –
  Ursache gefunden und behoben (statische Sperre im Heap des Browsers,
  PLAN M4). Läuft: Tests + Build; danach Lecksuche erneut, S5-Board-Fotos,
  M4 Lauf 6.

- **24.11., 23:40:** Gepusht (main aae6bec): D1 Shell (Board-Foto), S5
  Fensterränder (PC-Test 21 Programme), Review-Befunde behoben, kleinere
  Dienst-Heaps. Läuft: M4 Lauf 5 (bis ~0:10; Browser startet jetzt, 2
  Startfehler nur wenn Einstellungen/Musik noch offen – Pool voll). Danach:
  S5 Board-Fotos vorher/nachher, M4-Auswertung.

- **24.11., 23 Uhr – Nutzer schläft, ich arbeite allein weiter.** Stand:
  C1 und D1 am Board nachgewiesen (Fotos `docs/nachweise/c1/`), S2
  abgehakt (17,8 → 25,2 Bilder/s), S3 gemessen (Grenze 55-Hz-Takt,
  Abweichung). Läuft: M4 Lauf 5 (Browser passt jetzt in den Pool), Review
  des Diffs. Danach: Commit/Push, C3/D4/D5-Board-Nachweise, M5.

- **Zwischenstand 24.11., 22:45:** M4 Lauf 4 (m4e) nach 25 min
  abgebrochen: 0 Abstürze, intern stabil (220 → 217 KB), aber der Browser
  startete nie („Fehler 30“) – er braucht 10,6 MB am Stück, das grösste
  freie Pool-Stück war 10,5 MB. Behoben: Dienste mit kleinerem Heap
  (@tastatur 256, @taskbar 256, @menu 384 KB; Spitzen am Board 54–56 KB).
  Neu am PC: **D1 Shell** – `>`, `>>`, `<`, Pipes, cat/grep/wc/head/tail/
  sort, Skripte; zwei Fehler der Original-Shell behoben (`ls -1`,
  Skript-Erkennung). **T1** ColibriOS geprüft (siehe Offene Fragen).
  Läuft: S3-Bildrate am Board (nachher), danach vorher, C1/D1-Foto, M4 Lauf 5.

- **Zwischenstand 24.11., 22:15:** M4 Lauf 3 (Pool, 4 MB Systemreserve)
  abgebrochen: dem System blieben nur 0,4–1,3 MB PSRAM (Fensterpuffer,
  WLAN, Kern) – zu knapp für neue Fenster. Jetzt 6 MB Reserve, dafür
  @icon 2,5 statt 4 MB (Spitze am Board 948 KB, PC-Test mit Hintergrundbild
  grün): System 3,4 MB frei, Pool 11,1 MB frei (Browser braucht 10,6).
  Läuft: M4 Lauf 4 (m4e). Fertig am PC: S1 Taskleiste per Ereignis (Test
  < 150 ms), S2 Dateimanager blättert nur die Liste (Test: gleicht dem
  Vollbild), S4 abgehakt. Vorbereitet: S3 Bildrate je Phase am Board
  (`s3_lauf.ps1`, Auswertung `s3_auswertung.py`), vorher/nachher für S2.

- **Zwischenstand 24.11., 22 Uhr (Vorrang M):** Programm-Pool gebaut
  (`kern::bereichspool`, PC-Test: 200 Runden Menü/Musik/PDF ohne
  Zerstückelung; Firmware reserviert ihn beim ersten Programmstart, Stand in
  der Speicherwacht). Läuft am Board: M4 Dauertest Lauf 3 mit Pool. Bereit:
  Lecksuche `leck_lauf.ps1` (Heap-Spur über 2 Runden), läuft danach.

- **M4 Dauertest Lauf 2 (75 min): 0 Abstürze.** Interner RAM 221 → 213 KB
  (kleines Leck, ~1 KB je 10 min) und 13 Startfehler grosser Programme
  wegen zerstückeltem PSRAM → M4 noch nicht erledigt. Nächstes: Leck mit
  der Heap-Spur suchen, Programmbereiche aus einem festen Pool.
- **Neu: Abschnitt S (Bedienung)** – Taskleiste im selben Bild, Dateimanager
  flüssig, fps-Messung der Oberfläche, Ersteinrichtung per X erledigt.
  Kommt nach den Speicher-Punkten M; Stabilität hat Vorrang. Läuft gerade:
  M4 Dauertest am Board (71 min).

- **24.11. abends: Board wieder angeschlossen** – Board-Tests laufen in der
  Reihenfolge von Vorrang M. Läuft: M1 Messlauf (`m1_lauf.ps1`, Mess-Build
  mit Stabilitäts-Autopilot, danach normale Firmware). Statisch (aus dem
  ELF): Variablen der C-Programme jetzt im PSRAM – statischer interner RAM
  199 → 166 KB. Erste Messung: unter Last nur 86 KB intern frei, grösster
  Block 29 KB (Ziel ≥ 100 KB); grösster Brocken: Bildstreifen der Anzeige
  (125 KB) – sie kommen im Desktop-Modus in den PSRAM. Der Startknopf
  schliesst ein offenes Menü jetzt (der Autopilot traf vorher dein
  Quake-Symbol). Hinweis: Die Ersteinrichtung startet bei dir bei jedem
  Einschalten – einmal bis „Fertig“ durchtippen, dann nicht mehr.
- M1-Tabelle (Messlauf 3, 40 s nach Start, intern belegt): main 223 KB,
  render1 63 KB, ipc0 45 KB, pthread (WLAN/lwIP) 22 KB, Rest < 5 KB je Task.
  Läuft (M2 Schritt 1): Bildstreifen im Desktop-Modus in den PSRAM
  (`hw::PIXEL_INTERN`), Messlauf `m2a`. Nicht committet (Tests stehen aus):
  Menü-Umschalter, Linker-Fragment der C-Programme, Autopilot als Datei,
  Bericht je Task, PIXEL_INTERN.

- **VORRANG seit 24.11. abends: Stabilität und Speicher (PLAN, Abschnitt
  M).** Teil C und D pausieren. Reihenfolge M1 Messen → M2 interner RAM
  leer → M3 feste Grenzen → M4 Dauertest 60 min → M5 v1.0.3 (dein OK) →
  M6 Speicher für den Browser. Ohne Board baue ich Messung, Umzüge ins
  PSRAM, Grenzen und den Dauertest-Autopiloten vor; Messwerte und der
  Dauertest folgen, sobald das Board zurück ist.

- **Board ist weg** (seit 24.11. 06:20). Kein Zugriff auf COM3, bis du
  „Board ist wieder da, mach weiter“ schreibst. Bis dahin PC-Arbeit und
  Vorbereitung der Board-Tests (Liste unten, „Board-Tests“).
- Ohne Board erledigt (24.11.): Review Teil B (3 Befunde behoben), BR3
  lexbor geprüft, Fehlerbericht Fall 1 und 2 behoben (PC-Test), Stabilitäts-
  runde vorbereitet (PC-Test + 38-min-Autopilot), C1 Konsole am PC fertig
  (Shell, Matrix, Touch-Test), C2 C6-Firmware gebaut und Update vom P4 über
  OTA ohne Adapter vorbereitet (mit automatischem Rückweg, Review-Befunde
  behoben), C3 Standby vorbereitet, D5 Absturzschutz gebaut (nur am Board
  prüfbar, Review-Befunde behoben), D4 Papierkorb im Dateimanager (PC-Test
  per Touch). Alles mit Board-Skript in der Liste unten.
- Als Nächstes ohne Board: D1 Shell ausbauen, dann D2, D3.
- 24.11. vormittags: Meldung „Verbindung fehlgeschlagen (-28674)“ bei dir
  unterwegs = ESP_ERR_HTTP_CONNECT (Server nicht erreichbar, auch im
  Browser) – vermutlich das WLAN vor Ort (Anmeldeseite/kein Internet). Die
  Meldung ist jetzt lesbar (Commit „Update: lesbare Meldung …“, kommt mit
  dem nächsten Update). Geplant: Ersatz-Namensserver und Anzeige von
  IP/Gateway/DNS in den Einstellungen (siehe „Offene Fragen“).
- Wochenlimit beim Start des Gesamtauftrags: 72 % (Grenze 90 %).

## Dein Fehlerbericht vom 24.11. (Stand)

- **Fall 2 (Home/Startknopf bei offenem Browser → Neustart, „@menu“):** am
  PC nicht nachstellbar (15 Mal ohne Fehler) – es ist der Speicher am Board.
  „Illegal instruction“ ist auf dem P4 die Form, in der ein `abort()`
  erscheint: Das Menü bekam keinen Speicher für sein Fenster, und Rust
  bricht dann die ganze Firmware ab. Den PSRAM hatte der Browser gefüllt
  (empfangene Daten ohne Obergrenze). Behoben: Fenster werden nur noch
  angelegt, wenn der Speicher reicht – sonst endet nur dieses Programm mit
  „Speicher voll“; der Browser puffert höchstens 512 KB und lässt 1,5 MB
  PSRAM frei. Am PC getestet; Board-Nachweis folgt.
- **Fall 1 (Browser lädt nichts):** Statt ESP_ERR_HTTP_CONNECT zeigt der
  Browser jetzt die Ursache: DNS-Fehler, „keine Verbindung ins Internet –
  Anmeldeseite oder Router ohne Internet?“ (mit IP, Router, DNS) oder
  TLS-Fehler. Dazu Ersatz-Namensserver 1.1.1.1 und der DNS-Server in den
  Einstellungen. Die neue Meldung zeigt am Board, woran es in deinem WLAN
  liegt – das kann ich ohne Board nicht sehen.
- **Fall 3 (Browser/Menü oft):** Stabilitätsrunde mit Autopilot ist
  vorbereitet (38 min) und läuft als Erstes, wenn das Board zurück ist.
- Neue Firmware kommt mit v1.0.3 (OK in „Offene Fragen“, sobald SB grün ist).

## Board-Tests (Reihenfolge, sobald das Board wieder da ist)

**Zuerst (Vorrang M, Stabilität und Speicher):** M1 `m1_lauf.ps1 -Ziel
…\m1` (Mess-Build, Tabelle der Verbraucher), dann nach den Umzügen ins PSRAM
(M2) M4 `m4_lauf.ps1 -Ziel …\m4` (71 min, 0 Abstürze, interner RAM am Ende
= Anfang). Danach v1.0.3 (M5) und erst dann die Liste unten (BR1, C, D).

Jeder Test mit Nachweis in PLAN.md; Skripte im Repo unter
`esp32/werkzeuge/board/` (`-Ziel` = Ordner für Log, Fotos, Auswertung;
jedes Skript schreibt am Ende wieder die normale Firmware aufs Board).

1. **Grundcheck:** Firmware vom Stand `esp32-os` (Entwicklungsschalter
   aus) per Kabel schreiben, Einstellungen/WLAN bleiben; Start, WLAN,
   Update-Prüfung (lesbare Fehlermeldung). **Fehlerbericht 24.11.:** Browser
   offen + Startknopf 20 Mal (kein Neustart; wenn Speicher knapp: nur
   „Speicher voll“), Browser in einem WLAN ohne Internet (Meldung prüfen),
   Log mit freiem PSRAM bei offenem Browser.
2. **BR1 Messlauf 30 Seiten:** `br_lauf.ps1 -Ziel …\br1` (Seiten in
   `br_seiten.txt`, je Seite frischer Browser 60 s, Foto `bild_<i>.png`,
   Tabelle `tabelle.md` aus `br_auswertung.py`); Ergebnis/Grund nach den
   Fotos ausfüllen → `docs/browser_seiten.md`.
3. **BR2 Runden:** nach jeder Verbesserung dieselbe Liste
   (`br_lauf.ps1 -Ziel …\br2_n`), Vorher/Nachher. Erster Kandidat aus den
   alten Daten: Browser-Heap 10 MB ist auf grossen Seiten voll (Spitze
   10,4 von 10,6 MB, HTML bei 512 KB abgeschnitten) – am Board den freien
   PSRAM mit laufendem Browser messen und, wenn Platz ist, den Heap
   vergrössern.
4. **SB Stabilitätsrunde:** `stabil_lauf.ps1 -Ziel …\sb1` (38 min,
   Autopilot aus `stabil_autopilot.txt`, Auswertung `auswertung.txt`);
   jeden Absturz nachstellen und beheben, dann wiederholen.
5. **C1 Konsole:** `c1_lauf.ps1 -Ziel …\c1` (Autopilot aus dem PC-Test
   `konsole_touch.rs`: Konsole über das Menü, `ver`, `touch neu`, `ls`,
   `rm neu` auf der Bildschirmtastatur, Kreuz; Matrix öffnen und schliessen;
   Fotos nach 41 s und 66 s).
6. **C2 WLAN 6:** Messung vorher (`werkzeuge/durchsatz.py`,
   Verbindungsaufbau aus dem Log); dann `c2_lauf.ps1 -Ziel …\c2` (C6-Update
   vom P4 über OTA, ohne Adapter; erwartet „C6-Update: fertig“ und danach
   Versionen gleich 3.1.0; Rückweg automatisch); W5 iTWT-Setup beim
   Abdunkeln, Messung nachher. Lehnt die Werks-Firmware OTA ab: C2 wartet
   auf einen Adapter (`c6_flashen.ps1`), der Rest geht weiter.
7. **C3 Standby:** `c3_lauf.ps1 -Ziel …\c3` (Matrix, Ruhezustand 90 s,
   Wecken per Touch, Fotos, Log „aufgeweckt … WLAN verbunden“).
8. **SC Stabilitätsrunde** (mit Konsole und Standby).
9. **Teil D:** D5 Absturzschutz `d5_lauf.ps1 -Ziel …\d5` (drei Mal
   absturz_test: Schreiben 0, Lesen 4, unerlaubter Befehl – erwartet drei
   abgefangen, kein Neustart, Foto mit Meldung); D4 Papierkorb: Foto
   Dateimanager → Papierkorb (Board-Foto per Autopilot wie C1); dann D1,
   D2 (Ton), D3; danach **SD Stabilitätsrunde**.

## Offene Fragen

- **D3 App-Store – was soll installiert werden?** Alle Programme sind fest
  in die Firmware gelinkt; einen Lader für nachträglich installierte
  Programme gibt es nicht (KolibriOS-Programme sind x86, unsere C-Programme
  werden mit der Firmware gebaut). Möglich wären: (a) Pakete aus Daten –
  Shell-Skripte (#SHS), Hintergrundbilder, Skins, Lesezeichen,
  Spieldaten-Erweiterungen; (b) ein Lader für RISC-V-Module
  (positionsunabhängig, eigene Schnittstelle) – grosser Umbau mit
  Sicherheitsrisiko; (c) „Installieren“ = Firmware mit anderem
  Programmumfang über das bestehende OTA. Signatur: heute prüft das Update
  nur SHA-256 aus dem Release; eine echte Signatur (Ed25519) braucht einen
  privaten Schlüssel, den nur du verwahrst (öffentlicher Schlüssel in der
  Firmware). **Vorschlag:** (a) mit Ed25519-Signatur des Verzeichnisses,
  Schlüssel erzeugst du selbst. Bis zu deiner Antwort bleibt D3 offen.

- **S5 „Editor-Fenster“:** Gefunden und behoben ist der abgehackte obere
  Rand bei PasswordGen, TinyHashView und Beispiel-GUI (alte
  KolibriOS-Programme zeichneten in die höhere Touch-Titelleiste). Welches
  Fenster meinst du mit „Editor“? Die Notizen haben eine vollständige
  Titelleiste, liegen aber wie Dateimanager und Einstellungen bündig am
  oberen Bildschirmrand (y = 0). Wenn das stört: Vorschlag, alle Fenster
  mit einigen Pixeln Abstand zum oberen Rand zu öffnen – sag Bescheid.

- ~~**T1 ColibriOS**~~ – beantwortet (24.11. spät): nach Teil D nur die
  Wetter-App übernehmen (Lizenz vorher prüfen, Touch, Standort in den
  Einstellungen, Daten über WLAN); passt sie nicht, eine eigene mit einem
  freien Wetterdienst ohne API-Schlüssel – PLAN T2. (alter Text:)
- **T1 ColibriOS (geprüft 24.11. abends, nur Webseiten gelesen):**
  ColibriOS ist das umbenannte KolibriOS (Commit „Rename KolibriOS to
  ColibriOS across the tree“, 31.10.2026; Quellen
  git.colibrios.org/colibrios/colibrios, Ports git.colibrios.org/colibrios/ports).
  Lizenz: `COPYING.TXT` der Quellen und `LICENSE` der Ports sind die
  GPL-2.0 (Juni 1991); die Webseite sagt nur „GPL“. Einzelne Programme
  tragen eigene Köpfe (wie bei kmatrix, das GPL-3.0 war) – jedes Programm
  vor dem Übernehmen einzeln prüfen. Mit unserem GPL-2.0-only verträglich
  ist „GPL“ ohne Version, „GPL-2.0“ und „GPL-2.0-or-later“, nicht
  GPL-3.0. build.colibrios.org/ports war nicht erreichbar (DNS); das
  Ports-Repo enthält ein C/C++-SDK (newlib, SDL2, Qt5) und Ports grosser
  Programme (SDL2-Spiele, Quake 2/3, Wesnoth, NetSurf, Transmission) – die
  brauchen SDL/C++ bzw. x86 und passen nicht zu unserem ksys.h-Weg.
  Kandidaten im Quellbaum (Ordner gesehen, C-Quellen und ksys.h noch nicht
  geöffnet): programs/other – Timer, Weather, calc, table, period,
  planet_v, rainbow, mousepos, pipet (PasswordGen und TinyHashView haben wir
  schon); programs/games – 2048, 15, flood-it, c4, checkers, LaserTank,
  sudoku, tetris, snake, xonix. Viele Programme dort sind FASM oder C--
  (x86) und lassen sich nicht übernehmen. **Frage:** Soll ich nach Teil D
  einige dieser C-Programme (Vorschlag: Timer, 2048, flood-it, sudoku)
  einzeln prüfen und übernehmen? Dafür müsste ich den Quellbaum
  herunterladen (git clone, ca. 1–2 GB, nur in den Scratch-Ordner). Ohne
  dein OK mache ich das nicht; bis dahin bleibt es bei dieser Liste.

- ~~**C2 Adapter**~~ – erledigt (24.11.): Du willst den Weg über OTA ohne
  Adapter. Geprüft: sehr wahrscheinlich ja (die Werks-Firmware ist ein
  älterer esp_hosted-Koprozessor; die OTA-Befehle sind älter als 2.6, nur
  „activate“ fehlt dort – ältere schalten bei „end“ um). Sicher zeigt es
  erst das Board; der Versuch ist ungefährlich. Umgesetzt mit Rückweg
  (Probezeit 90 s, sonst zurück zur alten Firmware) – Details in PLAN C2
  und Abweichungen. (alter Text:) **C2 (eigene C6-Firmware):** Die Firmware ist gebaut und geprüft, das
  Schreiben ist vorbereitet (mit Sicherung und Rückweg). Das allererste Mal
  geht es nur mit einem **USB-UART-Adapter (3,3 V) an den C6-Pins** (TX,
  RX, GND, dazu BOOT/GPIO9 und EN) – die alte C6-Firmware kann kein Update
  über SDIO. Hast du so einen Adapter und darf ich das machen, wenn das
  Board zurück ist? Bis dahin: C2-Messung „vorher“ läuft trotzdem, der Rest
  wartet. (Vernünftigste Lösung ohne Antwort: C2 bleibt nach der
  Vorher-Messung offen, kein Eingriff am C6.)

- ~~**kmatrix (C1) – Lizenz:**~~ Entschieden (24.11.): nicht einbauen,
  eigene „Matrix“ bleibt (Abweichung in PLAN). (alter Text:) kmatrix steht unter GPL-3.0-or-later, unsere
  Firmware enthält NetSurf unter GPL-2.0-only. Beides zusammen in einer
  Firmware ist nicht erlaubt (GPLv3 verlangt v3 für das Ganze, NetSurf
  erlaubt nur v2). Vernünftigste Lösung (umgesetzt): ein eigenes Programm
  „Matrix“ (GPL-2.0) mit derselben Idee, das die Konsole genauso nutzt
  (Farben per Esc-Sequenz, Schreibmarke setzen, Taste beendet). kmatrix
  selbst ginge nur als eigenes Abbild ohne NetSurf (wie Doom/Quake) –
  sag Bescheid, falls du das willst.

- **BR3 lexbor statt libdom/hubbub (geprüft 24.11., nicht eingebaut):**
  Empfehlung: **nicht einbauen.** Gründe:
  1. *Lizenz:* lexbor steht unter Apache-2.0, NetSurf unter GPL **nur
     Version 2** („version 2 of the License“, ohne „oder später“). Nach
     Auffassung der FSF ist Apache-2.0 nur mit GPLv3 vereinbar, nicht mit
     GPLv2 (Patentklausel). Eine Firmware mit NetSurf und lexbor dürften wir
     so nicht verteilen; NetSurf umlizenzieren können wir nicht.
  2. *Aufwand:* NetSurf ist eng an die libdom-Schnittstelle gebunden –
     25 Quelldateien mit 1260 Aufrufen (130 verschiedene `dom_*`-Funktionen),
     dazu die CSS-Auswahl von libcss (arbeitet auf libdom-Knoten) und unsere
     QuickJS-Anbindung (4 Dateien, 183 Aufrufe). Ein Ersatz hiesse, den
     HTML-Inhalt, die CSS-Auswahl und die JS-Anbindung neu zu schreiben –
     Monate, nicht Tage.
  3. *Speicher:* lexbor wirbt mit Geschwindigkeit, nicht mit kleinerem
     Speicherbedarf; eine belastbare Ersparnis gegenüber libdom ist nicht
     belegt (am Board nicht messbar ohne den Umbau). Unsere Speicherprobleme
     lagen bisher an Lecks und fehlenden Prüfungen (BR1/BR2), nicht an
     libdom selbst; die Seiten laden mit 32 MB PSRAM.
  Wenn du es trotzdem willst, bräuchte es eine Ausnahme der Lizenzfrage
  (z. B. Rechtsrat) – bis dahin bleibe ich bei libdom/hubbub.

- **Netz unterwegs (24.11.):** Ich baue einen Ersatz-Namensserver (1.1.1.1,
  falls das WLAN keinen liefert) und zeige IP/Gateway/DNS in den
  Einstellungen an – vernünftigste Lösung, ohne Rückfrage. Was zeigten bei
  dir `http://neverssl.com` und `http://1.1.1.1`?

- ~~OK für das Release v1.0.2?~~ Erledigt: OK erhalten, veröffentlicht 24.11.
  (alter Text:) Fertig vorbereitet (`release/v1.0.2/`,
  Text `docs/release/v1.0.2.md`, Prüfungen grün): Quake „New Game“,
  Tastatur-Rückmeldung, Browser reisst die Firmware nicht mehr mit.
  Veröffentlichen (Tag, Release, danach Web-Flasher von main) mache ich
  erst nach deinem OK.

## Release v1.0.1 (23.11. abends)

- **Veröffentlicht:** https://github.com/TheUnkn0wnC0DE/ESP32-OS/releases/tag/v1.0.1
  – Einstellungen mit 6 statt 12 MB Heap. Dein Board läuft mit 1.0.1
  (per Kabel nach esp32os_a geschrieben, Einstellungen und WLAN bleiben);
  von dir bestätigt: die Einstellungen öffnen.
- **Update von 1.0:** In 1.0 öffnen die Einstellungen nach dem Einschalten
  nicht, damit ist auch „Nach Updates suchen“ nicht erreichbar → 1.0.1 per
  Kabel (espflash oder Web-Flasher), steht im Release-Text.
- **Web-Flasher** liefert 1.0.1; von dir am Board getestet, Platz A danach
  bitgleich zum Release (`docs/nachweise/o8/o8_webflasher.txt`). Die
  README nennt ihn jetzt mit URL. O8 ist erledigt.

## Release v1.0 (23.11. abends)

- **Veröffentlicht:** https://github.com/TheUnkn0wnC0DE/ESP32-OS/releases/tag/v1.0
  (Tag v1.0, 9 Dateien, SHA256SUMS). Abbilder ohne WLAN-Daten, ohne lokale
  Pfade (Rust `--remap-path-prefix`, NetSurf-C `-ffile-prefix-map`; die
  Release-Prüfung verwirft Abbilder mit Pfad oder Benutzername); Suche nach
  Benutzername und echtem Namen in allen Dateien: 0 Treffer.
- **Firmware nicht auf main** (deine Wahl): die Push-Prüfung fand den
  Suchbegriff des Sicherheitsberichts als Cookie-Attributnamen im Abbild;
  der Web-Flasher-Workflow holt die Dateien aus dem Release.
- **Web-Flasher:** https://theunkn0wnc0de.github.io/ESP32-OS/ (ESP Web
  Tools 10.4.0, Stub für Chip-Revision v1.x). Der Board-Test braucht dich:
  der eingebaute Browser hat keine Portauswahl („No port selected“).
- **Manuell mit espflash** aus den Release-Dateien: am Board gestartet
  (Desktop, WLAN). esp32os.bin braucht mit Standard-Baudrate 5 min.
- **U1 nachgewiesen:** 0.9 → v1.0 über WLAN per Touch, Platz B bitgleich
  zum Release (`docs/nachweise/u1/`).
- **Fehler in v1.0 gefunden:** „Einstellungen“ öffnet nach dem Hochfahren
  nicht (12 MB am Stück, grösster PSRAM-Block 12 288 KB). Behoben (6 MB),
  braucht ein Bugfix-Release v1.0.1 – nur mit deinem OK.

## README-Wünsche und grosse Fotos (23.11. spät)

- **README:** Foto-Platzhalter entfernt, Titelbild ist ein grosser
  Desktop-Screenshot (`docs/images/desktop.png`), darunter die vier kleinen.
  Quick Start beginnt mit „No binary release yet, build from source“; der
  Web-Flasher wird erst erwähnt, wenn er über GitHub Pages erreichbar ist.
  TikTok als Link.
- **Bildbetrachter, grosse Fotos (P2-Nachtrag):** JPEG/PNG stückweise
  gelesen und beim Dekodieren verkleinert. Am Board mit echtem 12-MP-Foto
  (Wikimedia Commons, CC0, iPhone 14) per Touch nachgewiesen:
  12 MP 5,9 s (1/4), progressiv 7,3 s (1/8), 48 MP 11,4 s (1/8);
  Nachweise `docs/nachweise/p2_gross/`. Erst 8,5 s → schneller gemacht
  (Lesepuffer 256 KB, 32-Bit-Bitleser, Runden ohne Bibliotheksaufruf,
  Farbumrechnung vorberechnet; Ergebnis bitgleich).
- **Bremse SD-Karte:** die 236-GB-Karte liefert am Board nur 2,3 MB/s
  (4 Bit, 40 MHz eingestellt; Pufferausrichtung egal). Am SD-Treiber
  nichts geändert (Karte mit deinen Daten). Funktion 70 öffnet je Aufruf
  die Datei neu und sucht die Stelle (9–18 ms je Aufruf).
- **Entwicklungswerkzeug:** `ESP32OS_DATEI_EMPFANG=1` +
  `esp32/firmware/werkzeuge/datei_senden.py` legen Testdateien per WLAN
  nur in `ESP32-OS/Bild_Test` (Name geprüft, `../` abgelehnt).
- Die README-Kopie im Abschnitt „Aufräumen“ unten zeigt den Stand vor
  diesen Änderungen.

## Aufräumen vor dem Release (23.11. abends)

Auftrag: oberste Ebene nur mit dem, was ein Besucher braucht; Entwicklungs-
dokumente nach `docs/development/`; Fremdes und Überholtes einordnen oder
entfernen; README je wichtigem Ordner; neue README. Entscheidungen:

- **Verschoben:** `AUFTRAG-ESP32-OS.md`, `PLAN.md`, `STATUS.md` →
  `docs/development/`. `CLAUDE.md` → `.claude/CLAUDE.md` (Claude Code lädt
  die Datei dort). Sie ist nicht mehr im Repo: die Push-Prüfung verbietet
  alles unter `.claude/` auf `main`, und die Arbeitsregeln (mit Push-Regeln
  und Namen privater Dateien) nützen Besuchern nichts. Ihre Geschichte
  bleibt im lokalen Zweig `esp32-os`.
- **Entfernt** (bleibt in der Git-Geschichte):
  - `pudding/` (PC-Fassung von Pudding-Panik) mit `golden/` (ihre
    Referenzbilder), `screenshots/`, `docs/02_kekse.png`, `06_bruecke.png`,
    `09_ziel.png`, `wackelpudding.gif`, `spielen.cmd`, `bauen_nativ.cmd` –
    alles nur für die PC-Fassung. ESP32-OS hat das Spiel in `esp32/game`
    und die PC-Simulation in `esp32/sim`.
  - `mcu_demo/` (Cortex-M7-Beispiel), gehört nicht zu ESP32-OS.
  - `esp32/docs/` (Bilder, GIF, WAV, Testbild): Ausgaben der PC-Simulation,
    jederzeit neu erzeugbar (`pudding-sim shots|gif|wav|testbild`).
- **Bleibt:** `spatz/` (3D-Engine, von fast allen Crates in `esp32/`
  benutzt) mit dem Workspace der Wurzel (`Cargo.toml`, jetzt nur `spatz`);
  `rustfmt.toml` (Format-Regeln für alle Crates); `LICENSES/`.
- **Neu:** `CHANGELOG.md`; `.gitattributes` (Shell-Skripte mit LF, sonst
  bricht bash unter Windows nach dem Auschecken ab); `docs/images/` (Bilder
  der README, aus den Board-Nachweisen); `docs/nachweise/o8/` (Grössen und
  Prüfsummen des Release-Pakets als Beleg für die README);
  `esp32/werkzeuge/alle_tests.sh` (Testlauf aller Suiten, lag bisher nur
  lokal); README in `docs/`, `docs/development/`, `docs/nachweise/`,
  `esp32/`, `spatz/` und jedem Crate unter `esp32/`; die Gehäuse-README
  auf Englisch.
- **Unterwegs korrigiert:** Release-Text versprach eine Stoppuhr (gibt es
  nicht) und eine „German“-Tastatur (es sind Schweizerdeutsch und US).
- Nachweis: alle Testsuiten grün mit `esp32/werkzeuge/alle_tests.sh`
  (241 Tests in 8 Suiten, FEHLER=0), `spatz` 36 Tests grün, Firmware-Bau aller Abbilder
  grün (`bauen_flashen.ps1 -NurBauen`).
- Lokal und nicht im Repo (gitignored): `extern/`, `release/`,
  `sicherung/`, `wlan.local`, `*.local.*`.

### Ordnerbaum (zwei Ebenen, nur versionierte Dateien)

```text
ESP32-OS/
├── docs/
│   ├── development/
│   ├── flasher/
│   ├── images/
│   ├── nachweise/
│   ├── release/
│   └── README.md
├── esp32/
│   ├── desktop/
│   ├── doom/
│   ├── firmware/
│   ├── game/
│   ├── gehaeuse/
│   ├── kern/
│   ├── kolibri/
│   ├── konsole/
│   ├── netsurf/
│   ├── quake/
│   ├── sim/
│   ├── werkzeuge/
│   ├── wuerfelwelt/
│   ├── Cargo.lock
│   ├── Cargo.toml
│   └── README.md
├── LICENSES/
│   ├── Apache-2.0.txt
│   ├── CC0-1.0.txt
│   ├── GPL-2.0-netsurf-COPYING.txt
│   ├── GPL-2.0.txt
│   ├── MIT-nanomp3.txt
│   ├── MIT-netsurf-libcss.txt
│   ├── MIT-netsurf-libdom.txt
│   ├── MIT-netsurf-libhubbub.txt
│   ├── MIT-netsurf-libnsbmp.txt
│   ├── MIT-netsurf-libnsfb.txt
│   ├── MIT-netsurf-libnsgif.txt
│   ├── MIT-netsurf-libnsutils.txt
│   ├── MIT-netsurf-libparserutils.txt
│   ├── MIT-netsurf-libwapcaplet.txt
│   ├── MIT-quickjs-ng.txt
│   ├── MIT-utf8proc.md
│   ├── README.md
│   └── Zlib.txt
├── spatz/
│   ├── examples/
│   ├── src/
│   ├── Cargo.toml
│   ├── LICENSE-APACHE
│   ├── LICENSE-MIT
│   └── README.md
├── .gitattributes
├── .gitignore
├── Cargo.lock
├── Cargo.toml
├── CHANGELOG.md
├── LICENSE
├── README.md
├── rustfmt.toml
└── THIRD_PARTY_NOTICES.md
```

### README.md

````markdown
# ESP32-OS

A KolibriOS-compatible OS running natively on an ESP32-P4 touch console.

<!-- Photo of the board in the hand: docs/images/board.jpg (to be added) -->

| | |
|---|---|
| ![Desktop](docs/images/desktop.png) | ![Web browser](docs/images/browser.png) |
| ![PDF viewer](docs/images/pdf-viewer.png) | ![Würfelwelt](docs/images/wuerfelwelt.png) |

ESP32-OS re-implements the KolibriOS system functions in Rust instead of emulating x86. Original KolibriOS C programs are compiled for the RISC-V CPU and run unchanged. On top of that run a touch desktop, system programs, the NetSurf web browser and four games.

## Facts

Measured on the board (Waveshare ESP32-P4-WIFI6-Touch-LCD-5, chip revision v1.x, 360 MHz):

| | Value | Evidence |
|---|---|---|
| OS image | 5.4 MiB (5,687,168 bytes), 91 % of its 5.9 MiB flash slot | [o8_release_paket.txt](docs/nachweise/o8/o8_release_paket.txt) |
| Power-on to desktop | 3.5 s | [o4_1_apps_log.txt](docs/nachweise/o4/o4_1_apps_log.txt) |
| Browser scrolling | 32 frames/s (Wikipedia article) | [o1_scroll_log.txt](docs/nachweise/o1/o1_scroll_log.txt) |
| PDF page (A4 with photo, text, shapes) | 0.24 s | [z1_board_log.txt](docs/nachweise/z1/z1_board_log.txt) |
| Games | Pudding-Panik 55, Doom 55, Würfelwelt 27.6, Quake 27.5 frames/s | [o4/](docs/nachweise/o4/) |
| Wi-Fi throughput (TCP) | 11.6 Mbit/s to the board, 9.8 Mbit/s from the board | [w8_durchsatz.txt](docs/nachweise/w8_durchsatz.txt) |
| Endurance | 1 h with browser and Wi-Fi, no reset | [o5_auswertung.txt](docs/nachweise/o5/o5_auswertung.txt) |

## Quick start

1. Download the files of the latest release from the Releases page, or open the web flasher (`docs/flasher/`, Chrome or Edge) and skip to step 4.
2. Connect the board's USB TO UART port.
3. Flash with [espflash](https://github.com/esp-rs/espflash):
   ```
   espflash write-bin 0x2000   bootloader.bin
   espflash write-bin 0x8000   partition-table.bin
   espflash write-bin 0x10000  otadata-leer.bin
   espflash write-bin 0x20000  esp32os.bin
   espflash write-bin 0xC00000 doomapp.bin
   espflash write-bin 0xE00000 quakeapp.bin
   ```
4. Optional: copy the shareware files `DOOM1.WAD` to `ESP32-OS/doom/` and `pak0.pak` to `ESP32-OS/quake/` on the microSD card.

No binary release has been published yet. Until then, build from source as described below.

## Features

| Area | What works |
|---|---|
| Kernel | KolibriOS system functions in Rust, one heap per program, crash isolation with error dialog, compositor with dirty rectangles, two firmware slots with automatic rollback |
| KolibriOS programs | Original C programs, unchanged: PasswordGen, TinyHashView and the clayer samples; native box_lib, libimg, proc_lib, libini, network |
| Desktop | Icons, taskbar with Wi-Fi signal and clock, start menu, tap, long press, swipe and pinch, on-screen keyboard (Swiss German, US), English and German interface, first-run wizard |
| Programs | File manager (microSD and internal flash), image viewer (JPEG in hardware, PNG, GIF, BMP), PDF viewer, settings, notes, calculator, clock with alarm and timer, calendar, MP3 player, task manager, screenshot tool |
| Wi-Fi 6 | Via the ESP32-C6: scan and connect by touch, remembered networks, time via NTP |
| Browser | NetSurf 3.11, HTTPS with certificate check, tabs, bookmarks, history, downloads, zoom, forms, JavaScript (QuickJS-ng: DOM, events, timers, fetch, cookies, localStorage) |
| Games | Pudding-Panik, Würfelwelt, Doom, Quake, started from the desktop |
| Updates | Firmware update over Wi-Fi from GitHub releases with SHA-256 check and rollback (not yet tested end to end, needs the first release) |

## Limitations

- Wi-Fi passwords are stored unencrypted in flash (no flash encryption, no eFuses).
- The browser has 10 MB of memory. Large web applications do not load; some web APIs are missing.
- The PDF viewer shows text in the system font, opens files up to 4 MB and does not decode CCITT, JBIG2 or JPEG 2000 images.
- The image viewer opens images up to about 0.85 megapixels.
- All programs share one address space. A faulty program is stopped and reported, but can still disturb the system.
- No standby, no battery gauge, no camera support yet (planned for 1.1).
- Release images combine GPL-2.0 code (NetSurf, KolibriOS) with Apache-2.0 code (ESP-IDF). Whether they may be distributed in this form is being clarified; the source code is not affected.
- The build runs on Windows only.

Full list with reasons: `docs/development/PLAN.md`, section "Abweichungen" (German).

## Hardware

Waveshare ESP32-P4-WIFI6-Touch-LCD-5 ([documentation](https://docs.waveshare.com/ESP32-P4-WIFI6-Touch-LCD-5)):

- ESP32-P4, dual-core RISC-V (360 MHz on chip revision v1.x, 400 MHz on v3.x), 32 MB PSRAM, 32 MB flash, hardware JPEG decoder, 2D accelerator (PPA)
- ESP32-C6 as Wi-Fi 6 co-processor (SDIO, esp_hosted)
- 5" IPS panel 720×1280 (MIPI-DSI), capacitive touch (GT911)
- ES8311 audio codec with speaker, microSD slot, LiPo connector

The desktop is drawn at 640×360 and scaled ×2 to the panel in landscape. A 3D-printable case is in [`esp32/gehaeuse/`](esp32/gehaeuse/).

## Building

Requirements (Windows, PowerShell): Git, Python 3, [rustup](https://rustup.rs), LLVM (`winget install LLVM.LLVM`) and `cargo install ldproxy espflash --locked`. The Rust toolchain is pinned in `esp32/firmware/rust-toolchain.toml`. ESP-IDF 5.5 is downloaded on the first build (1 to 2 GB).

1. Fetch the browser sources (NetSurf, QuickJS-ng, zlib; SHA-256 checked, stored in `C:\ns`):
   ```powershell
   python esp32\netsurf\werkzeuge\quellen_holen.py
   ```
2. Build all images:
   ```powershell
   powershell -File esp32\firmware\bauen_flashen.ps1 -NurBauen
   ```
   The default profile is for chip revision v1.x. For v3.x set `esp_idf_sdkconfig_defaults` in `esp32/firmware/Cargo.toml` to `sdkconfig.defaults.rev3_x` and run `cargo clean` once. The script maps the repository to drive `O:` for short paths.
3. Flash (use your COM port):
   ```powershell
   powershell -File esp32\firmware\bauen_flashen.ps1 -Port COM3
   ```
4. Optional game data for local use: `python esp32\doom\wad\holen.py` and `python esp32\quake\pak\holen.py`.

PC tests (Git Bash): `bash esp32/werkzeuge/alle_tests.sh`. A release package is built with `esp32\firmware\release_paket.ps1 -Version 1.0`.

## Repository layout

| Path | Content |
|---|---|
| [`esp32/`](esp32/) | ESP32-OS source: kernel, KolibriOS layer, desktop, browser, games, firmware |
| [`spatz/`](spatz/) | software 3D engine used by the games |
| [`docs/`](docs/) | images, web flasher, release notes, evidence, development documents |
| [`LICENSES/`](LICENSES/) | license texts of all third-party components |

## License

ESP32-OS is licensed under the GNU General Public License v2.0 ([`LICENSE`](LICENSE)). The `spatz` crate is MIT OR Apache-2.0; built into the firmware it is part of the GPL-2.0 work. Third-party components and their licenses are listed in [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md). Doom and Quake game data are not included.

## Credits

- [KolibriOS](https://kolibrios.org): system function interface, C programs, libraries, skin, fonts and icons
- [NetSurf](https://www.netsurf-browser.org): web browser
- [QuickJS-ng](https://github.com/quickjs-ng/quickjs): JavaScript engine
- [doomgeneric](https://github.com/ozkl/doomgeneric): Doom port
- [quakegeneric](https://github.com/erysdren/quakegeneric): Quake port

ESP32-OS was developed with Claude Code.

Follow the progress on TikTok: @The_Unknown_Coder
````

## Nacht 23.11. (selbständig, eine Zeile je fertigem Punkt)

- ✔ B4: Adressleiste (erstes Antippen leert sie), Knöpfe „Merken“ und
  „Liste“ (Lesezeichen + Verlauf als antippbare Seite), Daten in
  `/daten/netsurf`, bleiben über Neustart – am Board per Autopilot belegt.
  Unterwegs gefunden: RAM-Fläche von libnsfb war am Board nicht angemeldet
  → **keine Bitmaps, also auch keine Bilder in Webseiten**; behoben.
- ✔ B6: Formularfeld antippen → Bildschirmtastatur geht von selbst auf
  (oben, wenn das Feld unten liegt) und danach wieder zu – am Board mit der
  Wikipedia-Suche belegt.
- ✔ B5 (mit Abweichung): Wischen und Pinch-Zoom gehen am Board; beim
  Wischen 11–12 Bilder/s statt 2–4, **30 nicht erreicht** (Verschieben von
  265 KB im PSRAM, DMA-Versuch ging nicht – Frage unten). Behoben unterwegs:
  Bildübergabe an den Kern je Bildpunkt, Compositor setzte verdeckte
  Fenster neu zusammen, drei Zeichenaufrufe je Bild, Suche nach scrollbarem
  Bereich bei jedem Schritt.
- ✔ B8: am Board belegt – Bilder in Webseiten (fehlten ganz: NetSurf war
  ohne JPEG/PNG), Tabs, Download (1 MB nach /daten/…/Downloads), Markieren
  → Zwischenablage des Systems. Unterwegs: Grossbuchstaben, Umlaute, „%“
  und „{|}~“ der Bildschirmtastatur kamen im Browser falsch an (behoben).
  Offen: markierter Bereich am Board stimmt nicht (Abweichung, in B10).
- ✔ B9: 20 echte Seiten am Board getestet (Tabelle oben): 7 geht,
  2 teilweise, 11 geht nicht – Hauptursache JS-Grenze/JS-Umgebung und der
  volle Heap (bei MDN hängt der Browser). Das ist jetzt B10.
- ✔ B10: JS-Laufzeit je Seite, Rückfallebene lädt ohne JS neu, Reserve im
  Programm-Heap, grosse HTML-Seiten abgeschnitten → 9 geht / 4 teilweise /
  7 geht nicht (vorher 7 / 2 / 11), kein Absturz/Hänger mehr bei den 20
  Seiten. Offen: „Zu wenig Speicher“ direkt nach schweren Seiten.
- ✔ B-Review: 12 Befunde (u. a. vier Fehler beim Schliessen von Tabs:
  freigegebener Speicher weiterbenutzt), alle behoben bzw. in PLAN.md
  richtiggestellt, neuer Test „Tab schliessen während er lädt“.
- ✔ A1 Notizen: neues Programm (Startmenü, Desktop, Dateimanager öffnet
  .txt damit), am Board getippt, gespeichert und von der SD-Karte wieder
  geöffnet (Testordner `/sd0/1/ESP32-OS/Notizen_Test`).
- ✔ A2 Rechner: neues Programm mit grossen Tasten, am Board per
  Autopilot „12 × 3,5 =“ getippt → 42 (Foto und Log).
- ✔ A3 Uhr mit Wecker und Timer: Timer und Wecker klingeln am Board mit
  Signalton jede Sekunde; der Wecker weckt das Board auch aus dem
  Ruhezustand und startet die Uhr, wenn sie zu ist. Nebenbei einen
  Heap-Fehler beim Neustart von Programmen gefunden und behoben.
- ✔ A4 Kalender: Monatsansicht, Monatswechsel per Wischen am Board.
- ✔ A5 Musikplayer: MP3 von der SD-Karte über den Lautsprecher (eigener
  Decoder-Weg, Ton-Ring im Kern), Pause/Weiter/Nächster/Zurück am Board.
  Testtöne selbst erzeugt (keine fremde Musik im Repo).
- ✔ A-Review: 5 Befunde (u. a. Mutex im Programm-Heap, Notizen schrieben
  grosse Dateien gekürzt zurück, zu kleine Tasten), behoben bzw. als
  Abweichung begründet; dabei am Board ein abgeschnittenes Startmenü
  gefunden (jetzt Ordner „System...“).
- ✔ S0–S4: Spiele als Desktop-Symbole und Ordner „Spiele...“, alter
  Launcher weg; am Board alle vier aus dem Desktop gestartet und zurück
  (Pudding 55 FPS, Würfelwelt 27,5, Doom 55, Quake 27,5), Quake-Abfrage
  „Wirklich beenden?“ per OK-Knopf. Entwicklungs-Schalter dafür:
  `ESP32OS_SPIEL_TIPPEN="s:x:y,…"` (tippt im Spiel).
- ✔ S5: Spieldaten nachweislich nicht in der Firmware (Prüfwerkzeug, auch
  in der Release-Prüfung); fehlen sie, Hinweis mit Shareware-Lizenz und
  Ablageort. Abweichung: kein Herunterladen per WLAN (keine offizielle
  Quelle der losen Dateien). Nebenbei: Notizen/Musik ohne SD-Karte zeigten
  auf einen Pfad, den der Kern nicht kennt (jetzt `/rd/1/…`).
- ✔ S-Review: 3 Befunde – unbrauchbare Spieldaten führten in den alten
  Launcher (jetzt ganz weg: zurück in den Desktop mit Hinweis, am Board
  gezeigt), Pudding ohne Home-Taste als Abweichung, Release-Prüfung lehnt
  jetzt alle Entwicklungs-Schalter ab.
- ✔ O3 Lizenz: Ordner `LICENSES/` mit allen Lizenztexten, README verweist.
- ✔ O7 Startzeit: 5,57 s → 4,16 s bis zum Desktop (festes Warten im
  Startbild entfernt).
- ✔ O2 ELF-Lader geprüft: auf dem P4 tragfähig, nicht umgesetzt
  (Abweichung: Programme statisch eingelinkt, eigene Bau-Kette nötig).
- ✔ O5 Langtest: 1 h am Board über WLAN, Wikipedia-Artikel 36-mal neu
  geladen, kein Reset, keine Panic, Browser-Heap Spitze 7,4 von 10 MB.
- ✔ B7 JavaScript: fetch/XHR, document.cookie (Cookie-Fix in urldb.c),
  localStorage dauerhaft, Masse aus dem Layout, DOMContentLoaded früh,
  Formulare mit input/submit/change, Verlauf; am Board JS-Seite mit
  Neu-Layout nach Klick und Eingabe. Grenzen als Abweichung in PLAN.
- ✔ O1 Optimierung: Scrollen im Browser 12,1 → 32,2 Bilder/s (die Anzeige
  liess beim Warten auf den PPA keine Programme laufen; Bildschirm nur noch
  wo geändert zusammengesetzt und ausgegeben), Desktop-Symbole 923 → 162 ms.
  Nebenbei: Browser-Absturz bei grossem JPEG und zerstückeltem Heap behoben.
- ✔ O4 Abnahme am Board: jeder Punkt aus Abschnitt 9 per Autopilot
  (Zuordnung in `docs/nachweise/o4/o4_abnahme.txt`); Spiele 55,0 / 27,6 /
  55,0 / 27,5 FPS. Unterwegs behoben: Bildbetrachter startete neben dem
  Dateimanager nicht (Speicher, als „fehlt“ gemeldet), Doom-Zähler zeigte
  29 statt 35 (Frage unten).
- ✔ O6: diese Datei.
- ✔ Z1 PDF-Betrachter („Wenn Zeit bleibt“): eigener PDF-Leser, öffnet aus
  dem Dateimanager, Rollen/Blättern/Zoom per Touch; am Board A4-Seite in
  0,24 s. Grenzen (u. a. Systemschrift statt eingebetteter Schriften, keine
  Scans mit CCITT/JBIG2/JPEG 2000) in PLAN unter „Abweichungen“.
- ✔ Z3 weitere KolibriOS-C-Programme: PasswordGen und TinyHashView
  (Prüfsummen MD5/SHA-1/SHA-256, am Board gleich wie am PC gerechnet),
  Quellen unverändert, im Startmenü unter „Mehr Programme...“; dazu
  `@notify` für ihre Meldungen. Dabei im Kern behoben: Mausposition und
  Funktion 9 bei Fenstern ohne Flag „relativ“, Zwischenablage (Grösse im
  Kopf wie KolibriOS, vorher Absturz beim Lesen), C-Programme bekamen
  keine Befehlszeile (argc/argv). Warum andere Programme nicht: PLAN,
  Abweichung „Z3“.
- ✔ Review PDF-Betrachter/Kern (Subagent): 7 Befunde, alle behoben – vor
  allem kaputte/bösartige PDFs konnten den Stapel sprengen oder den
  Speicher des Systems leeren (am Board: Abbruch der Firmware); jetzt
  Grenzen überall und je ein Test.

## B9: 20 echte Webseiten am Board (Nacht 23.11.)

Jede Seite per Autopilot über die Adressleiste getippt (Bildschirmtastatur),
Foto ~50 s danach; Fotos und Log-Auszug in `docs/nachweise/b9/`.
Bewertung: geht / teilweise / geht nicht, mit Grund.

Stand vor B10 (Runden A–C, 23.11. nachts):

| # | Seite | Ergebnis | Grund |
|---|---|---|---|
| 1 | www.google.com | teilweise | Logo, Gmail/Bilder/Anmelden; Skripte sprengen die JS-Grenze (2 MB) → JS aus, Suchfeld nicht sichtbar |
| 2 | DuckDuckGo HTML (Suche „esp32“ aus der Adressleiste) | geht | Ergebnisse mit Text und Bildern, 4,5 s |
| 3 | example.com | geht | 1,3 s |
| 4 | news.ycombinator.com | geht | Liste vollständig; JS nach 12 s abgeschaltet (Rückfallebene) |
| 5 | lite.cnn.com | geht | Liste vollständig, 2,3 s |
| 6 | www.tagesschau.de | teilweise | nur Sprunglinks sichtbar; JS-Umgebung fehlte („window is not defined“) |
| 7 | www.heise.de | geht nicht | leere Seite; JS-Umgebung fehlte, Seite 400 KB |
| 8 | github.com/espressif/esp-idf | geht nicht | „Zu wenig Speicher“ – Heap des Browsers (10 MB) voll |
| 9 | httpbin.org/forms/post | geht | Formular mit Feldern und Auswahl |
| 10 | old.reddit.com | geht nicht | leitet auf eine Anmeldeseite um, die leer bleibt |
| 11 | www.bbc.com/news | geht nicht | leer; JS-Umgebung fehlte („Fehler: null“) |
| 12 | stackoverflow.com/questions | geht nicht | Server antwortet 403 (Prüfseite, die JS braucht) |
| 13 | docs.python.org/3 | geht | Startseite der Doku, 22 s |
| 14 | developer.mozilla.org/de | geht nicht | Heap voll → **Browser hängt**, später hängt auch die Anzeige |
| 15 | www.openstreetmap.org | geht nicht | leer; JS-Grenze → JS aus (Karte braucht JS) |
| 16 | www.youtube.com | geht nicht | leer; JS-Grenze → JS aus |
| 17 | www.srf.ch | geht nicht | leer nach JS-Grenze → JS aus |
| 18 | www.w3.org | geht | Navigation und Text; japanische/chinesische Namen als Kästchen (Schrift) |
| 19 | www.spiegel.de | geht nicht | nach JS-Grenze zeigt die Seite ihren `<head>` (Titel, JSON, CSS) als Text |
| 20 | de.wikipedia.org (Hauptseite) | geht nicht | leer nach JS-Grenze (Artikel wie „ESP32“ gehen, siehe B2/B8) |

**Nach B10** (Runden D und E, 23.11. ~03:15–03:50, gleiche Seiten; Fotos
und Logs in `docs/nachweise/b10/`):

| # | Seite | vorher | nachher | Grund nachher |
|---|---|---|---|---|
| 1 | www.google.com | teilweise | teilweise | ohne JS neu geladen → echte Zustimmungsseite „Bevor Sie zu Google weitergehen“ |
| 2 | DuckDuckGo HTML | geht | geht | |
| 3 | example.com | geht | geht | |
| 4 | news.ycombinator.com | geht | geht | nach 12 s ohne JS neu geladen, 3,6 s |
| 5 | lite.cnn.com | geht | geht | |
| 6 | www.tagesschau.de | teilweise | geht nicht | „Zu wenig Speicher“ beim Verbinden (direkt nach schweren Seiten); vorher stürzte der Browser hier ab |
| 7 | www.heise.de | geht nicht | **geht** | Startseite mit Artikeln, 6,3 s |
| 8 | github.com/espressif/esp-idf | geht nicht | geht nicht | „Zu wenig Speicher“ (Fehlerseite, Browser läuft weiter) |
| 9 | httpbin.org/forms/post | geht | geht | |
| 10 | old.reddit.com | geht nicht | geht nicht | Anmeldeseite, ohne JS neu geladen (Foto fehlt, Übertragung) |
| 11 | www.bbc.com/news | geht nicht | geht nicht | ohne JS neu geladen → Fehlerseite „Unerwarteter Fehler“ |
| 12 | stackoverflow.com/questions | geht nicht | geht nicht | Server antwortet 403 |
| 13 | docs.python.org/3 | geht | geht | 2,5 s statt 22 s |
| 14 | developer.mozilla.org/de | geht nicht (Browser hängt) | **teilweise** | Inhalt da, Kopfzeile überlappt |
| 15 | www.openstreetmap.org | geht nicht | **teilweise** | Seite mit Suche, ohne Karte (braucht JS) |
| 16 | www.youtube.com | geht nicht | geht nicht | „Zu wenig Speicher“ beim Verbinden |
| 17 | www.srf.ch | geht nicht | **teilweise** | Navigation und Hinweis „nur mit JavaScript“ |
| 18 | www.w3.org | geht | geht | |
| 19 | www.spiegel.de | geht nicht | geht nicht | „Zu wenig Speicher“ beim Verbinden (vorher `<head>` als Text) |
| 20 | de.wikipedia.org (Hauptseite) | geht nicht | geht nicht | „Zu wenig Speicher“ beim Verbinden |

Nachher: 9 geht, 4 teilweise, 7 geht nicht (vorher 7 / 2 / 11) – und der
Browser stürzt bei keiner der 20 Seiten mehr ab oder hängt (vorher bei MDN,
tagesschau.de). Offen: „Zu wenig Speicher“ beim Verbinden direkt nach
schweren Seiten, obwohl der Heap des Browsers dann nur ~3–8 MB belegt –
Ursache noch nicht gefunden (Kandidat: der Inhalt der vorigen Seite samt
JS-Laufzeit bleibt bis zum Aufräumen des Zwischenspeichers liegen).

Vorher-Summe: 7 geht, 2 teilweise, 11 geht nicht. Häufigste Ursache: die JS-Grenze
(2 MB) wird gesprengt, JavaScript wird mitten in der Seite abgeschaltet –
die Seite bleibt leer oder kaputt; dazu am Board „Fehler: null“ beim Anlegen
der JS-Umgebung (die Laufzeit des Fensters ist von vorigen Seiten schon voll)
und der volle 10-MB-Heap (GitHub, MDN – dort hängt der Browser). → B10.

## Fragen an dich (Nacht 23.11.)

- **Zur Kenntnis (B10, Runde 46):** Der Browser wurde mitten im Lauf vom
  Kern beendet („Speicher voll“, tagesschau.de). Die restlichen Tipps des
  Autopiloten landeten danach auf dem Desktop und öffneten den Dateimanager
  auf der SD-Karte (`/sd0/1/ESP32-OS`, Ordner „quake“). Laut Fotos wurde
  dort nichts angelegt, umbenannt oder gelöscht (gleiche Ansicht bis zum
  Ende). Ursache ist behoben (Reserve im Programm-Heap, siehe B10); schwere
  Seiten kommen in Testläufen ans Ende.
- **Zur Kenntnis (O4):** Im Abnahme-Durchlauf tippte der Autopilot im
  Dateimanager einmal in den Ordner `old/` statt `Screenshots/` (nur
  angesehen, nichts geändert). Gespeichert wurden nur Bildschirmfotos in
  `/sd0/1/Screenshots` (ESP32-OS-eigener Ordner).
- **B5, 30 Bilder/s:** erledigt mit O1 (32,2 Bilder/s), siehe PLAN.
- **Spieltempo (O4, Frage):** Die Hauptschleife der Spiele läuft am Board
  mit ~63–67 Durchgängen/s, das Panel mit 55 Hz – so schon vor ESP32-OS
  (S1: 63,2, S3: 66,3). Die Spielzeit je Durchgang (`dt`) zählt mindestens
  eine Bilddauer; Spiele, die damit rechnen (Pudding-Panik), laufen deshalb
  etwas schneller als die Uhr (bis ~15 %). Doom rechnet mit der echten Uhr –
  nur sein FPS-Zähler zeigte deshalb 29 statt 35 (behoben). Ich habe das
  Spieltempo bewusst nicht angefasst, weil du Pudding-Panik so kennst.
  Soll ich es auf die echte Zeit umstellen (Pudding wäre dann ~13 %
  langsamer)?
  **Antwort (23.11.):** Pudding-Panik bleibt, wie es ist.

## Fragen an dich (Veröffentlichung, O8)

- **Lizenz der Firmware-Abbilder:** Die Firmware verbindet GPL-2.0-Code
  (NetSurf, KolibriOS-Teile) mit Apache-2.0-Code (ESP-IDF, esp_hosted).
  Ob ein Binär-Release so weitergegeben werden darf, ist eine
  Rechtsfrage, die ich nicht entscheide – bitte vor dem OK zum Release
  klären (Quellcode im Repo ist nicht betroffen).
  **Antwort (23.11.):** veröffentlichen; die Lizenzfrage steht ehrlich im
  Release-Text unter „Known issues“, dazu das schriftliche Angebot für den
  vollständigen Quellcode samt Patches (Cookie-Fix, PLAN N1).
- **Release v1.0:** lokal fertig – `VERSION` = „1.0 (2026-11-23)“, Paket
  mit `release_paket.ps1 -Version 1.0` gebaut (Release-Prüfung: alle sechs
  Abbilder ohne WLAN-Zugangsdaten, keine Entwicklungs-Schalter, keine
  Spieldaten) unter `release/v1.0/` (nicht im Repo; SHA256SUMS,
  manifest.json), Web-Flasher `docs/flasher/`, Text `docs/release/v1.0.md`.
  Veröffentlicht wird erst mit deinem OK: Abbilder ins GitHub-Release, für
  den Web-Flasher nach `docs/flasher/firmware/`.
  **Antwort (23.11.):** OK – VERSION „1.0“, Paket neu bauen, Tag v1.0,
  Release „ESP32-OS 1.0“, GitHub Pages mit Board-Test, danach U1.

## Für dich: Zusammenfassung der Nacht 22.11.

**Fertig (je mit Nachweis in PLAN.md):** P6 Bildschirmfoto · B0 Flash neu
aufgeteilt (zwei ESP32-OS-Plätze mit Rollback; vorher ganzer Flash zweimal
gesichert und geprüft) · B0b progressive JPEGs · WLAN W0, W1, W3, W3b, W4,
W6, W7, W8, W9 und W-Review (Befunde behoben) · A6 Taskmanager mit echtem
Zwangsbeenden (Endlosschleife am Board per Autopilot beendet, System lief
weiter). U1 (Updates über WLAN) ist als Code fertig und teilweise
nachgewiesen, der Abschluss braucht O8. Nichts gepusht.

**Wichtigste Entscheidungen** (Gründe im Abschnitt darunter): esp_hosted
3.1.0 als gekürzte lokale Kopie (läuft mit der alten C6-Firmware) · W7 und
B0 vorgezogen · B0b vor U1 · B1 (NetSurf, mehrtägig) erst zurückgestellt,
A6 vorgezogen, B1 am Morgen begonnen (Upstream 3.11, Framebuffer-Frontend)
· Taskmanager: erst kooperativ, nach 2 s Zwang; Systemdienste nicht
beendbar · Einstellungen werden jetzt absturzsicher geschrieben.

**Deine Antworten vom 22.11. morgens** (Auftrag Abschnitt 13, PLAN Block 0):
Reihenfolge jetzt V1 Touch oben links → V2 Einstellungen sicher speichern →
Browser (Block E, mit JavaScript) → Rest. Akku/Strom (P5) wartet aufs
Einlöten, C6-Update (W2/W5) später – Anleitungen unten. Updates (U1) mit
lokalem Testserver statt Release. Keine eFuses (README-Hinweis in O8).
Spiele werden eigene Programme im Desktop (Block G), der alte Launcher fällt
weg.

**Erledigt am 22.11. vormittags:** V1 Touch (Ursache: GT911-Treiber
quittierte auch ohne neue Daten → verlorene „losgelassen“-Meldung; eigene
Abfrage, 10 min am Board ohne gemeldete Berührung) · V2 Einstellungen
(drei Ursachen, Sperre + Prüfsumme + temporäre Datei + Sicherungskopie;
Stromausfall an allen 6 Stellen am Board und am PC nachgestellt) · V3
SD-Reste und `C:\ns\src` gelöscht · V4 Anleitungen (unten). V1-Gegenprobe
von dir: langer Druck auf die Uhr löst das Bildschirmfoto weiter aus.

**Am Board jetzt:** normale Firmware im Platz esp32os_a (startet in den
Desktop, WLAN + Internetzeit laufen). Der zweite Platz esp32os_b enthält
Testdaten vom OTA-Test (wird nie gestartet, das nächste Update
überschreibt ihn). Intern liegen Testdateien `/rd/1/laden.html` und
`/rd/1/bilder/` (W9, B0b).

**Stand 22.11. abends – der Browser läuft am Board:** B1 ist abgehakt.
NetSurf 3.11 mit QuickJS-ng ist ein eigenes ESP32-OS-Programm „browser“
(Symbol Globus auf dem Desktop). Am Board nachgewiesen: lokale Seite
gerendert, Schliessen per ✕, zweiter Start (Fotos `docs/nachweise/b1/`).
JavaScript (DOM, Ereignisse, Timer, Neu-Layout nach Änderungen) läuft am
PC; am Board fehlt dafür noch eine Seite mit JS (kommt mit B2, sobald
echte Seiten laden). Zwei Abweichungen (PLAN): Ressourcen im
Firmware-Abbild statt im Flash-Dateisystem, Browser-Heap 10 MB.
Danach der Flash-Absturz geklärt und behoben (Abschnitt „Flash-Absturz“):
Flash-Schreiben parallel zu abgebildetem Lesen; Flash-Sperre, Nachweis
120 s Dauerlast ohne Neustart.
**22.11. abends – Veröffentlichung:** Repo anonymisiert (Subagent im
Worktree), `main` ohne alte Geschichte auf GitHub TheUnkn0wnC0DE/ESP32-OS
(790d419), danach Lizenztexte/O:-Prüfung/UTC (26d99fb, gepusht).
Commits ab jetzt als TheUnkn0wnC0DE, in UTC; Push-Regeln in CLAUDE.md
(nur `main`, nur `origin`, kein force, vorher Prüfungen).

**B2 HTTPS abgeschlossen (Details PLAN B2, `docs/nachweise/b2/`):** HTTPS
mit Zertifikatsprüfung, Zertifikatsfehler abgelehnt, Suche aus der
Adressleiste und Startseite (DuckDuckGo HTML), Touch-Suche → Ergebnis
antippen → Wikipedia-Artikel angezeigt. Wikipedia ist am Board lesbar, aber
langsam (~40 s nach dem Antippen). Unterwegs gefunden und behoben:
- interner RAM (malloc < 1 KB intern statt < 16 KB, Abschnitt „Interner RAM“);
- Programm-Heap: Grössenklassen statt einer sortierten Liste (vorher 240
  Mio. Listenschritte für eine Seite);
- jede Systemfunktion nahm in `pruefe_ende` die Kernsperre (auch jedes
  malloc/free) – jetzt Merker je Faden;
- Funktion 37.3 je Fenster (kurzes Tippen ging im Browser verloren);
- Rückfallebene ohne JavaScript (12 s / JS-Grenze) mit Knopf „Ohne JS“ –
  Abweichung in PLAN: automatisch an Ort und Stelle statt Neuladen;
- Zwischenspeicher 2 MB, JS-Grenze 2 MB am Board.
Werkzeug für B9/B10: `esp32/netsurf/werkzeuge/proxy.py` + PC-Test
`seite_ueber_proxy` stellt echte HTTPS-Seiten am PC nach.
**B3 abgeschlossen:** Zwischenspeicher am Board 2 MB (1,5 MB Quelldaten,
0,5 MB Bilder) statt 12 MB; PC-Test zeigt, dass die Grenze unter Druck hält,
Board-Log über eine ganze Sitzung (`docs/nachweise/b3/`).
**Nächster Schritt:** B4 (Adressleiste, Lesezeichen, Verlauf) laut Plan;
der Nutzer hatte B5 als Nächstes genannt – vor B4 nachfragen.

## Browser-Architektur (Auftrag 13.9, Entscheidung 22.11.)

- **HTML/CSS/Layout: NetSurf 3.11** (rendert am PC schon, siehe B1). Stärken:
  klein, für eingebettete Geräte gebaut, HTML5-Parser, CSS 2.1 + Teile von
  CSS3 inkl. Flexbox. Grenzen: kein CSS Grid, keine Web Components/Shadow
  DOM, kein SVG ausser libsvgtiny.
- **JavaScript: QuickJS-ng 0.18.0** statt Duktape (das NetSurf mitbringt,
  nur ES5). Grund: ES2023 (Klassen mit privaten Feldern, async/await,
  BigInt …), klein (Amalgam eine C-Datei), **Speichergrenze je Laufzeit**
  (eine Laufzeit je Seite → Seite bricht mit „out of memory“ ab, Browser
  und System laufen weiter) und **Unterbrechung** (Endlosschleifen nach
  Zeitgrenze). Geholt und geprüft wie NetSurf (SHA-256 von GitHub).
  Nachweis am PC: `netsurf/src/lib.rs` Tests `javascript_modern`,
  `javascript_grenzen` (64 Bit und i686).
- **DOM- und Web-Anbindung: eigene Schicht für QuickJS** an NetSurfs
  JS-Schnittstelle (`content/handlers/javascript/js.h`: Seite anlegen,
  Skripte ausführen, Ereignisse auslösen) auf libdom. Upstream-Bindungen
  (WebIDL + nsgenbind, nur für Duktape) dienen als Vorlage. Reihenfolge nach
  Nutzen: Window/Document/Node/Element, Ereignisse, Timer, console,
  location/navigator, localStorage (Datei je Herkunft unter /sys),
  XMLHttpRequest und fetch (über den Abrufer von B2), dann was die
  20-Seiten-Liste (B9) am häufigsten verlangt.
  **Stand 22.11. nachmittags:** steht am PC (`netsurf/c/js_quickjs.c` +
  `netsurf/js/vorspann.js`, Umfang in PLAN B7). Aufteilung: C liefert nur
  Grundfunktionen (Knoten-Hüllen mit fester Identität, Baum, Attribute,
  Text, Fragment-Parser, libdom-Ereignisse, Timer, Protokoll); die
  DOM-Klassen selbst sind JavaScript – so bleibt die C-Schicht klein und
  der DOM-Umfang lässt sich ohne C-Änderung erweitern. Zwei Eigenheiten von
  libdom gleicht der Vorspann aus: das Ziel eines Ereignisses steht auch im
  Fang- und Sprudelpfad, und libdom sprudelt auch Ereignisse mit
  `bubbles: false`. Inline-Handler (`onclick="…"`) bekommen nur Elemente,
  die solche Attribute haben (sonst kostete jede Seite eine Hülle je
  Element). Die PC-Tests mit Prüflauf laufen je in einem eigenen
  Kindprozess, weil NetSurf in einem Prozess nur einmal startet (siehe B1
  „Neustart“ weiter unten).
  **Neu-Layout steht am PC** (`netsurf/c/neu_layout.c`, ohne Änderung an
  den NetSurf-Quellen): nach Änderungen (100 ms gebündelt) entsteht der
  Box-Baum neu aus dem DOM, der alte wird erst danach freigegeben. Was
  Zeiger in den alten Baum hält, wird umgehängt: Formularfelder (getippter
  Text bleibt), iframe-Fenster, Fokus, Auswahl; Bilder werden über den
  Cache neu angefordert und die alten danach freigegeben. Kosten am Board
  noch nicht gemessen (kommt mit dem Board-Bau von B1).
- **Neu-Layout nach DOM-Änderungen:** NetSurf baut den Box-Baum einmal nach
  dem Laden. Ändern Skripte das DOM danach (das tun fast alle modernen
  Seiten), muss der Box-Baum neu entstehen – gebündelt (z. B. alle 100 ms)
  aus dem geänderten DOM, dann neu layouten. Das ist die grösste
  Einzelaufgabe und entscheidet, wie viele Seiten wirklich funktionieren.
- **Ehrliche Erwartung:** Einfache bis mittlere Seiten (Wikipedia,
  Suchmaschinen mit HTML-Ergebnissen, Foren, viele Nachrichtenseiten in der
  Lesefassung) sollten gut gehen. Grosse Single-Page-Apps (GitHub-Oberfläche,
  Seiten auf React/Angular mit MBs an JavaScript, CSS Grid) werden „geht
  teilweise“ oder „geht nicht“ sein – 32 MB PSRAM und ein 400-MHz-Kern sind
  dafür knapp. Die Tabelle in B9 zeigt es genau, B10 verbessert gezielt.
- Weitere Bausteine: Abrufer über esp_http_client mit Zertifikatsbündel
  (B2, Cookies), eigene Bedienoberfläche statt der fbtk-Leiste (Tabs,
  Adressleiste mit Suche, Lesezeichen, Verlauf, Downloads, Zoom, Text
  markieren/kopieren über die Zwischenablage des Kerns, Formulare mit der
  Bildschirmtastatur), JPEG/PNG über `kolibri::dekoder` (Hardware-JPEG und
  progressiv aus B0b).

## Anleitung: Akkuanzeige und Strommessung (für P5, wenn der Akku drin ist)

**Spannungsteiler (Akkuanzeige):**
1. Leiste: Pin 15 = GPIO21 (ADC1 Kanal 5), Pin 13 = GND. Die Leiste ist
   nicht wie beim Raspberry Pi belegt – Pin 1 vorher am Platinenaufdruck
   prüfen.
2. Akku+ → **200 kΩ** → Pin 15 → **100 kΩ** → Pin 13 (GND); **100 nF**
   parallel zu den 100 kΩ (beruhigt die Messung). Bei 4,2 V liegen am Pin
   1,4 V (erlaubt bis ca. 3 V). Der Teiler zieht dauernd ca. 14 µA.
3. Mir Bescheid geben – ich schalte in `esp32/firmware/src/board.rs`
   `BATTERY = Some(BATTERY_SUGGESTED)` ein. Abgleich: Akkuspannung mit dem
   Multimeter messen, angezeigte Spannung im Log ablesen, Faktor =
   3,0 × gemessen ÷ angezeigt.

**Strommessung:**
1. Multimeter auf mA (bzw. µA für den Ruhezustand) **in Reihe** in die
   Akku-Plusleitung (zwischen Akku+ und Platine). Alternativ ohne Akku: ein
   USB-Strommesser zwischen Netzteil und Board (misst bei 5 V).
2. Drei Zustände je ca. 30 s ablesen: Desktop aktiv (Bildschirm an),
   Bildschirm aus (Einstellungen → Energie, kurze Zeit wählen), Ruhezustand
   (Startmenü → Ruhezustand). WLAN dabei einmal an, einmal getrennt.
3. Werte mit Zustand an mich – ich trage sie in STATUS ein, damit ist P5
   nachgewiesen. Achtung beim µA-Bereich: Beim Aufwachen fliesst wieder
   viel Strom – vorher auf mA zurückschalten, sonst Sicherung im
   Multimeter.

## Anleitung: C6-Firmware aktualisieren (W2, später)

Ausgangslage: Der ESP32-C6 (WLAN-Chip) meldet esp_hosted-Firmware 0.0.0.
(24.11. berichtigt: Das Update vom P4 aus über OTA geht sehr wahrscheinlich
auch mit der alten Firmware – nur „activate“ kam erst mit 2.6; Weg:
`werkzeuge/board/c2_lauf.ps1`. Die Anleitung hier ist der Weg per Kabel,
falls OTA abgelehnt wird.) **Vorher am Schaltplan von Waveshare prüfen**
(ESP32-P4-WIFI6-Touch-LCD-5, Seite C6): wo UART TX/RX, BOOT (GPIO9) und EN
des C6 herausgeführt sind (Stiftleiste oder Testpunkte) – das weiss ich
noch nicht sicher, darum hier als Prüfschritt.

1. **Sichern (Rückweg!):** USB-UART-Adapter mit **3,3 V** an C6-TX/RX/GND.
   P4 im Download-Modus halten (BOOT gedrückt beim Einstecken), damit er den
   C6 nicht über GPIO54 zurücksetzt. C6 in den Download-Modus: GPIO9 auf
   GND, EN kurz auf GND. Dann:
   `esptool --chip esp32c6 -p COMx flash_id` (Flash-Grösse ablesen) und
   `esptool --chip esp32c6 -p COMx read_flash 0 <Grösse> c6_sicherung.bin`
   – zweimal lesen, beide Dateien müssen gleich sein (SHA-256 vergleichen).
2. **Firmware bauen:** esp-hosted-mcu in der Version des Hosts (3.1.0),
   Projekt `slave`, Ziel esp32c6, Transport SDIO – das bereite ich vor
   (`idf.py set-target esp32c6`, Konfiguration wie der Host: SDIO, 4 Bit).
3. **Aufspielen:** C6 wieder in den Download-Modus,
   `esptool --chip esp32c6 -p COMx write_flash 0x0 <bootloader> …` (die
   genaue Zeile erzeugt `idf.py`). Kabel ab, Board normal starten.
4. **Prüfen:** Im Log muss stehen `coprocessor=3.1.0` (statt 0.0.0), das
   WLAN verbindet sich wie vorher. Danach geht W5 (iTWT) und künftige
   Updates gehen vom P4 aus (W2).
5. **Wenn es schiefgeht** (kein WLAN, C6 meldet sich nicht):
   C6 in den Download-Modus und die Sicherung zurück:
   `esptool --chip esp32c6 -p COMx write_flash 0 c6_sicherung.bin` –
   danach ist alles wie vorher. Der P4 und ESP32-OS sind davon nicht
   betroffen; ohne C6 läuft alles ausser WLAN.

## Nacht 22.11. (selbständig, Entscheidungen)

- P5: PWR-Knopf und Strommessung warten auf dich → Abweichung, weiter mit
  P6. Grund: ohne Drücken am Board bzw. Messgerät nicht nachweisbar.
- P6 fertig. Startmenü: Beispielprogramme unter „Mehr Programme…“, weil
  das Menü am Board sonst über die Taskleiste ragte.
- Absturz gefunden und behoben: `static Mutex` (Symbol-Zwischenspeicher)
  wurde zuerst in einem Programmfaden gesperrt → pthread-Objekt im
  Programm-Heap → nach Programmende überschrieben (Load access fault beim
  Öffnen des Dateimanagers). Regel: statische Mutexe nur im
  Kern-Abschnitt sperren; die Uhr-Korrektur gleich mit abgesichert.
- Am Board meldete der Touch die ganze Nacht eine dauerhafte Berührung bei
  Panel (81, 1232) (linke obere Ecke quer) – liegt etwas auf dem Display?
  Entscheidung: Ein Punkt, der 60 s unverändert liegt, wird ignoriert (nur
  dieser Punkt); Autopilot-Builds ignorieren echten Touch ganz.
- Auf der SD liegen jetzt drei Test-Bildschirmfotos in `/Screenshots`.
- B0 vorgezogen (vor dem WLAN), Grund: factory-Partition 96 % voll. Neue
  Aufteilung: zwei ESP32-OS-Plätze (OTA + Rollback, Bootloader mit
  `CONFIG_BOOTLOADER_APP_ROLLBACK_ENABLE`), Doom/Quake je 2 MB, 16 MB Daten.
  Vorher den ganzen Flash zweimal gesichert und geprüft
  (`sicherung/`, nicht im Repo). Quake-PAK liegt jetzt auf der SD
  (`ESP32-OS/quake/pak0.pak`, vom Board aus dem Flash kopiert, CRC geprüft).
  Die Doom-/Quake-Programme linken den Desktop nicht mehr mit (1,7 MB).
  Flashen jetzt `bauen_flashen.ps1 -Nur esp32os` („factory“ geht weiter).
- W0: `wlan.local` (in `.gitignore`) hält die Test-Zugangsdaten; nur
  `bauen_flashen.ps1 -Wlan` liest sie (als Build-Variablen, ohne Ausgabe).
  Prüfung `werkzeuge/geheimnis_pruefen.py` zählt nur Treffer (Repo und
  `git log -p --all`), gibt die Werte nie aus.
- W1: esp_hosted **3.1.0** (nicht 2.13.x). Grund: Laut Migrationsanleitung
  arbeitet der 3.x-Host mit C6-Firmware 0.0.6+/1.x/2.x zusammen – die
  Version auf dem C6 ist unbekannt, und so läuft das WLAN auch ohne
  C6-Update. esp_wifi_remote fest auf 1.6.5.
- W1: Die Registry-Fassung von esp_hosted hat Beispiel-/Testordner mit
  Pfaden über 260 Zeichen; der Komponenten-Manager scheitert beim Kopieren
  in den Build-Ordner. Ersatz: `werkzeuge/komponenten_holen.py` lädt das
  Archiv der festen Version, prüft SHA-256 und entpackt ohne Beispiele/
  Tests/Doku nach `C:\ec\v3.1.0\espressif__esp_hosted`; eingebunden per
  `override_path` (gilt projektweit). Windows-Langpfade (Registry) habe ich
  nicht angefasst – Systemeinstellung.
- W1: Autostart von esp_hosted vor `app_main` abgeschaltet
  (`CONFIG_ESP_HOSTED_AUTO_CALL_INIT_BEFORE_APP_MAIN=n`). Grund: Der
  Konstruktor wird per `--undefined` immer gelinkt und hätte den C6-Transport
  auch in Doom/Quake gestartet (Aufgabe Prio 23, SDIO-Interrupts). Das OS
  startet ihn in `wlan.c` selbst.
- W1: Erster Lauf am Board: Transport steht (SDIO 4 Bit, 40 MHz, C6
  erkannt), aber der C6 meldet Firmware **0.0.0** und die erste RPC-Anfrage
  blieb ohne Antwort; dazu „mempool OOM (RX)“: Nach dem Start der Anzeige
  sind nur 19 KB intern frei (4 KB DMA-fähig). W7 (Puffer in den PSRAM)
  darum vorgezogen. Die 3.x-Option `EH_HOST_PORT_DMA_PREFER_SPIRAM` wirkt
  auf dem P4 nicht (fragt PSRAM mit DMA-Kennung an) → kleine Anpassung an
  esp_hosted (`komponenten_holen.py`, mit Prüfung des Originaltexts):
  PSRAM auf die L2-Cache-Zeile ausgerichtet; der SDMMC-Treiber des P4 kann
  DMA mit PSRAM-Puffern.
- W3: In Test-Builds (`-Wlan`) zeigt die Oberfläche keine echten SSIDs
  („Testnetz (wlan.local)“, „Netz 1…“), damit weder dein Netz noch die der
  Nachbarn auf Nachweisfotos landen; das Testnetz steht oben, der
  Passwort-Dialog ist damit (verdeckt) vorbelegt. Normale Builds zeigen die
  echten Namen.
- W3/W4: Bekannte Netze (höchstens 8) liegen im NVS des P4. Das NVS ist
  nicht verschlüsselt (bräuchte Flash-Verschlüsselung/eFuses – nicht ohne
  dich). Unsichere Netze (WEP, WPA ohne 2) werden abgelehnt.
- W1 gelöst: Die Bildpuffer der Anzeige nahmen je nach Startreihenfolge den
  ganzen internen RAM, dann hing der WLAN-Start still. Jetzt lassen sie
  64 KB übrig (`hw::INTERN_RESERVE`), ein Wächter meldet Hänger nach 15 s.
  Lage der Bildpuffer unverändert (61/61 KB intern, 40 KB PSRAM).
- Speicherfehler gefunden (PC-Test stürzte ab): `kern::wlan` legte SSID/
  Passwort aus dem Heap des Programms im Kern ab. Jetzt entsteht alles, was
  im Kern bleibt, im Kern-Abschnitt (wie beim Symbol-Zwischenspeicher).
- W3b: Internetzeit über `pool.ntp.org` (SNTP von lwIP), Schalter in
  „Datum & Zeit“ (Standard an, ini `ntp`). Gestellte Zeit wird sofort
  gesichert (Rückfall nach dem Ausschalten).
- W6: Signal in der Taskleiste (4 Balken; getrennt = rotes Kreuz), Antippen
  öffnet Einstellungen → WLAN.
- **Am Board gemerkt:** Dein Testnetz steht jetzt im NVS (aus dem W3-Lauf
  per Touch). Das Board verbindet sich nach jedem Start selbst. Vergessen:
  Einstellungen → WLAN → „x“ in der Zeile.
- W2 (C6-Firmware): Der C6 hat Firmware 0.0.0. Ein Update vom P4 aus (OTA
  über SDIO) gibt es erst ab C6-Firmware 2.6 → mit 0.0.0 nur per Kabel am
  C6. Laut deiner Regel 3 nur vorbereiten. WLAN läuft auch so (3.x-Host ist
  abwärtskompatibel).
- W5 (iTWT): umgesetzt, aber die C6-Firmware 0.0.0 kennt die Anfrage nicht
  → wartet auf W2.
- W8: Unter Last brach der SDIO-Empfang ab (alte C6-Firmware streamt
  mehrere Pakete, meldet den Modus aber nicht) → zweite Anpassung an
  esp_hosted (dynamische Empfangspuffer). Danach 10–25 Mbit/s ohne Fehler.
- W9: KolibriOS-Sockets (Funktion 75) auf `std::net`/lwIP; network.obj
  nativ. `exit()` in C-Programmen beendete vorher das ganze System (Host-
  libc) – jetzt nur das Programm. Nachweis mit dem Original-Beispiel
  `http_tcp_demo.c` und einem eigenen Download-Programm (`netz_laden.c`,
  lädt die Seite vollständig und speichert sie).
- W-Review (Subagent) fand u. a. einen Wettlauf zwischen automatischem
  Wiederverbinden und Verbinden von Hand (falsches Netz hätte gemerkt
  werden können) und ein Socket-Leck beim Zwangsbeenden am Board – beides
  behoben, Rest siehe PLAN „Abweichungen“.
- B0b vor U1 gezogen: U1 braucht für den vollen Nachweis ein GitHub-Release
  (O8, nur mit deinem OK). U1-Code ist trotzdem fertig: HTTPS mit
  Zertifikatsprüfung (abgelaufene und selbst signierte Zertifikate werden
  abgelehnt), Prüfsumme, OTA in den zweiten Platz, Einstellungen → System.
  Repository für Releases: `TheUnkn0wnC0DE/ESP32-OS` (beim Bauen änderbar
  mit `ESP32OS_UPDATE_REPO`).
- U1: TLS braucht Speicher – mbedTLS im PSRAM, AES/SHA in Software (die
  Hardware-AES fand keinen internen DMA-Speicher mehr und stürzte ab).
- Einstellungen: 11 Kacheln (6 × 2), neu „WLAN“ und „System“.
- B1 (NetSurf): Wahl Framebuffer-Frontend von NetSurf (upstream), eigene
  libnsfb-Fläche auf ein Kern-Fenster, Abrufe über esp_http_client mit dem
  Zertifikatsbündel aus U1. Grund: Das Framebuffer-Frontend ist das
  kleinste, ohne GTK/SDL. Der KolibriOS-„Port“ kommt nicht in Frage: Im
  KolibriOS-Repo liegt unter `programs/network/netsurf` nur ein Lader, der
  ein fertiges x86-Programm von ftp.kolibrios.org herunterlädt – die
  Quellen sind nicht dabei (geprüft 22.11. früh; vorher hatte ich hier
  fälschlich „Menuet-Bibliotheken“ als Grund genannt). Erst A6 vorgezogen
  (mehrtägiger Port, halbfertig nicht nachweisbar), am Morgen begonnen.
- B1 Quellen: `netsurf-all-3.11.tar.gz` von download.netsurf-browser.org
  (offiziell, 9,1 MB, Dezember 2023; NetSurf mit allen eigenen
  Bibliotheken), SHA-256 `4dea880f…44b7b` im Skript festgelegt. Ablage wie
  bei esp_hosted ausserhalb des Repos unter `C:\ns` (kurze Pfade).
  `C:\ns\src` ist ein erster Probe-Entpackordner von mir – kann weg, ich
  lösche ausserhalb des Repos nichts. Das Holskript löscht nichts mehr (ein
  früherer Stand hat einmal seinen eigenen, kurz zuvor angelegten Ordner
  `C:\ns\3.11` neu entpackt). Es gibt hier kein make/gperf: Quelllisten
  liest build.rs aus den Upstream-Makefiles, die gperf-Tabelle von libhubbub
  erzeugt das Skript gleichwertig (Binärsuche statt perfektem Hash).
- B1 zlib: NetSurf braucht zlib (gepackte Messages, Hash-Tabellen). Statt
  eines Stummels die echte zlib 1.4 von zlib.net (1,5 MB), SHA-256
  `02dd1597…d584` wie auf zlib.net veröffentlicht, nach `C:\ns\zlib-1.4`.
- B1 Kern: Der NetSurf-Kern läuft am PC (64 Bit und i686), übersetzt wie
  upstream als Release-Variante (NDEBUG). iconv: eigener Ersatz auf den
  Codecs von libparserutils; „Seite komplett speichern“ weggelassen
  (braucht Regex) – beides als Abweichung in PLAN.
- B1 nächster Schritt (Plan): NetSurf als KolibriOS-C-Programm wie die
  übrigen C-Programme (`/FIkolibri_libc.h`: malloc → Heap des Programms über
  Funktion 68, Dateien über Funktion 70) – so gibt Beenden/Zwangsbeenden
  allen Speicher frei. Framebuffer-Frontend upstream, libnsfb mit eigener
  Fläche „esp32os“ (Puffer → Fenster über Funktion 65, Ereignisse über
  Funktion 10/23/37 → nsfb-Ereignisse). Programmbau nur i686 + Board (wie
  alle C-Programme); die Bibliotheksproben bleiben auch auf 64 Bit.
- B1 Stand am Morgen: libnsfb und das ganze Framebuffer-Frontend lassen
  sich am PC übersetzen (Schrift und Symbole erzeugt). Offener Haken:
  Programme laufen im gemeinsamen Adressraum, statische Daten überleben
  einen Neustart – NetSurf merkt sich z. B. das Beenden in
  `static bool fb_complete` (gui.c); ein zweiter Start ginge sofort zu.
  Lösung kommt mit dem Programm-Bau: entweder geprüfte Anpassungen wie bei
  esp_hosted (Originaltext-Prüfung) oder die Daten der NetSurf-Objekte beim
  Start neu initialisieren (eigener Linker-Abschnitt am Board). Ein
  PC-Test „zweimal hintereinander starten“ soll das absichern.
  Versuch (22.11. früh, nicht eingecheckt): Der zweite Start im selben
  Prozess scheitert an `guit` (desktop/gui_factory.c, global, von
  netsurf_exit nicht zurückgesetzt) → „operation table failed
  registration“, danach `die()` → `exit(1)`. Lösungsweg (Vorschlag):
  (1) Liste aller beschreibbaren statischen/globalen Daten der NetSurf-
  Objekte (nm, .data/.bss) und je Eintrag prüfen; (2) zurücksetzen ohne
  Upstream-Änderung über Hüll-Dateien (`#include "…/gui.c"` plus eine
  Rücksetzfunktion im selben Übersetzungseinheit – erreicht auch `static`)
  bzw. am Board die .data/.bss der NetSurf-Bibliotheken über einen eigenen
  Linker-Abschnitt beim Start neu laden. `exit()` im Programm beendet über
  kolibri_libc nur das Programm (W9), nicht das System.
  Messung (llvm-nm, i686): 714 beschreibbare Datensymbole (Kern 521,
  Frontend 125, libdom 48, libcss 13, Rest < 5) – zu viele für Handarbeit.
  Entscheidung (Vorschlag für den Board-Bau): alle .data/.bss der
  NetSurf-Bibliotheken per ESP-IDF-Linker-Fragment in einen eigenen
  Abschnitt mit Start-/Ende-Symbolen; beim ersten Programmstart
  Schnappschuss in den PSRAM, bei jedem weiteren Start zurückspielen.
  **Umgesetzt am PC (22.11. abends):** dasselbe Verfahren mit Pragmas
  (`compat/ns_abschnitt.h`, `c/programm_daten.c`); i686-Tests starten
  NetSurf mehrfach im selben Prozess als Kern-Programme. Grösse i686:
  .nsd 364 KB + .nsb 231 KB (inkl. grosser Tabellen, die nie beschrieben
  werden – am Board legt GCC echte Konstanten nach .rodata, die Sicherung
  wird dort kleiner). Zwei Fallen gefunden und behoben: Konstruktoren vor
  main (libnsfb-Flächen) stehen schon in BSS → BSS mitsichern statt
  nullen; LLVM legt nie beschriebene Variablen als Konstanten in denselben
  Abschnitt und macht ihn damit schreibgeschützt → Marke je Datei.
  Startparameter von Programmen sind wie bei KolibriOS auf 256 Zeichen
  begrenzt (lange data:-Adressen würden abgeschnitten).
  Am PC beendet der Kern C-Programme nicht von aussen (das Abwickeln kann
  keine C-Rahmen durchlaufen); Tests schliessen den Browser per Tipp auf
  den Schliessen-Knopf, am Board löscht der Kern den Task.
  Vollständig, ohne Upstream-Änderung. Die PC-Tests starten NetSurf dafür
  je Lauf in einem eigenen Prozess.
- A6 Taskmanager mit echtem Zwangsbeenden: Board hält fremde Programm-Tasks
  mit `vTaskSuspend` an, aber nur ausserhalb von Kern-Code; der Aufräumer
  löscht Task, Stapel, Heap, Fenster, Sockets. „Beenden“ wartet 2 s auf das
  kooperative Ende, dann Zwang. Neu im Startmenü „Task-Manager“; Testprogramm
  `endlostest` (nicht im Menü). Grund für die Umleitung von printf der
  C-Programme auf das Debug-Board: siehe PLAN „A6 Zwangsbeenden nur
  ausserhalb von Kern und Treibern“. Die Anzeigeschleife läuft im Desktop
  mit Priorität 5 über den Programmen (3): eine Endlosschleife blockiert die
  Bedienung nicht.
- A6-Review (Subagent, vorgezogen wegen der heiklen Nebenläufigkeit) fand
  zwei schwere Lücken: Anhalten mit gesetzter Heap-Sperre (Aufräumer hängt)
  und globale Sperren ausserhalb des Kern-Abschnitts (WLAN-Suche, Update,
  Sockets → WLAN/Update für immer blockiert). Behoben mit geschützten
  Abschnitten (`kern::geschuetzt`), Prüfung vor und nach dem Anhalten,
  Austragen unter der Prozesstabelle und Freigabe durch den Aufräumer;
  danach Board-Lauf wiederholt.

## Was läuft

Stand v1.0 (alle Punkte mit Nachweis in PLAN.md; Abnahme O4 am Board):

- **Start:** Board startet direkt in den ESP32-OS-Desktop (Startbild,
  Symbole, Taskleiste mit WLAN-Anzeige und Uhr, Startmenü mit Ordnern
  Spiele/System/Mehr), Desktop fertig 3,4 s nach dem Einschalten;
  Ersteinrichtung beim ersten Start (Sprache, Tastatur, Uhr, WLAN).
- **Kernschicht:** Prozesse mit eigenem PSRAM-Heap, KolibriOS-
  Systemfunktionen nativ, Original-Skin und -Schriften, KolibriOS-C-
  Programme nativ übersetzt, Compositor mit Dirty-Rects, Absturzschutz
  (Meldung, auch nach CPU-Ausnahme), zwei Firmware-Plätze mit Rollback.
- **Touch:** Tippen, Halten = Kontextmenü, Wischen, Zwei-Finger-Zoom,
  Titelleiste ziehen, Doppeltipp maximiert; Bildschirmtastatur (DE/CH/US)
  öffnet sich bei Textfeldern von selbst; Kopieren/Einfügen; Touchpad-Modus.
- **Programme:** Dateimanager (SD + intern), Bildbetrachter (JPEG über die
  JPEG-Einheit, PNG, GIF, BMP, Wischen, Zoom), Einstellungen (Anzeige, Ton,
  Akku, Datum/Zeit mit NTP, Touch, Hintergrund, Speicher, Sprache, Energie,
  WLAN, System mit Updates), Notizen, Rechner, Uhr mit Wecker und Timer,
  Kalender, Musik (MP3 von der SD), Task-Manager, Bildschirmfoto, Info.
- **WLAN (Wi-Fi 6 über den C6):** Netze suchen und verbinden per Touch,
  gemerkte Netze, automatisch nach dem Neustart, Uhrzeit per NTP.
- **Browser (NetSurf 3.11 + QuickJS-ng):** HTTPS mit Zertifikatsprüfung,
  Adressleiste mit Suche, Tabs, Lesezeichen, Verlauf, Downloads, Zoom,
  Text markieren und kopieren, Formulare mit der Bildschirmtastatur,
  JavaScript (DOM, Ereignisse, Timer, fetch/XHR, Cookies, localStorage),
  Rückfall ohne JavaScript; Scrollen mit 32 Bildern/s.
- **PDF-Betrachter:** PDF von SD/intern (auch aus dem Dateimanager),
  Rollen, Blättern, Zoom per Touch; Text in der Systemschrift.
- **Spiele:** Pudding-Panik, Würfelwelt, Doom, Quake starten vom Desktop
  (Doom/Quake in eigenen Partitionen), zurück per Home-Taste;
  Spieldaten von der SD-Karte (nicht in der Firmware).
- **Updates über WLAN:** Code fertig (HTTPS, Prüfsumme, OTA, Rollback),
  der Abschluss braucht das erste Release (U1, O8).
- **Stabilität:** 1 h Langtest mit Browser und WLAN ohne Absturz (O5).

## Messwerte

- O4 Spiele am Board (23.11., vom Desktop gestartet, Bildrate am Panel):
  Pudding-Panik 55,0, Würfelwelt 27,6, Doom 55,0, Quake 27,5 FPS
  (`docs/nachweise/o4/o4_3…6_*_log.txt`).
- Z1 PDF-Betrachter am Board (23.11.): A4-Seite 566×801 mit JPEG, PNG mit
  Transparenz, Text und Flächen 244 ms (vorher in f64: 2474 ms), Textseite
  124 ms, Diagramm 103 ms, gezoomt 1303×921 85 ms; Datei öffnen 52 ms
  (`docs/nachweise/z1/`).
- O1 Scrollen im Browser (23.11., Board, Wikipedia „ESP32“, je
  Wischbewegung): vorher 12,1 Bilder/s, nachher 32,2 Bilder/s (Verschieben
  27 → 4 ms, Zusammensetzen 21 → 6 ms, Ausgabe 27 → 17 ms je Bild;
  `docs/nachweise/o1/o1_scroll_log.txt`).
- O1 Desktop-Symbole beim Start: `@icon` 923 → 162 ms, Desktop fertig 4,30 →
  3,36 s nach dem Einschalten (`o1_icon_log.txt`).
- O7 Startzeit (23.11., ab Einschalten bis Desktop mit Symbolen): vorher
  5,57 s, nachher 4,16 s. Davon ~2,0 s Bootloader/Laden/PSRAM bis
  „ESP32-OS startet“, 0,13 s bis zu den Einstellungen, ~0,8 s Symbole.
- W8 WLAN-Durchsatz am Board (22.11., 2,4 GHz, −45 dBm, Kanal 6, C6-
  Firmware 0.0.0): TCP PC→Board 11,6 Mbit/s, TCP Board→PC 9,8 Mbit/s,
  UDP PC→Board 24,6 Mbit/s (bei 20 Mbit/s Senderate 7 % Verlust),
  UDP Board→PC 24,3 Mbit/s (`docs/nachweise/w8_durchsatz.txt`).
- W7 interner RAM (22.11.): vorher (Puffer intern) nach dem Start 5 KB
  frei, „mempool OOM“, WLAN-Start scheiterte. Nachher (Puffer, Stapel,
  lwIP im PSRAM; Bildpuffer lassen 64 KB Reserve): beim Spielstart 33 KB
  frei, im Betrieb mit Verbindung 12–20 KB (kurz nach dem Start einmal
  2 KB, während WLAN, Anzeige und NTP gleichzeitig hochfahren). Bildpuffer
  unverändert 61/61 KB intern, 40 KB PSRAM (`w7_speicher.txt`).
- W1/W4: Verbindung 4,5–4,7 s ab Auftrag (Transport zum C6 2,1 s nach dem
  Start), NTP-Abgleich 1–3 s danach.
- B0b: progressives JPEG 640×480 in Software 888 ms (Baseline-Software
  810 ms, Hardware 55,7 ms).

- P3 `@icon` (Desktop) zeichnet am Board in 360–650 ms neu (nach „alles
  neu zeichnen“, z. B. Sprache/Hintergrund). Währenddessen reagiert ein
  anderes Programm verzögert; Tipps in sein eigenes Neuzeichnen gehen wie
  in KolibriOS verloren → in O1 beschleunigen. Erledigt (O1): 162 ms beim
  Start.

- P2 JPEG 640×480 (4:2:0) am Board: Hardware-JPEG 55,8 ms inkl.
  YUV→RGB in Software (63 ms im Betrachter inkl. Lesen), Software-Dekoder
  810 ms. Progressives JPEG: Hardware nicht unterstützt (Code 0x105).
  Bildbetrachter zeichnet 566×259 in 62–143 ms (nächster Nachbar).

- K5 Board (Desktop 640×360, PPA ×2, Panel 55 Hz): leerer Desktop 0 neu
  gezeichnete Bilder/s (Compositor-Prüfung 0,01 ms); Fenster 240×160 im
  Kreis verschieben: 55,0 FPS, Compositor 7,3 ms/Bild für ~95 000 px
  (Dirty-Rects, Doppelpuffer), Streifen + PPA ~10–11 ms Ausgabe, p99
  14,5 ms. Optimierung (Hintergrund unter Fenstern nicht füllen) → O1:
  war schon in B5 erledigt (unter einem deckenden Fenster wird nichts
  gefüllt).
- K1 Board: 40 Programmstarts (normal/Absturz/Speicher voll/beendet) in
  ~5 s, PSRAM-Verlust ab Runde 2: 0 B.

## Detailentscheide

- Arbeitsordner ist dieser Ordner (Vorgabe Nutzer). Code per `git fetch` aus
  dem alten Repo des Vorgängerprojekts übernommen (Remote `lokal`, nur
  lesen); `origin` = GitHub `TheUnkn0wnC0DE/ESP32-OS` (nichts pushen ohne OK),
  das frühere GitHub-Repo heisst als Remote jetzt `pudding-panik`.
  Das alte Repo bleibt unverändert, Branch `konsole` dort lauffähig.
- Die drei nicht committeten Firmware-Dateien aus Übergabe 4.1 (`display.rs`,
  `hw.rs`, `pipeline.rs`) sind hierher kopiert und werden in K0 geprüft.
- Quake-Fix `4af4f06` (`lokal/worktree-wf_dd0ea25e-2d8-1`) und Ton `4444567`
  (`lokal/worktree-wf_dd0ea25e-2d8-2`) sind geholt, noch nicht übernommen.

- Bauen: `bauen_flashen.ps1` nutzt hier Laufwerk `O:` (subst auf dieses
  Repo) und Build-Ordner `C:\eo`, damit es nicht mit dem alten Repo (`P:`,
  `C:\pt`) kollidiert. Aufruf als eigener Prozess
  (`powershell -File … -NurBauen > log 2>&1`), nicht mit `*>&1` – sonst bricht
  PS 5.1 an cargo-stderr ab.
- Spieldaten `DOOM1.WAD` / `pak0.pak` aus dem alten Repo kopiert (gitignored).

- **Kernschicht (K1), Crate `esp32/kern`** (std, Board + PC):
  Programme = statische `ProgrammEintrag { name, heap_kb, stapel_kb, start }`.
  Jedes Programm bekommt einen eigenen Bereich (Board: PSRAM) mit eigenem
  First-Fit-Heap (`heap.rs`). `KernAlloc` ist `#[global_allocator]`: Belegen
  nach Faden-Kontext (Programm-Faden → Programm-Heap; Kern-Code und System →
  System-Heap), Freigeben nach Adresse. Regel: Was ein Programm überlebt,
  wird nur in `kern_abschnitt` belegt. Heap voll → Notbelegung aus dem
  System (geführt, beim Aufräumen frei) und Ende „Speicher voll“.
  Ende/Absturz → Aufräum-Thread räumt jeden beendeten Faden sofort ab
  (Board: Faden hält sich an, Aufräumer löscht ihn und gibt TCB/Stapel frei)
  und gibt den Bereich eines beendeten Programms beim nächsten Durchlauf frei. Board (`firmware/src/kern_board.rs`): statische FreeRTOS-
  Tasks, Stapel im Programm-Heap, TCB intern, Kontext in TLS-Platz 1
  (`CONFIG_FREERTOS_THREAD_LOCAL_STORAGE_POINTERS=3`, pthread nutzt 0), Ende
  per `vTaskDelete(NULL)`, Panik beendet nur den Faden. PC: Threads +
  `catch_unwind`.
- Am Board ist zurzeit die Selbsttest-Firmware (K1) aufgespielt: läuft beim
  Start 5 s Selbsttest, danach normal die Konsole.

- **K2 Fenstersystem:** Puffer je Fenster (RGB565), Compositor in
  `fenster.rs`; logische Auflösung vorerst 640×360 (D2 entscheidet endgültig).
  Schriften aus `char.mt`/`charUni.mt` (Original). Tests mit Erwartungsbildern
  (`tests/erwartet/*.png` + `.fnv`, neu mit `ERWARTET_NEU=1`).
- **K3 C-Programme:** Crate `esp32/kolibri` – Original-C-Quellen in `c/`,
  native `include/sys/ksys.h` (Konverter `werkzeuge/ksys_nativ.py`),
  `kos_syscall` in `kern/src/abi.rs` (nur 32 Bit). PC-Tests mit
  `--target i686-pc-windows-msvc` (clang-cl), Board mit riscv32-esp-elf-gcc.
- KolibriOS-Repo nur als Sparse-Klon unter `extern/` (gitignored). Achtung:
  `git grep`/`ls-tree -l` laden dort alle Blobs nach – nicht benutzen.

## Tests (alle am PC, Ordner `esp32`)

```text
cargo test --profile sim -q -p kern                                    # K1, K2, K4
cargo test --profile sim -q -p kolibri --target i686-pc-windows-msvc   # K3/K7 (C-Programme)
cargo test --profile sim -q -p kolibri                                 # K7 Dekoder, libini, Umlaute
python kolibri/werkzeuge/praefix.py name=c/quelle.c …                  # neues C-Programm einbinden
python netsurf/werkzeuge/quellen_holen.py                              # NetSurf-Quellen nach C:\ns (einmal)
cargo test --profile sim -q -p netsurf                                 # B1 Parser/Seite, B7 JavaScript (auch --target i686-pc-windows-msvc)
ERWARTET_NEU=1 …                                                       # Erwartungsbilder neu
powershell -File firmware\bauen_flashen.ps1 -NurBauen -Nur esp32os > log 2>&1
```

- **K5 Anzeige:** Crate `esp32/desktop` = `konsole::Spiel`; `kern::sys::Schirm`
  setzt Dirty-Rects in zwei Puffer zusammen, `FrameData::vollbild565` reicht
  den Puffer ohne Kopie an die Streifen-Pipeline; `Spiel::unveraendert` →
  Firmware zeichnet nichts neu. PPA scharf (`glatt = false`).

- **Board-Builds (Entwicklung):** `ESP32OS_DESKTOP=1` (Desktop statt
  Konsole), `ESP32OS_START=<programm>`, `ESP32OS_AUTOPILOT="ms:x:y:tasten,…"`
  (Touch einspeisen), `KONSOLE_BILDER=s,s` (Fotos, auch bei stehendem Bild),
  `KERN_SELBSTTEST=1` (K1), `KERN_DATEITEST=1` (K6). Neue C-Komponenten:
  `firmware/komponenten/esp32os` (SD), `kolibri/kolibri_c`; das Build-Skript
  baut ESP-IDF neu, wenn dort Dateien neuer sind.
- Am Board zurzeit: Desktop-Testbuild mit basic_gui (K3b).

- **Shell (Crate `desktop`):** `shell.rs` (@start, @icon, @taskbar, @menu,
  info), `gesten.rs` (Touch → Kern-Eingaben, testbar mit Zeitstempeln),
  `tastatur.rs` (@tastatur). Autopilot-Format: „ms:x:y:1“ Finger an (x,y),
  „ms:x:y:0“ los, „ms:x1:y1:x2:y2“ zwei Finger – geht durch die
  Gestenerkennung wie echte Berührung. Fotos blockieren die Schleife ~7 s:
  Zeitplan so legen, dass Tipps nicht in eine Übertragung fallen.
- **Tests mit Gesten:** zwischen Druck- und Loslass-Schritt echte Zeit lassen
  (Programme lesen 37.2), sonst verpassen sie den Klick.

- **Board-Autopilot nur in eigenen Testdaten:** Nach dem Flashen startet
  die Firmware sofort (Autopilot läuft einmal unbeobachtet), `--reset` startet
  ihn ein zweites Mal. Ein abgebrochener erster Lauf verschiebt die Lage der
  Zeilen → Autopilot-Abläufe mit Datei-Änderungen nie blind auf echten Daten;
  Testordner vorher anlegen bzw. Lauf nach dem Flashen abwarten.
- **SD (21.11.):** Vom P1-Board-Test liegen noch der leere Ordner `z` und
  `autoboot (Kopie).txt` (Kopie, 20 B) im SD-Wurzelordner – sonst
  unverändert. FatFs jetzt mit langen Namen (LFN, UTF-8, CP850).
- **Flash (seit B0):** esp32os_a/b je 5,9 MB (ESP32-OS 1,9 MB), doomapp/
  quakeapp je 2 MB (1,7 MB), daten 16 MB.

## Flash-Absturz (22.11. abends, geklärt und behoben)

- **Befund:** Als der Browser beim ersten Start ≈200 KB ins
  Flash-Dateisystem schrieb, hängte sich das Board auf (Watchdog
  `HP_SYS_HP_WDT_RESET`) bzw. stürzte ab (Kern 0 in `read_otadata`,
  Kern 1 mit Store-Fehler).
- **Ursache:** Code und Konstanten laufen aus dem PSRAM
  (`CONFIG_SPIRAM_XIP_FROM_PSRAM`). Dann setzt ESP-IDF
  `SPI_FLASH_CACHE_NO_DISABLE`: Flash-Schreiben/-Löschen über SPI1 nimmt nur
  einen Mutex, sperrt den Cache nicht und hält den anderen Kern nicht an
  (`spi_flash_os_func_app.c`). Die ESP-IDF-Doku nennt das sicher – sie
  übersieht abgebildeten Flash: Wer zur selben Zeit Flash über den Cache
  liest (`esp_partition_mmap`), legt das System lahm. Genau das tun die
  `esp_ota_*`-Funktionen (otadata über mmap, Prüfung des Abbilds in
  `esp_ota_end`), die ESP32-OS beim Start, beim Wechsel zu Doom/Quake und
  beim Update aufruft.
- **Nachstellung** (`firmware/komponenten/esp32os/flashtest.c`,
  Entwicklungs-Build `ESP32OS_FLASHTEST`): Kern 0 löscht/schreibt 64-KB-
  Blöcke im Ende des freien Platzes esp32os_b (nie im Dateisystem), Kern 1
  liest dabei otadata wie `read_otadata`. Ohne Sperre: Watchdog-Neustart in
  den ersten 5 s, bei jedem Start (12 Neustarts in 60 s,
  `docs/nachweise/flash/flash_ohne_sperre_*.txt`).
- **Abhilfe:** Flash-Sperre (`firmware/komponenten/esp32os/flash_sperre.c`):
  hüllt die start/end-Haken des Standard-Flashs, jede SPI1-Operation (FAT,
  NVS, OTA) hält sie; alle Aufrufe, die abgebildeten Flash lesen
  (`esp_ota_*` in `slots.rs`, `update.c`), nehmen sie vorher. Wird als
  Erstes in `main` eingerichtet.
- **Nachweis:** mit Sperre 120 s Dauerlast, 483 Blöcke (≈30 MB gelöscht und
  geschrieben) zwischen 8223 otadata-Abfragen, 0 Fehler, kein Neustart,
  Desktop startet danach normal
  (`docs/nachweise/flash/flash_mit_sperre_120s.txt`). Danach die
  Testreste `/daten/netsurf` (23 Dateien, 177 772 Byte, nur bekannte Namen)
  bei laufendem System gelöscht, ohne Neustart
  (`docs/nachweise/flash/netsurf_testreste_geloescht.txt`).
- **Folge:** Während eines Updates (Löschen des Zielplatzes in
  `esp_ota_begin`) warten andere Schreibvorgänge, bis es fertig ist –
  sie blockieren, statt das System zu gefährden.
- **Doom und Quake (eigene Programme doomapp/quakeapp):** beide binden
  dieselbe Firmware-Komponente ein und richten die Sperre beim Start ein
  (Log „flash_sperre: eingerichtet“; Symbole per `nm` in beiden Abbildern).
  Abgebildeten Flash liest dort nur `esp_ota_*` (Rückkehr zu ESP32-OS) –
  über `slots.rs`, also gesperrt. Die Doom-WAD liest Doom über FAT in den
  PSRAM (kein mmap), Quakes pak0.pak kommt von der SD-Karte; eine Suche im
  ganzen Repo nach `esp_partition_mmap`/`spi_flash_mmap` findet keine
  weiteren Leser.
- **Nachweis Doom:** Entwicklungs-Haken `DOOM_SPEICHERTEST` (nur zur
  Build-Zeit, `doom/doomgeneric/dg_konsole.c` `DG_Speichertest`): neues
  Spiel E1M1, dann während des Spiels alle 2 s speichern, 8-mal
  hintereinander (je 25 350 Byte ins Flash-Dateisystem, mit `stat`
  geprüft), danach normal beenden – zwei Durchläufe, kein Absturz, kein
  Neustart (`docs/nachweise/flash/doom_speichern_waehrend_spiel.txt`).
  **Achtung:** Dieser Test hat die Spielstände 1–6 auf dem Board
  überschrieben (vorher nicht gesichert – Fehler meinerseits). Künftige
  Test-Haken sichern Nutzerdaten vorher oder nutzen eigene Testpfade.

## Interner RAM (22.11. abends, B2)

- **Befund:** Mit Browser und WLAN fiel der interne RAM auf 0 KB. Folgen:
  lwIP-Thread-Semaphoren (`thread_sem_init: out of memory`) → DNS und neue
  Verbindungen scheitern; newlib-Sperre bei `fopen` → `abort`; QuickJS
  `js_mutex_init` → `abort`; Flash-Lesen ohne Hilfspuffer
  (`wl_read failed 0x101`). Schon beim Desktop-Start waren nur 32 KB frei.
- **Ursache:** `CONFIG_SPIRAM_MALLOC_ALWAYSINTERNAL=16384` (Standard): jeder
  malloc-Block unter 16 KB – auch jede kleine Rust-Allokation von Kern und
  Desktop – kommt zuerst in den internen RAM, bis er voll ist.
- **Abhilfe:** Schwelle 1 KB (`sdkconfig.defaults`). Gemessen: Desktop-Start
  104 KB frei (vorher 32), beim Laden von Wikipedia mindestens 48 KB, danach
  80 KB; Desktop weiter 33 FPS. Dazu der Abrufer mit 2 festen Arbeiter-Tasks
  (Stapel im PSRAM) statt eines Tasks je Abruf.
- Doom/Quake bauen mit derselben Einstellung, sobald sie neu gebaut werden –
  dort beim nächsten Bau prüfen.

## Offen

- **O8 Veröffentlichung:** wartet auf dein OK (siehe „Fragen an dich“);
  damit auch der Abschluss von U1 (Update a→b am Board).
- **Später (v1.1, PLAN):** P5 Standby und Akku (Messgerät, Spannungsteiler),
  W2 C6-Firmware, W5 iTWT, Z2 Kamera-App (kein Kameramodul am Board).
- **Wenn Zeit bleibt:** erledigt – PDF-Betrachter (Z1), PasswordGen und
  TinyHashView (Z3); Kamera-App in v1.1.
- Bekannte Grenzen stehen unter „Abweichungen“ in PLAN.md (u. a. Web-
  Funktionen B7, Markieren am Board B8, Bildbetrachter knapp 0,85 MP).
- Startparameter von Programmen (ESP32OS_START) starten vor den
  Desktop-Diensten; ein grosses Programm dort (Browser) kann die Dienste
  verdrängen (Fehler 30) – nur Entwicklungs-Builds betroffen.
- B1-Beobachtung: Einmal scrollte die Willkommensseite zwischen zwei Fotos
  ohne erkennbare Eingabe zum Suchfeld. Seither nicht wieder beobachtet;
  die späteren Läufe (B2–B10, O1, O4) starteten den Browser aber meist
  direkt mit einer Adresse, die Willkommensseite selbst wurde selten
  geprüft – weiter beobachten.

## Übergabe 6.12. (Extremtest Guition, Teil 1 läuft, nichts committet)

- Fertig (ungetestet am Board bzw. nur Probelauf): Generator `desktop/tests/extrem.rs`
  (2-h-Ablauf Seed 20261206: 186 Szenarien, 343 Prüfpunkte, in `werkzeuge/board/extrem_*.txt`),
  `extrem_lauf.ps1`, `extrem_auswertung.py`, `update_testquelle.py`, `update_lauf.ps1`,
  Autopilot-Befehl `!knopf`, gepackter Autopilot (build.rs + kolibri inflate), RAM-Zeile `SPEICHER`
  alle 30 s, `ABSTURZ:`-Logzeile, Guition-Tabelle 2 OS-Plätze à 0x5D0000 + daten 768 KB,
  WAD bleibt bei wenig Platz auf der SD, Release-Paket mit Guition-Dateien.
- Guition: daten+NVS gesichert in `sicherung/guition_20261206/`, neue Tabelle aufgespielt.
- Probelauf x0 (9 min) – Befunde:
  1. ECHTER FEHLER: SD-Karte nach mehreren `esp_restart` (Spielwechsel) weg
     (sdmmc 0x106/0x107), Chip-Reset (rst 0x17) heilt. Neustart-Testhook
     `ESP32OS_SD_NEUSTART=n` in main.rs eingebaut, noch nicht gebaut/gelaufen.
     Ideen: SD vor Neustart aushängen (Shutdown-Handler), LDO 4 aus/ein, Host neu.
  2. Rückkehr aus Spiel: `AP_WEITER` wird nur bei `Wechsel::Starte` geschrieben, der
     Spielstart läuft aber über `haken.spiel` (main.rs „Neustart ins Spiel“) – dort ergänzen.
  3. DOOM1.WAD fehlt auf der SD (Waveshare hat sie intern): mit DATEI_EMPFANG senden
     und im Extrem-Build nach ESP32-OS/doom verschieben.
  4. Auswerter: Hänger während Fotoübertragung ignorieren; Neustarts über `rst:0x`
     zählen, geplant = „Neustart ins Spiel|Neustart dorthin|(Neustart)“.
- Offen danach: 2-h-Lauf, Teil 2 (Update-Tests), Waveshare-Gegentest, Review, Commit, Push.
