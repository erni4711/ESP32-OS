# Native Auflösung und volle Bildrate (H1–H6)

Entwurf und Messwerte zum Ziel „Höchstleistung“ (PLAN.md). Messprogramm:
`esp32/firmware/src/bin/panelmess.rs` und `komponenten/esp32os/panelmess.c`
(`bauen_flashen.ps1 -Bin panelmess -Board …`), Protokolle in
`docs/nachweise/h1/`.

## Displays

| | Waveshare 5" | Guition 4,3" |
|---|---|---|
| Panel | HX8394, 720 × 1280 | ST7701S, 480 × 800 |
| Quelle | Waveshares Eintrag im Linux-Kernel (`waveshare,5.0-dsi-touch-a`, panel-himax-hx8394.c, dieselbe Startfolge): 70 MHz, 800 × 1324 Takte = 66,1 Hz | Datenblatt ST7701S V1.4: 60 Hz üblich, höchstens 550 Mbit/s je Leitung bei zwei Leitungen |
| bisher | 55,0 Hz („30HZ_DPI_CONFIG“ des Herstellers) | 60,46 Hz, aber 750 Mbit/s je Leitung |
| jetzt, gemessen über 300 Bildwechsel | **66,060 Hz**, Abstand 15 133–15 143 µs | **60,463 Hz**, Abstand 16 534–16 544 µs, 550 Mbit/s |
| Fehlerzähler des Panels (Register 05) | 0 | 0 |

Den Takt für das Waveshare liefert 480 MHz / 7 = 68,57 MHz
(`dsi_takt.c`); mit 784 statt 800 Takten je Zeile bleiben Zeilenzeit und
Bildrate dieselben. Die APLL geht nicht: Sie rastet ein, der DSI-Teil des
ESP32-P4 rev 1.3 bekommt von ihr aber keinen Takt, die Anzeige steht.

Nur in Pudding PANIK läuft das Waveshare mit 55,0 Hz (`DPI_SPIEL`:
480 MHz / 8 = 60 MHz, 824 Takte je Zeile), siehe „Spiele“.

## Was der Speicher hergibt

Ein volles Bild (RGB565, native Auflösung) bei laufender Anzeige:

| | Waveshare | Guition |
|---|---|---|
| Zeit bis zum nächsten Bild | 15,1 ms | 16,5 ms |
| CPU liest | 11,7 ms | 3,6 ms |
| CPU kopiert PSRAM → PSRAM | 28,3 ms | 9,5 ms |
| CPU dreht PSRAM → PSRAM (8 × 8, PIE) | 41,2 ms | 9,0 ms |
| 2D-DMA PSRAM → PSRAM | 13,9 ms | 4,6 ms |
| 2D-DMA PSRAM → intern, Kacheln 128 × 64 | 13,9 ms | 4,3 ms |
| 2D-DMA intern → PSRAM, Kacheln 128 × 64 | 8,1 ms | 2,6 ms |
| CPU dreht intern → intern | 1,4 ms | 0,6 ms |
| PPA dreht/skaliert 1:1 | 44,8 ms | 14,8 ms |

Nachgemessen am 24.12. nachts (Waveshare, `panelmess` Teile 3 bis 5):

- Jeder Auftrag der 2D-DMA kostet rund 37 µs, die reine Übertragung nur
  10 ms (holen) und 4,5 ms (bringen) je ganzem Bild. Längere Stösse der
  Anzeige-DMA (128 bis 2040 Byte) und die zweite DMA (DW-GDMA) bringen
  nichts, zwei Kerne holen über den Cache auch nicht schneller.
- Holen und Bringen als zwei Ketten, die nie abreissen, samt Drehen auf
  einem Kern: **64 × 128 Punkte 13,7 ms, 128 × 128 Punkte 12,95 ms** je
  ganzem Bild (Kacheln nacheinander: 22 ms; Bildabstand 15,1 ms). Damit
  gehen auch volle Bilder mit 66 Hz.
- Cache zurückschreiben (die DMA liest den PSRAM): ganz voll 0,8 ms,
  sauber 10 µs.

Zwei Kerne bringen nichts (der Speicherbus ist die Grenze), Vorausladen des
L2 bringt 13–20 %. Folgen:

- **Guition:** Kachel per 2D-DMA holen, intern drehen, per 2D-DMA ablegen:
  rund 7 ms für ein volles Bild (heute 26 ms), die CPU ist dabei fast frei.
- **Waveshare:** derselbe Weg braucht Kachel für Kachel rund 22 ms, mehr als
  ein Bildabstand; erst als Kette (oben) reicht es. Früher gedacht: Volle
  Bilder mit 66 Hz gehen nur, wenn die Fensterpuffer schon in der
  Lage des Panels stehen (nur noch kopieren), Scrollen im Ringpuffer nur
  neue Zeilen schreibt und der Compositor direkt in Kacheln zeichnet statt
  in einen zweiten vollen Puffer.
- **Farbtiefe:** RGB888 kostete die Anzeige die Hälfte mehr Bandbreite
  (Waveshare 182 statt 122 MB/s) und verdoppelte die Arbeit der CPU. Es
  bleibt bei RGB565; Verläufe werden mit einem festen Muster gerastert,
  damit keine Farbstufen sichtbar sind.

## Entwurf: logische Koordinaten, Zeichnen in Gerätepunkten

Programme, Berührung, Systemfunktionen und Autopilot rechnen weiter in
logischen Punkten; der Kern zeichnet in Gerätepunkten. Massstab 1 bleibt
Bit für Bit wie heute, die vorhandenen Erwartungsbilder sind damit der
Beweis, dass nichts kaputtgeht.

- `kern/src/grafik.rs`: `Puffer` bekommt ein Mass in Vierteln (4 = 1,
  5 = 1,25, 8 = 2), Breite und Höhe in Gerätepunkten, dazu die logische
  Grösse. `Zeichner` behält Ursprung und Beschnitt logisch und rechnet in
  allen Primitiven um; Kante eines Rechtecks: abgerundet(x · Mass).
  `Zeichner::geraet(…)` für Programme, die selbst Punkte setzen.
- **Guition:** logisch 640 × 384 bei genau 5/4 → 800 × 480, ohne die
  heutigen Streifen am Rand. **Waveshare:** 640 × 360 bei genau 2.
- Schrift und Symbole: in Gerätegrösse gerastert (Umrisse auf dem Gerät mit
  Zwischenspeicher der Zeichen, sonst Masken je Board). Stil „KolibriOS“
  bleibt Pixelkunst, wie vom Nutzer gewünscht.
- Glas (`glas.rs`): Radius und Raster im Massstab; Kulisse einmal gemeinsam.
- Ausgabe: Compositor zeichnet Kacheln statt eines zweiten vollen Bildes;
  Fertigstellung meldet das Bild sofort, statt auf den nächsten Durchgang
  zu warten; nur geänderte Zeilen abgleichen; nie PPA und CPU im selben Bild.
- Berührung: unmittelbar vor dem Zusammensetzen lesen, Schleife wird vom
  Ereignis geweckt statt alle 4 ms.
- Speicher (Waveshare): ein volles Bild sind 1,84 MB. Verworfen wird
  zuerst das Bild des Startmenüs, dann Glasplatten, dann das Fenster des
  Desktops, dann das Übergangsbild.

„Ausgelassenes Bild“ (H2): Bildwechsel des Displays zwischen zwei
geänderten Bildern minus die, in denen nichts zu tun war. Dazu ein zweiter
Zähler für Bewegung (Finger zieht oder Schwung läuft) ohne neues Bild.

## Stufen

1. Ausgabe über 2D-DMA-Kacheln, Schleife und Berührung ohne Wartezeit.
2. Massstab in `Puffer`, `Zeichner`, Schrift und Glas (nur PC, Tests).
3. Guition nativ (5/4). 4. Waveshare nativ (2). 5. Ringpuffer beim Scrollen.
6. Programme mit eigenen Punkten über `geraet()`. 7. Übergänge.
8. Dauerlauf und Tabelle vorher/nachher.

## Eigener Weg zur 2D-DMA (`komponenten/esp32os/strang.c`)

Gemessen mit der Sonde in `panelmess` (Guition, zehn Varianten):

| je Auftrag | |
|---|---|
| Treiber der ESP-IDF, zwei Kanäle | 29,7 µs |
| eigener Strang: Deskriptor anhängen | **2,2 µs** |
| Strang beenden (einmal je Bild) | 13,8 µs |
| Cache für 16 KB hinaus / verwerfen | 6,3 / 5,3 µs |

- Eine Kette wächst im Betrieb: `next` setzen, dann `rx_restart` und
  `tx_restart`; `next` allein bemerkt die DMA nicht. Fertig ist ein Auftrag,
  wenn das Besitzbit des Empfangsdeskriptors (Wort 0, Bit 31) fällt – genau
  mit dem letzten Punkt.
- Deskriptoren nur per `memcpy` schreiben: Ein Bitfeld-`struct` über einen
  `uint32_t *` zu lesen, verletzt die Aliasregeln; GCC liess die
  Schreibzugriffe weg, die DMA meldete einen Fehler beim ersten Auftrag.
- Ist kein Kanalpaar frei, geht das Bild über den Treiber der ESP-IDF.

## Kacheln passend zum Speicher geschnitten (Waveshare)

Das PSRAM liefert 128 Byte am Stück, eine Kachel ist genau so breit (64
Punkte). Steht das Bild eines Fensters an einer krummen Stelle, weil man es
gerade zieht, kostet jede Zeile zwei Zugriffe statt einen. Ganzes Bild, zwei
Kerne, `panelmess` am Waveshare (ms):

| Kachel | ein Paar holt, eins bringt | reihum auf beide Paare | krumm, reihum |
|---|---|---|---|
| **64 × 128** | 14,7 | **12,3** | 16,4–17,0 |
| 128 × 64 | 14,8 | 13,7 | 15,4–15,7 |
| 128 × 128 | 20,2 | 13,8 | 14,4–19,1 |
| 256 × 32 | 15,8 | 16,2 | 16,8–17,2 |
| 256 × 64 | 16,9 | 13,9 | 14,3–19,4 |

- `Welt::schneiden` legt die Kacheln darum nicht mehr in ein festes Raster:
  Ein Streifen beginnt im Bild des Fensters immer an einer geraden Stelle. Im
  Bildspeicher ist das gleichgültig, dort liegt die Kachel quer.
- Geschnitten wird auch an den Fensterkanten: Dann kommt der Grund beider
  Seiten aus nur einem Bild.
- Holen und Bringen laufen reihum über beide Kanalpaare.

**Im Leerlauf** kopiert die Ausgabe nach, was in den beiden anderen
Bildspeichern veraltet ist (`Kachelschirm::nachziehen`, je Durchgang rund
2 ms, die CPU ist dabei frei). Sonst holte schon ein Tipp nach einem grossen
Neuzeichnen das ganze Bild nach.

## Platz im Abbild

- `[T]::sort_by` der Standardbibliothek steckte 31-mal im Abbild, zusammen
  175 KB, und legt 4 KB auf den Stapel. `kern::ordnen` sortiert gleich stabil:
  Die Reihenfolge rechnet eine Funktion für alle, je Art Eintrag bleibt nur das
  Umstellen.
- **Nicht** `optimize_for_size` für die Standardbibliothek einschalten: Dann
  legt auch das Sortieren zweier Einträge 4 KB auf den Stapel. Der WLAN-Faden
  (8 KB) lief über, das Board startete neu.

## Übergänge ohne zweites volles Bild

- Fenster bis 460 000 Gerätepunkte blenden als Ganzes (Achtelstufen ab
  100 000 logischen Punkten).
- Grössere Fenster (nur Waveshare) öffnet eine **weiche Kante**, die in
  180 bis 240 ms über die Fläche läuft (`kern/src/blende.rs`): gemischt wird
  nur in ihrem Band (1/4 der Länge), davor und dahinter steht fertiges Bild.
  (Mit 110 ms umfassten die drei Bildspeicher zusammen fast das ganze Fenster.)
  Eine
  volle Überblendung läse zwei Bilder und schriebe eins, rund 17 ms bei
  15,1 ms Bildabstand; geändert wird jetzt je Bild nur der Streifen, über
  den die Kante läuft.

## Was sonst Zeit oder Bilder kostete

- **Fenster anlegen** sperrte die Fensterwelt bis 15 ms (Waveshare: 1,6 MB
  füllen). Das Bild entsteht jetzt ohne Sperre, nur das Eintragen sperrt.
- **Schatten**: Kacheln neben den Ecken und ganz unter dem Fenster kosten
  nichts mehr; die geraden Kanten gelten als eine Achtergruppe je Zeile und
  Musterzeile.
- **Vektorbefehle (PIE)**: Die Sicherung der ESP-IDF beim Unterbrechen
  bewahrt `q3` nicht und vertauscht zwei Sonderregister. Darum Stücke von
  höchstens 64 Gruppen mit gesperrten Unterbrechungen, `SAR` jedes Mal selbst
  setzen, nie `q3`. Register nur mit `asm("aN")` binden, nachdem
  gesperrt ist.
- **Speicher der Programme** (`prozess::start_reserve`): Ein Programm mit
  grossem Heap liess für sein eigenes Fenster keinen Platz (Bildbetrachter,
  8 MB). Es bekommt jetzt so viel weniger, dass ein volles Fenster passt.

## Rollen im Kern (`kern/src/rollflaeche.rs`)

Ein Programm meldet seine Liste an; der Kern hält ihren Inhalt in einem Ring
mit Reserve und lässt das Programm nur die Streifen malen, die neu ins Bild
kommen. Finger, Schwung und Abbremsen rechnet der Kern vor jedem Bild.

- Zuerst legte die CPU Glasgrund und Inhalt Punkt für Punkt übereinander:
  33 ms je Bild am Waveshare. Jetzt liegen beide als fertige Bilder im
  Speicher (`Feld`, Zeilen auf 128 Byte ausgerichtet), die DMA holt sie
  wie jedes andere Fenster, und die CPU legt nur den Inhalt über den Grund
  (Vektorbefehl, 8 Punkte auf einmal). Leere Teile kosten nichts.
- Der Ring ist hinter seinem Ende noch einmal gespiegelt: Jede Kachel ist
  ein zusammenhängendes Stück, nie zwei.

## Zwei Bilder in einer Kachel (Waveshare)

- Für das zweite Bild (Fenster erscheint, rollt, verschwindet) reicht der
  interne Speicher am Waveshare nicht. Stücke, die zwei Bilder brauchen, sind
  dort halb so hoch: Das eine liegt in der oberen, das andere in der
  unteren Hälfte derselben Kachel (`Kachelschirm::halbieren`).
- **Gerade Fensterkanten** (`Schleier::Direkt`): Fenster und Untergrund kommen
  nebeneinander gleich an ihre Stelle, ohne Umweg und ohne Mischen.
- **Schatten**: zwischen den Ecken eine Maske je Zeile, als Vektorbefehl.
- Ein Bild kostet am Waveshare rund 70 µs je Stück zusätzlich zur Fläche:
  ganzes Bild in 159 Stücken 15,4 ms, in 181 Stücken 17,0 ms. Beim Ziehen
  waren die Streifen am oberen und unteren Fensterrand unnötig halbiert (Luft um
  breite Fenster, Rundungsreserve im glatten Massstab 2, Widgets darunter).
  Jetzt 143 statt 178 Stücke (`desktop/tests/ziehen_stuecke.rs`): Was unter
  dem Fenster liegt, zeichnet nur noch daneben.
- Auch Übergänge holen das zweite Bild am Fensterrand mit der DMA; nur Teile
  unter 512 Punkten liest die CPU selbst.

## Nichts Grosses mit gesperrter Fensterwelt

- Nach einem Tipp blendet nur über, was sich geändert hat. Das alte Bild
  kopieren und beide vergleichen kostet bei grossen Fenstern je 15 bis 25 ms;
  beides macht jetzt das Programm vor und nach dem Malen, ohne die Welt zu
  sperren (vorher stand die Bildausgabe so lange).
- Zieht der Finger ein Fenster, während sein Programm neu malen will, wartet
  das Programm bis zum Loslassen. Vorher blieb das Fenster unter dem Finger
  stehen (Nachrichten: 12 Bildwechsel).
- Jedes Bild, das zu spät kommt, steht im Messlauf mit seinen Kosten im
  Protokoll (`LANGSAM …`).

## Melden, was sich wirklich ändert

Drei Bildspeicher wechseln sich ab: Was einmal als geändert gemeldet ist,
zeichnet die Ausgabe dreimal. Ein ganzes Fenster zu viel zu melden kostet
darum drei volle Bilder.

- Schliesst oder minimiert ein Fenster, steht sein altes Bild zuerst genau
  dort, wo das Fenster war. Zu zeichnen ist dann nur der Schattenring und
  danach der Streifen, über den die Kante läuft
  (`desktop/tests/schliessen_stuecke.rs`: höchstens drei Viertel des
  Fensters je Bild statt des ganzen).
- Wechselt der Fokus, ändern sich nur Rahmen und Schatten; der Inhalt nicht.
- Zeichnet ein Programm nach einem Tipp seine Seite neu, steht davor das alte
  Bild. Gemeldet werden nur die runden Ecken.
- Die Deckung einer seitlichen Kante gilt je Gruppe von 8 Punkten des
  Bildschirms, nicht der Kachel. Vorher rechneten Nachbarkacheln mit
  verschobenen Gruppen: Beim Seitenwechsel blieben 4 Punkte breite Streifen.
- `desktop/tests/kacheln.rs` vergleicht nach jedem Bild, was aus Kacheln
  zusammengesetzt wurde, mit dem ganzen Bild am Stück, auch beim
  Schliessen, Minimieren, Wiederherstellen und beim Fokuswechsel.

## Spiele (K365, K366)

Text zeichnen die Spiele in den Punkten des Displays, die 3D-Szene in
640 × 360 (Waveshare) oder 640 × 384 Punkten (Guition). Vergrössern und
Drehen übernimmt der PPA, in Aufträgen von 32 Zeilen, sobald sie fertig sind.

Wo die Zeit am Waveshare blieb (Zeitstrahl je Streifen, Auftrag und
Textfenster): Der PPA ist nach 13 bis 14 ms durch, die CPU zeichnete aber bis
21 ms Text und Knöpfe in den PSRAM. Zwei Drittel davon waren Knöpfe, Ringe und
Balken. Was geholfen hat:

* Text entsteht, während der PPA noch weiter unten arbeitet. Dafür darf der
  Treiber nicht mehr ganze Fensterzeilen aus dem Cache werfen (`bild_cache.c`).
* Über 600.000 Punkten gehören Knöpfe, Ringe und Kästen zur Szene, nur die
  Schrift bleibt scharf (`nativ::GROSS`). Kleine Displays behalten alles scharf.
* Grosse Buchstaben kosteten beim ersten Auftauchen je 15 bis 20 ms. Ein Faden
  mit niedrigstem Vorrang malt sie vorab (`nativ::vorzeichnen`).
* Würfelwelt baut je Bild höchstens einen Abschnitt neu.

Pudding PANIK schafft damit jedes Bild in 15 bis 18 ms. Das passt nicht
sicher in 15,1 ms (66 Hz), aber in 18,2 ms. Darum läuft das Display dort mit
55 Hz und zeigt bei jedem Wechsel ein neues Bild, statt mit 66 Hz jedes
zweite. Bei 57,8 Hz fiel es in vollen Szenen noch auf die halbe Rate.
Schneller geht es nicht: Allein der PPA braucht 13 bis 14 ms.

Fällt die nächste Stufe nur in der Bildrate ab (gleiche Szene, gleiche Sicht),
wartet die Taktwahl länger, bevor sie herunterschaltet: Eine einzelne volle
Stelle halbierte sonst für 5 s die Bildrate. Hinunter geht es erst, wenn
einige Sekunden lang jedes zehnte Bild ausfällt oder die Arbeit 1,2-mal zu
lang ist (`taktwahl::ZU_VIEL_TAKT`, `ZU_LANG_TAKT`).

Doom (320 × 240) brauchte am Waveshare 17,2 ms je Bild und zeigte darum nur
jedes zweite von 66. Drei Dinge brachten es auf 12 bis 13 ms:

* Doom zeichnet Wände Spalte um Spalte, fast jeder Punkt liegt in einer anderen
  Cachezeile. Sein Bild steht jetzt im internen RAM, geholt vor den
  Bildstreifen, und wird nicht mehr umkopiert (`doom_board::bild_platz`).
* Das Umrechnen der Palette hat für die gleiche Breite einen kurzen Weg
  (`zeile_gleich`): 22 statt 49 Takte je Punkt. Das hilft auch Quake.
* Kern 1, der fast alle Streifen ausgibt, bekommt dafür beide Puffer intern.

| Doom am Waveshare | Bilder je Sekunde | ausgelassen |
|---|---|---|
| vorher, 66 Hz | 33 | 0 |
| 55 Hz, ohne diese drei | 55 | 37 von 3000 |
| 66 Hz, mit allen dreien | 66 | 15 von 3626 |
| **55 Hz, mit allen dreien (Mittel 12,3 ms, längstes 19,5 ms)** | 55 | 0 von 3028 |

Jeder der 35 Spielschritte je Sekunde kostet rund 5 ms mehr als ein
Zwischenbild. Fallen zwei auf aufeinanderfolgende Bilder, reicht bei 66 Hz der
Vorsprung manchmal nicht. Darum läuft auch Doom mit 55 Hz. Quake rechnet 18 ms
je Bild und zeigt jedes zweite von 66, ohne Ausfall.

Ein eigenes Programm für Videos gibt es nicht, und der Browser spielt keine ab
(PLAN K264, K268). Bewegte Bilder sind GIF-Animationen (K358) und die Spiele.
