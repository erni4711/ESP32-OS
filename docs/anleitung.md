# Anleitung

[English](guide.md)

Diese Anleitung führt dich vom leeren Board bis in den Alltag. Sie beschreibt die Version **1.4**, die noch nicht erschienen ist, in den Stilen *Liquid Glass* und *Schlicht*. Was im Stil *KolibriOS* anders ist, steht [weiter unten](#der-stil-kolibrios). Version 1.3 sieht aus wie dieser Stil und hat nicht alles, was hier steht; die Neuerungen von 1.4 stehen in der [README](../README.md#new-in-14) (englisch).

[Installieren](#installieren) · [Erster Start](#erster-start) · [So findest du dich zurecht](#so-findest-du-dich-zurecht) · [Nach deinem Geschmack](#nach-deinem-geschmack) · [Programme](#programme) · [Dateien und microSD-Karte](#dateien-und-microsd-karte) · [Daten sichern](#daten-sichern) · [Sperre und Ruhezustand](#sperre-und-ruhezustand) · [Aktualisieren](#aktualisieren) · [Neu beginnen oder zurück](#neu-beginnen-oder-zurück) · [Wenn etwas nicht klappt](#wenn-etwas-nicht-klappt)

## Installieren

Du brauchst eines der zwei Boards, ein USB-**Datenkabel** (manche Kabel laden nur) und Chrome oder Edge auf einem Computer. Firefox ab Version 151 sollte auch gehen, ist aber mit ESP32-OS noch nicht ausprobiert.

| Board | Anschluss |
|---|---|
| Waveshare ESP32-P4-WIFI6-Touch-LCD-5 | der USB-C-Anschluss mit der Aufschrift *USB TO UART*; am Computer heisst er *USB-Enhanced-SERIAL CH343* oder *USB Single Serial* |
| Guition JC4880P443C_I_W | der Anschluss, der am Computer als *USB JTAG/serial debug unit* erscheint |

Vergleiche den ganzen Namen deines Boards: Andere Boards mit ESP32-P4 gehen nicht, auch wenn sie ähnlich aussehen. Der Chip muss die Revision v1.x haben. Sie lässt sich nur am angeschlossenen Board ablesen (`espflash board-info`); frage vor dem Kauf beim Händler nach.

1. Verbinde das Board mit dem Computer.
2. Öffne den [Web-Flasher](https://theunkn0wnc0de.github.io/ESP32-OS/) (englisch) und wähle dein Board. Klicke auf *Connect*, wähle den Anschluss des Boards und klicke auf *Install ESP32-OS*. Lass bei *Erase device* das Häkchen weg (es löscht alles im internen Speicher), klicke auf *Next* und dann auf *Install*. Das dauert ein paar Minuten; lass das Kabel stecken.
3. Drücke am Board **RESET**.

Die Installation ersetzt alles, was vorher auf dem Board war. Willst du die ursprüngliche Firmware vielleicht zurück, [sichere sie zuerst](#ursprüngliche-firmware-sichern).

**Eine microSD-Karte ist freiwillig.** Du brauchst sie für Doom und Quake und für Sicherungen, und sie gibt dir Platz für Musik und Fotos. Beim Guition lohnt sie sich besonders: Der interne Speicher hat dort nur 768 KB, und Einstellungen und Spielstände liegen auch darin; beim Waveshare sind es 16 MB. Die Karte muss mit **FAT32** formatiert sein. Karten ab 64 GB kommen meist mit exFAT, das kann das Gerät nicht lesen; Windows bietet FAT32 oft nur bis 32 GB an, für grössere Karten brauchst du dann ein eigenes Programm zum Formatieren.

## Erster Start

Das Gerät stellt ein paar Fragen, eine je Seite. Jede Antwort kannst du später in den *Einstellungen* ändern.

1. **Sprache:** Englisch oder Deutsch. Steckt eine Karte mit einer Sicherung, kannst du sie hier zurückholen.
2. **Aussehen:** der Stil, dazu hell, dunkel oder automatisch. Vorgewählt ist *KolibriOS*; diese Anleitung beschreibt *Liquid Glass* und *Schlicht*.
3. **Tastatur:** Schweizerdeutsch oder US.
4. **WLAN:** Tippe auf dein Netz und gib das Passwort ein. *Überspringen* geht auch. Das Gerät sieht nur Netze mit 2,4 GHz.
5. **Zeitzone:** Wähle eine Stadt in deiner Zone. Die Sommerzeit ist berücksichtigt.
6. **Datum und Uhrzeit:** Mit WLAN stellt sich die Uhr von selbst.

## So findest du dich zurecht

| Das tust du | Das geschieht |
|---|---|
| Tippen | öffnet, wählt, drückt |
| Länger halten | öffnet ein Menü, wie ein Rechtsklick; tippe daneben, um es zu schliessen |
| Wischen | rollt, oder blättert im Kalender, in Bildern und in PDF-Dateien |
| Vom linken Rand nach innen wischen | geht eine Ebene zurück |
| Von der Taskleiste nach oben wischen | zeigt alle offenen Fenster; tippe auf eines, oder wische es nach oben weg, um es zu schliessen |
| Die Titelleiste ziehen | verschiebt das Fenster |
| Das Kreuz oder den Strich oben rechts im Fenster antippen | schliesst das Fenster oder legt es in die Taskleiste |
| Doppelt auf die Titelleiste tippen | macht das Fenster so gross wie den Bildschirm oder wieder klein |
| Zwei Finger auseinander oder zusammen | vergrössert und verkleinert Bilder, PDF-Dateien und Seiten im Browser |
| Doppelt in ein Bild oder eine PDF-Datei tippen | vergrössert diese Stelle; nochmals doppelt tippen führt zurück |

**Startmenü.** Der runde Knopf unten links öffnet es. Es zeigt die wichtigsten Programme und rechts die Ordner *Spiele*, *Mehr* (darin der Ordner *Netzwerk*) und *System*. Das Feld oben sucht Programme, Einstellungen, Notizen, Termine und Dateien. Auch Wörter aus dem Alltag gehen: *Fotos* findet *Bilder*. Rechnen kann es auch: Tippe `12*7`.

**Taskleiste.** Neben dem Startknopf stehen die offenen Programme. Ein Tipp holt eines nach vorn, ein zweiter legt es weg. Halte ein Programm dort länger für ein zweites Fenster oder zum Schliessen. In der Mitte zeigt eine Pille Musik, Radio, einen laufenden Timer oder eine Übertragung; tippe darauf für die Tasten. Rechts:

- Das Tastatursymbol zeigt oder versteckt die Bildschirmtastatur; ist kein Fenster zu sehen, öffnet es die Suche.
- Ein Tipp auf WLAN oder Akku öffnet die Schnelleinstellungen: WLAN, hell oder dunkel, Sperre, Ruhezustand, Helligkeit, Lautstärke und die letzten Mitteilungen.
- Ein Tipp auf die Uhr öffnet den Kalender, oder die Mitteilungen, solange ein Punkt Neues anzeigt.
- Die Uhr länger halten macht ein Bildschirmfoto.

**Tastatur.** Sie erscheint von selbst, wenn du in ein Textfeld tippst. Halte einen Buchstaben für seine Akzente, tippe zweimal auf Umschalt für lauter Grossbuchstaben, und wische auf der Leertaste, um die Schreibmarke zu bewegen. Sätze beginnen von selbst gross; das schaltest du unter *Einstellungen → Touch & Tasten → Satzanfänge gross* aus.

**Neu starten:** *Start → System → Neustart*. Dort ist auch der *Task-Manager*, falls ein Programm hängt.

**Winzige Knöpfe** in alten Programmen triffst du leichter mit *Start → System → Touchpad ein*: Der Finger bewegt dann einen Zeiger, und ein Tipp klickt dort. Halten ist ein Rechtsklick, Tippen und gleich wieder Aufsetzen zieht, zwei Finger scrollen. *Start → System → Touchpad aus* schaltet ihn wieder aus.

## Nach deinem Geschmack

**Aussehen:** Unter *Einstellungen → Personalisieren* (im Stil *KolibriOS* heisst die Seite *Aussehen*) wählst du Stil, hell oder dunkel, Akzentfarbe, Symbole und Hintergrund. *Automatisch* ist von 19 bis 7 Uhr dunkel.

**Eigener Hintergrund:** *Einstellungen → Personalisieren → Eigenes Bild*. Oder öffne ein Bild in *Dateien*, tippe auf die drei Punkte und wähle *Als Hintergrund*.

**Desktop:** Halte eine freie Stelle länger und wähle *Desktop anordnen*. Ziehe Symbole und Widgets dorthin, wo du sie haben willst. Ein Symbol auf die Mitte eines anderen gezogen gibt einen Ordner. Ein Tipp beendet das Anordnen. Um ein Programm auf den Desktop zu legen oder von dort zu nehmen, halte es im Startmenü länger.

**Widgets:** Uhr, Wetter, Akku, Wecker, nächster Termin, Monat, Notiz, Foto sowie Musik und Radio. Du schaltest sie unter *Einstellungen → Personalisieren* ein und aus. Reicht der Platz nicht für alle, liegen einige hinter anderen: Punkte am Widget zeigen, wie viele es sind, und nach oben wischen zeigt das nächste. Den Akku gibt es nur, wenn das Board ihn messen kann, wie das Waveshare.

**Wetter für deinen Ort:** *Einstellungen → Personalisieren → Ort für das Wetter*.

## Programme

| Programm | Was es kann |
|---|---|
| Dateien | Deine Dateien auf der Karte und im internen Speicher. Ein Tipp öffnet Bilder, Musik, PDF- und Textdateien im passenden Programm. Halte eine Datei länger, um sie umzubenennen oder zu löschen. Zum Kopieren oder Verschieben wähle dort *Kopieren* oder *Ausschneiden*, öffne den anderen Ordner und tippe auf *Einfügen*. Mit *Auswählen* nimmst du mehrere Dateien. |
| Notizen | Deine Notizen speichern sich von selbst und heissen wie ihre erste Zeile. Die zuletzt bearbeitete steht oben. Halte eine Notiz länger, um sie zu löschen, oder ein Wort im Text, um es zu markieren, zu kopieren und einzufügen. |
| Uhr | Uhr, Wecker, Timer und Stoppuhr. Wähle Wochentage für den Wecker, oder keine für einmal. *Schlummern* gibt dir 10 Minuten; ist niemand da, schlummert der Wecker bis zu dreimal von selbst. Er klingelt auch im Ruhezustand. In einem Spiel, das den ganzen Bildschirm füllt, sichert das Gerät den Spielstand, kehrt zum Desktop zurück und klingelt dort (Doom und Quake brauchen dafür ihre neue Version). |
| Kalender | Tippe auf einen Tag, dann auf *+* für einen Termin. Die Erinnerung kommt zur Startzeit, 15 Minuten, eine Stunde oder einen Tag vorher, oder gar nicht. Tippe auf einen Termin, um Titel, Uhrzeit oder Erinnerung zu ändern oder ihn auf einen anderen Tag zu legen. |
| Wetter | Das Wetter jetzt und eine Vorschau auf fünf Tage. Ein Tipp auf einen Tag zeigt seine Temperaturkurve. Braucht kein Konto. |
| Musik | MP3, AAC (.aac, .m4a), WAV, Ogg und MIDI. Ziehe den Balken, um im Titel zu springen. |
| Radio | Internetradio in MP3 und AAC. Vier Sender sind eingetragen, eigene kannst du hinzufügen. |
| Nachrichten | Bis zu vier Feeds (RSS oder Atom). |
| Browser | Webseiten mit Tabs, Lesezeichen (der Stern), Verlauf und Downloads. Sehr lange Seiten werden abgeschnitten, eine Meldung sagt es dir. Sehr grosse Web-Anwendungen laden nicht. Halte ein Wort länger, um es zu kopieren; für mehr Text halte kurz und zieh dann darüber. Geht eine Seite nicht oder fehlen ihre Bilder, wähle im Menü mit den drei Punkten *Ohne JavaScript laden*. Downloads liegen in *Dateien*, interner Speicher, Ordner *Downloads*. Dateien auf eine Webseite hochladen geht nicht. |
| Malen | Zeichnen mit dem Finger; speichert als PNG. Eine noch nicht gespeicherte Zeichnung ist auch nach einem Stromausfall noch da. |
| Rechner, Umrechner | Der Rechner kopiert das Ergebnis, wenn du auf die Anzeige tippst. |
| Bilder | Alle Fotos, Zeichnungen und Bildschirmfotos (JPEG, PNG, GIF, BMP und WebP). Halte eines länger, um es als Hintergrund zu setzen oder zu löschen. |
| PDF-Betrachter | Ein Tipp auf die Seitenzahl springt zu einer Seite oder sucht einen Text: Gib statt der Zahl ein Wort ein. Nochmals *OK* zeigt die nächste Stelle. Eine Datei öffnet sich dort, wo du aufgehört hast. |
| App-Store | Entfernt und installiert Spiele und kleine Programme. Doom und Quake werden heruntergeladen; die anderen werden nur versteckt und wieder gezeigt. |
| Info | Gerät, Version und freier Speicher. *Anleitung* zeigt einen QR-Code, der diese Anleitung auf deinem Handy öffnet. |
| Task-Manager | Zeigt die laufenden Programme und wie viel Speicher sie brauchen. *Beenden* schliesst eines, das hängt; antwortet es noch, kann es vorher speichern. |

Unter *Start → Mehr* findest du auch *Umrechner*, *Passwörter* (erzeugt starke Passwörter, speichert sie nicht), *Prüfsummen*, *Konsole*, den *PDF-Betrachter* und ein paar kleine Beispiele.

Unter *Start → Mehr → Netzwerk*:

| Programm | Was es kann |
|---|---|
| WLAN-Dateien | [Kopiert Dateien](#dateien-ohne-kabel-kopieren) zwischen Gerät und PC oder Handy, im Browser. |
| Fernbedienung | Zeigt den Bildschirm in einem Browser im selben WLAN; dort bedienst du ihn mit Maus, Finger und Tastatur. Ein Rechtsklick wirkt wie Halten. Das Fenster darfst du dabei weglegen. Es geht nur ein Browser aufs Mal: Wer sich zuletzt verbindet, übernimmt. |
| WLAN-Analyse | Zeigt, welche Kanäle belegt sind, und zeichnet eine Karte des Signals in deinen Räumen. |
| Netzwerk-Tools | Verbindung, Ping, Geräte, Ports und eine Tempomessung (bis zu 60 MB Daten). |
| Wake-on-LAN | Weckt bis zu fünf Computer. |
| Meshtastic (Beta) | Nachrichten über Funk, nur mit einem LoRa-Modul SX1262 am Waveshare, für das europäische Band bei 868 MHz. Über Funk noch nicht ausprobiert. |

**Spiele.** Zahlenschieber, Minenfeld, Sudoku, Viererreihe, Schlange, Paare, Solitär und Schach laufen in einem Fenster. Pudding-Panik, Würfelwelt, Doom und Quake füllen den Bildschirm: Offene Programme speichern und schliessen vorher, und zurück zum Desktop kommst du mit dem runden Knopf mit dem Haus oben links (in Pudding-Panik mit dem letzten Eintrag im Hauptmenü, *Zum Desktop*). Doom und Quake brauchen ihre Spieldatei auf der Karte, siehe unten.

## Dateien und microSD-Karte

Du kannst die Karte jederzeit einstecken. Öffne danach *Einstellungen → Speicher*: Das Gerät sucht sie dann; sonst tippe auf *Karte suchen*. Trenne das Gerät vom Strom, bevor du die Karte herausnimmst.

Lege deine Dateien in diese Ordner. Gibt es einen noch nicht, lege ihn selbst an:

| Ordner auf der Karte | Für |
|---|---|
| `ESP32-OS/Musik`, `Musik` oder `Music` | Musik |
| `ESP32-OS/Fotos`, `Fotos`, `Bilder`, `Pictures` oder `DCIM` | Fotos, auch für das Foto-Widget und den Sperrbildschirm |
| `ESP32-OS/doom/` | `DOOM1.WAD` (Shareware 1.9) |
| `ESP32-OS/quake/` | `pak0.pak` (Shareware 1.06) |

Die zwei Spieldateien sind kostenlose Shareware von id Software, aber nicht dabei. `DOOM1.WAD` steckt im Debian-Paket `doom-wad-shareware`, `pak0.pak` im Archiv `quake106.zip`: Öffne es mit 7-Zip und darin die Datei `resource.1` nochmals gleich. Hast du den Quellcode und Python, laden `esp32/doom/wad/holen.py` und `esp32/quake/pak/holen.py` beide Dateien und prüfen sie.

Vom Gerät angelegt: `ESP32-OS/Notizen`, `ESP32-OS/Sicherung`, `Zeichnungen` und `Screenshots` (Bildschirmfotos). *Dateien* zeigt die Namen in deiner Sprache. Ohne Karte liegen Notizen, Zeichnungen, Bildschirmfotos und Musik im internen Speicher.

**Gelöschte Dateien** kommen in den Papierkorb in *Dateien*. Auf der Karte geht das nur, wenn es dort einen Ordner `ESP32-OS` gibt; sonst sind sie endgültig weg. Die Frage vor dem Löschen sagt es dir.

### Dateien ohne Kabel kopieren

1. Öffne *Start → Mehr → Netzwerk → WLAN-Dateien*.
2. Öffne auf einem PC oder Handy im selben WLAN die Adresse, die auf dem Bildschirm steht, oder scanne den QR-Code.
3. Öffne im Browser einen Ordner, lade Dateien herunter oder eigene hoch.

Steckt eine microSD-Karte, siehst du die Karte; ohne Karte deine eigenen Ordner im internen Speicher (Musik, Fotos, Dokumente, Notizen, Zeichnungen, Bildschirmfotos, Downloads). Willst du bei eingesteckter Karte einen Download holen, kopiere ihn zuerst mit *Dateien* auf die Karte.

Umbenennen und Löschen gehen erst, wenn du am Gerät *Umbenennen und Löschen erlauben* einschaltest. Schliesst du das Fenster, endet der Zugriff. Die Verbindung ist nicht verschlüsselt, benutze sie also nur im eigenen WLAN. Dasselbe gilt für die *Fernbedienung*.

## Daten sichern

*Einstellungen → Speicher → Jetzt sichern* schreibt eine Sicherung auf die microSD-Karte. Mit *Automatisch sichern* macht das Gerät es von selbst, zuerst fünf Minuten nach dem Einschalten und dann alle sechs Stunden, wenn sich etwas geändert hat. Die vorige Sicherung bleibt erhalten.

| In der Sicherung | Nicht in der Sicherung |
|---|---|
| Einstellungen, Hintergrund, Lesezeichen | WLAN-Passwörter, PIN |
| Termine, die WLAN-Karte | Cookies und Verlauf des Browsers |
| Notizen, Zeichnungen, Bildschirmfotos, Fotos, Dokumente und Musik aus dem internen Speicher | Downloads, Dateien über 4 MB, Dateien in Unterordnern, alles über 500 Dateien hinaus |
| Spielstände und die Würfelwelt | |

Andere Dateien kopierst du mit *Dateien* auf die Karte oder mit *WLAN-Dateien* auf den PC. Steckt eine Karte, landen Zeichnungen und Bildschirmfotos darauf. Downloads aus dem Browser bleiben immer im internen Speicher, Notizen auch, wenn dort schon welche liegen oder die Karte keinen Ordner `ESP32-OS` hat.

Zurückholen: *Einstellungen → Speicher → Zurückholen*, dann nochmals tippen. Das ersetzt Einstellungen, Termine und Spielstände, lässt vorhandene Notizen und Dateien stehen und startet das Gerät neu. Bei der Ersteinrichtung geht es auf der ersten Seite. Gib danach dein WLAN-Passwort neu ein.

## Sperre und Ruhezustand

Alles dazu steht unter *Einstellungen → Sperre & Energie*.

- **Sperren nach** einiger Zeit ohne Berührung, oder sofort mit *Sperren* im Startmenü. Mit **PIN festlegen** (4 bis 8 Ziffern) kannst nur du entsperren. Merke dir die PIN gut: Niemand kann sie nachsehen, und ohne sie musst du [neu installieren](#neu-beginnen-oder-zurück).
- **Dauerhaft anzeigen:** Statt dunkel zu werden, zeigt der Bildschirm schwach die Uhr oder deine Fotos. In den Ruhezustand geht das Gerät dann nicht.
- **Bildschirm aus nach** und **Ruhezustand nach** sparen Strom. Eine Berührung weckt das Gerät. Im Ruhezustand laufen die Programme weiter: Die Musik spielt, und der Wecker klingelt.

Beim Waveshare meldet sich das Gerät, wenn der Akku unter 20 % und nochmals, wenn er unter 10 % fällt.

Einen Knopf zum Ausschalten gibt es nicht. Du kannst das Gerät ausstecken; was gespeichert ist, bleibt. Schliesse vorher die Programme, wenn du gerade etwas schreibst. Nach einem Stromausfall ohne WLAN geht die Uhr nach; stelle sie unter *Einstellungen → Datum & Zeit*.

## Aktualisieren

1. Mache eine [Sicherung](#daten-sichern). Sie ist nicht nötig, aber gut zu haben.
2. Öffne *Einstellungen → Updates* (in 1.3 und im Stil KolibriOS: *Einstellungen → System*) und tippe auf *Nach Updates suchen*, dann auf den Knopf zum Installieren mit der neuen Nummer. Das Gerät braucht dafür WLAN.
3. Tippe auf *Jetzt neu starten*.

Einstellungen, Dateien, Spielstände und WLAN-Netze bleiben. Jedes Update wird geprüft, bevor es zum Einsatz kommt, und startet die neue Version nicht, kommt die vorige von selbst zurück.

Nach dem Update von 1.3: Geht die Uhr falsch, wähle deine Zeitzone unter *Einstellungen → Datum & Zeit*. Ein neues Aussehen gibt es unter *Einstellungen → Aussehen*.

Doom und Quake gehören nicht zu diesem Update. Steht im *App-Store* bei einem Spiel *Neue Version verfügbar*, tippe dort auf *Update*. (Im Stil *KolibriOS* und bis Version 1.3: zweimal *Entfernen*, dann *Installieren*.) Deine Spielstände bleiben.

Du kannst auch mit dem [Web-Flasher](https://theunkn0wnc0de.github.io/ESP32-OS/) aktualisieren. Lass *Erase device* ohne Häkchen: Mit Häkchen wird alles im internen Speicher gelöscht. Ein Guition mit Version 1.0.x muss einmal so aktualisiert werden und verliert dabei dieses eine Mal seine Einstellungen.

## Neu beginnen oder zurück

**Alles von dir löschen,** zum Beispiel bevor du das Gerät weitergibst: *Einstellungen → Updates → Gerät zurücksetzen*. Das löscht Einstellungen, Notizen, Termine, Bilder, Spielstände, WLAN-Passwörter und die PIN. Spieldateien von Doom und Quake im internen Speicher bleiben. Die microSD-Karte bleibt, wie sie ist; nimm sie also heraus. Ist eine PIN gesetzt, fragt das Gerät zuerst danach.

**Neu installieren:** Benutze den Web-Flasher und setze das Häkchen bei *Erase device*. Das ist auch der Weg, wenn du die PIN vergessen hast.

### Ursprüngliche Firmware sichern

Das geht nur *vor* der ersten Installation, mit dem Programm espflash. Lade bei den [Releases von espflash](https://github.com/esp-rs/espflash/releases) die Datei für dein System, entpacke sie und öffne in diesem Ordner ein Terminal (in der PowerShell tippst du `.\espflash` statt `espflash`). Es liest den ganzen Speicher und braucht einige Minuten:

```powershell
espflash read-flash --baud 921600 0 0x2000000 original.bin   # Waveshare (32 MB)
espflash read-flash --baud 921600 0 0x1000000 original.bin   # Guition (16 MB)
```

Zurückschreiben: `espflash write-bin --baud 921600 0 original.bin`. (Mit der Dokumentation von espflash 4.7 verglichen, noch auf keinem Board ausprobiert.) Hast du keine Kopie, nimm die Demo-Firmware des Herstellers. Behalte die Datei für dich: War ein WLAN gespeichert, steht sein Passwort darin.

### Zurück zu einer älteren Version

Lade die Dateien dieser Version bei den [Releases](https://github.com/TheUnkn0wnC0DE/ESP32-OS/releases) herunter und schreibe sie mit espflash. Die Befehle stehen in der [README](../README.md#without-a-browser-espflash); **die zwei Boards haben verschiedene Adressen.** Sie gelten ab Version 1.1, für ältere stehen sie in deren Release-Notizen. Dabei können Einstellungen verloren gehen, [sichere sie also zuerst](#daten-sichern). Version 1.3 kann eine Sicherung aus 1.4 nicht lesen. Bewahre darum vor dem Update von 1.3 eine Kopie des Ordners `ESP32-OS/Sicherung` auf dem PC auf, und kopiere Notizen und Dateien selbst auf die Karte.

## Wenn etwas nicht klappt

| Was du siehst | Was hilft |
|---|---|
| **Der Computer findet das Board nicht** | Nimm ein anderes USB-Kabel, eines für Daten, und den Anschluss, der [oben](#installieren) steht. Schliesse andere Programme, die den Anschluss benutzen. Halte dann **BOOT**, drücke **RESET**, lass **BOOT** los und versuche es nochmals. Zeigt der Geräte-Manager von Windows das Waveshare mit einem Warnzeichen, fehlt der Treiber: Er heisst CH343 und kommt von WCH, dem Hersteller des USB-Chips. Unter Linux braucht dein Benutzer Zugriff auf serielle Anschlüsse (oft die Gruppe `dialout`). |
| **Die Installation brach mittendrin ab** | Beginne sie nochmals. Über USB lässt sich das Board immer wieder beschreiben. |
| **Nach der Installation bleibt der Bildschirm dunkel** | Drücke einmal **RESET**. Bleibt er dunkel, war wahrscheinlich das andere Board gewählt: Wähle das richtige und installiere nochmals. Hilft das nicht, hat dein Board vielleicht die Chip-Revision v3.x, für die es keine fertigen Dateien gibt; `espflash board-info` zeigt sie an. |
| **Das Bild steht auf dem Kopf** | *Einstellungen → Anzeige → Um 180° drehen*. |
| **Der Bildschirm ist im Betrieb dunkel** | Berühre ihn: Er ist aus oder im Ruhezustand. Geschieht nichts, drücke **RESET**. |
| **Mein WLAN steht nicht in der Liste** | Das Gerät sieht nur 2,4 GHz. Schalte im Router 2,4 GHz ein. Für ein verstecktes Netz tippe auf *Anderes Netz…*. |
| **Das WLAN verbindet nicht** | Tippe nochmals auf das Netz und gib das Passwort neu ein; *Zeigen* macht es sichtbar. Netze, die einen Benutzernamen verlangen (Firmen, Hochschulen), und die alten Verschlüsselungen WEP und WPA gehen nicht. |
| **Das WLAN-Symbol fehlt** | Der WLAN-Chip braucht nach dem Einschalten ein paar Sekunden. Kommt es nicht, starte das Gerät neu. |
| **Die microSD-Karte wird nicht gefunden** | Sie muss FAT32 haben. Dann *Einstellungen → Speicher → Karte suchen*. Bis Version 1.3: Karte einstecken und das Gerät neu starten. |
| **«SD-Karte antwortet nicht»** | Die Karte wurde im Betrieb herausgenommen. Stecke sie ein und starte das Gerät neu. |
| **Die Uhr geht falsch** | Prüfe *Einstellungen → Datum & Zeit*: *Aus dem Internet stellen* ein, die richtige Zeitzone, und WLAN verbunden. |
| **Kein Ton** | Stelle in den Schnelleinstellungen oder unter *Einstellungen → Ton* lauter. Nur Wecker und Timer klingeln auch bei 0. |
| **«Speicher fast voll»** | Leere den Papierkorb und verschiebe Dateien auf die Karte. Auch Einstellungen und Notizen brauchen diesen Platz. |
| **Ein Programm startet nicht** | Der Arbeitsspeicher ist knapp: Schliesse das Programm, das die Meldung nennt. Hilft das nicht, starte das Gerät neu. |
| **Doom oder Quake verlangt eine Datei** | Kopiere die Spieldatei in den [richtigen Ordner](#dateien-und-microsd-karte) auf der Karte. |
| **Ein Programm wurde einfach beendet** | Öffne es wieder. Der Grund steht in der Datei `SETTINGS/CRASH.TXT` im internen Speicher (öffne sie mit *Dateien*). Darin stehen Version, Programm und technische Angaben. Hänge sie an, wenn du den Fehler meldest, das hilft uns. |
| **Ein Update klappt nicht** | Prüfe das WLAN und versuche es nochmals. Deine jetzige Version läuft weiter. |
| **Ich habe die PIN vergessen** | Daran führt kein Weg vorbei. [Installiere neu](#neu-beginnen-oder-zurück) mit dem Häkchen bei *Erase device* und hole deine Sicherung bei der Ersteinrichtung zurück. |

Etwas anderes? Frag in den [Discussions](https://github.com/TheUnkn0wnC0DE/ESP32-OS/discussions) oder [melde einen Fehler](https://github.com/TheUnkn0wnC0DE/ESP32-OS/issues), auf Deutsch oder Englisch.

## Der Stil KolibriOS

*KolibriOS* behält das Aussehen und die Menüs von Version 1.3. Wenn du von 1.3 aktualisierst, bleibt er eingestellt. Wechseln kannst du unter *Einstellungen → Aussehen*.

| | Im Stil KolibriOS |
|---|---|
| Startmenü | *Mehr* heisst *Mehr Programme...*, *Touchpad ein* heisst *Touchpad-Modus ein*; zum Suchen tippe auf *Suchen...* |
| Malen, Bilder, Nachrichten und App-Store | unter *Mehr Programme...* |
| Radio | unter *Mehr Programme... → Netzwerk...* |
| *Einstellungen → Personalisieren* | *Einstellungen → Aussehen* |
| Einstellungen der Tastatur | *Einstellungen → Touch* |
| Updates und *Gerät zurücksetzen* | *Einstellungen → System* |
| Sperre, Ruhezustand und PIN | *Einstellungen → Energie* |
| Dunkles Design und Widgets | *Einstellungen → Anzeige* |
| Ort für das Wetter | *Einstellungen → Wetter-Ort* |
| Karte nicht gefunden | *Einstellungen → Speicher* nach dem Einstecken nochmals öffnen |
| Tipp auf das WLAN-Symbol | öffnet die WLAN-Einstellungen; Schnelleinstellungen und eine Liste der Mitteilungen gibt es nicht |
| Neustart | *Start → System...*, ohne vorher zu fragen |
| Tipp auf ein Programm, das schon offen ist | öffnet ein zweites Fenster |

Nur die beiden anderen Stile haben:

- **Desktop und Taskleiste:** vom linken Rand zurückwischen, die Übersicht der offenen Fenster, die Pille in der Taskleiste, das Menü eines Programms in der Taskleiste, Ordner auf dem Desktop, Programme aus dem Startmenü auf den Desktop legen und die Widgets für Termin, Monat, Notiz, Foto und Musik
- **Suche und Tastatur:** Treffer aus Dateien, Notizen und Terminen, die Suche hinter dem Tastatursymbol, Akzente durch Halten eines Buchstabens und grosse Satzanfänge
- **Dateien und Bilder:** kleine Vorschaubilder, *Auswählen*, Ordnernamen in deiner Sprache, die Fotogalerie und *Als Hintergrund*
- **Notizen:** Sie speichern sich selbst (im Stil *KolibriOS* tippst du auf *Speichern*), und die zuletzt bearbeitete steht oben
- **Wetter und Info:** die Temperaturkurve eines Tages und den QR-Code
- **Wecker und Sperrbildschirm:** Wochentage und die Wahl der Wecktöne und Uhren. Um einen anderen Weckton zu wählen, wechselst du kurz in einen der beiden Stile; er bleibt, wenn du zurückwechselst.
