# Bekannte Schwächen und was daraus wurde

Stand 28.12.2026, Entwicklungsstand von 1.4. Die Nummern mit K stehen mit Ursache, Behebung und Nachweis in [PLAN.md](PLAN.md). Rund 170 ältere Schwächen waren schon am 26.12. behoben; hier stehen die, die danach noch offen waren.

## Behoben

| Schwäche | Heute | Nachweis |
|---|---|---|
| Beim Rollen sah man, wie Zeilen nachladen | Ein Vorrat rund um den sichtbaren Teil ist fertig, bevor man rollt | K302: Bilder mit leeren Zeilen in den Einstellungen 140 von 174, jetzt 0 |
| 20min.ch schloss den Browser, einmal das ganze Gerät | Voller Speicher beendet höchstens den Browser, zehn Fehler dabei behoben | K303: Wechsel zwischen zwei schweren Seiten ohne Absturz |
| Widgets fehlten nach dem Schliessen zwei Sekunden | Der Desktop bleibt stehen, bis der neue fertig ist | K304, Fotos |
| Jeder Start des Browsers liess etwas Speicher liegen | Beide Ursachen behoben | K309, Stresstest |
| Ein Programm endete mit „Speicher voll“, wenn gerade ein anderes schloss | Sein Fenster wartet kurz auf den frei werdenden Speicher | K311, K316, Stresstest |
| Nach vielen verschiedenen Fensterschatten blieb das Gerät bis zum Neustart langsamer | Selten gebrauchte Schatten machen Platz | K312, Stresstest |
| Konsole: keine Umlaute | Gehen beim Tippen und in Dateinamen | K313 |
| Konsole: `echo` konnte sie beenden | Behoben; alle Befehle einmal am Gerät eingetippt, auch mit falschen Angaben | K315 |
| Einstellungen: Tipp gleich nach einem Wisch traf manchmal die falsche Zeile | Der Wisch gilt dort, wo er war, nicht wo der Finger jetzt ist | K317 |
| Grosse Webseiten: „JavaScript-Speicher voll“, doppeltes Laden | Skripte brauchen weniger Speicher; was trotzdem zu gross ist, lädt beim nächsten Mal gleich ohne Skripte | K258 |
| Rotes Kästchen statt eines fehlenden Bilds, falsche Farben, Texte übereinander, zu breite Seiten | An über 100 echten Seiten verglichen und behoben | K135, K209, K258 bis K267 |
| Web-Apps ohne Adresswechsel und eigene Anfragen | Gehen | K172 |
| Seiten mit Anmeldung (Router) | Fragen nach Name und Passwort | K283 |
| Laden liess sich bis zu 20 s nicht abbrechen | Bricht sofort ab, auch beim Verbinden | `netsurf/c/transport_esp.c` |
| Text im Browser markieren | Halten und ziehen, ein Wort nur halten; am Gerät geprüft | K310 |
| Chinesisch und Arabisch als Kästchen mit Ziffern | Ruhiges leeres Kästchen; für die Schriften selbst fehlt der Platz | K176 |
| Radio: viele Sender spielten nicht | Sender mit HLS gehen | K281 |
| PDF: keine Suche | Ein Wort statt der Seitenzahl sucht | K282 |
| Würfelwelt mit 20 bis 30 Bildern und wechselnder Schärfe | 30 Bilder je Sekunde bei 640 × 384 am Guition | K158 |
| Pudding PANIK mit 30 Bildern | 60 Bilder je Sekunde am Guition | K158 |
| Konsole: kein Zurückblättern | Wischen zeigt bis zu 300 Zeilen | K210 |
| „Gerät zurücksetzen“ fehlte im Stil KolibriOS | Ist da | K61 |
| Images zu gross | Schriften und Bilder besser gepackt | K239 |

## Beleg am Gerät (Endstand, 28.12.2026)

| | Waveshare | Guition |
|---|---|---|
| 30 Minuten Stresstest, beide zugleich | bestanden, 0 Abstürze, 0 KB Verlust | bestanden, 0 Abstürze, 0 KB Verlust |
| Ausgelassene Bilder darin | 336 von 47.458 | 1 von 37.748 |
| Gewöhnliche Bedienung, rund 150 Bewegungen: ausgelassen (24.12. → heute) | 2676 → 7 | 1299 → 0 |
| Rollen durch Einstellungen, Dateien, App-Store | 0 von 1057 | 0 von 985 |
| Vom Einschalten zum Desktop | 2,6 s | 2,1 s |

Messwerte: [Waveshare](../nachweise/h3/waveshare_vergleich.md), [Guition](../nachweise/h3/guition_vergleich.md), Stresstest [Waveshare](../nachweise/v14/stress_waveshare.txt), [Guition](../nachweise/v14/stress_guition.txt). Fotos vom Bildschirm: [Waveshare](../nachweise/v14/bilder_waveshare.jpg), [Guition](../nachweise/v14/bilder_guition.jpg).

## Grenze der Hardware

| Schwäche | Beweis | Versuchte Wege |
|---|---|---|
| Waveshare: Beim Ziehen eines grossen Fensters fehlen einzelne Bilder | Jedes Bild bewegt 3,7 MB, das dauert 14 bis 15 von 15,1 ms (K159) | Zwei DMA-Paare, Kopie durch die CPU in acht Aufteilungen, Pixelbeschleuniger, heisser Code im internen Speicher (K146): kein Gewinn |
| Waveshare: Während eines grossen Downloads fehlen rund 4 von 100 Bildern | WLAN und Anzeige teilen denselben Speicher | Pausen beim Lesen aus dem Netz, Fenster in kleinen Feldern abgelegt (K156), verdeckte Flächen nicht mehr gezeichnet (K185, K189): 590 von 753 auf 44 von 1033 gesenkt |
| Grosse Webseiten brauchen rund 10 s | Reine Rechenzeit eines Prozessors mit 360 MHz | Lesen in Stücken (K163: „Schweiz“ in Wikipedia nach 12 s lesbar statt nach über 20 s), Suche nach Elementen in C statt in JavaScript (K152), weniger Rechnen bei den Stilen: watson.ch 13,9 auf 10,4 s |
| Browser höchstens 10,5 MB, sehr lange Seiten gekürzt | 32 MB für alles zusammen | Kürzen nach freiem Speicher, Skripte ohne Quelltext, andere Programme weichen aus |
| Sehr grosse GIF, BMP und progressive JPEG | Ein Bild muss ganz in den Speicher | Gewöhnliche JPEG werden stückweise gelesen, das Gerät sagt „Bild zu gross“ |
| Kein Schutz zwischen Programmen | Kein freier Eintrag im Speicherschutz des Chips | Abstürze beenden nur das eine Programm |
| WLAN nur mit 2,4 GHz, kein Bluetooth | Der Funkchip (ESP32-C6) kann kein 5 GHz; Bluetooth brauchte eine andere Software auf ihm | Neu bespielen ist ausgeschlossen |
| Guition empfängt rund 19 dB schwächer | Am gleichen Ort −70 gegen −51 dBm | Antenne des Boards |
| Guition misst keinen Akku, keine Uhr mit Batterie, kein Ausschaltknopf | Die Teile fehlen auf den Boards | Letzte Zeit wird gesichert |

## Entscheide

| Punkt | Entscheid |
|---|---|
| SD-Karten ab 64 GB | Müssen als FAT32 formatiert sein. exFAT ist patentiert und bleibt draussen (PLAN, „Abweichungen“) |
| Gespeicherte WLAN-Passwörter sind am geöffneten Gerät lesbar | Schutz braucht eFuses, die sich nie zurücknehmen lassen; vom Nutzer abgelehnt |
| WLAN-Dateien und Fernbedienung sind nicht verschlüsselt | Bewusst so, steht in der Anleitung |
| Webseite mit allen Bildern speichern | Weggelassen; ein Bildschirmfoto geht |
| Neue Fassung von Doom und Quake | Entfernen und neu installieren im App-Store |

## Ungeprüft, weil das Gerät dafür fehlt

Meshtastic mit echtem LoRa-Modul, Fühler für Raumklima, Boards mit Chip v3.x, das Waveshare LCD-X, WLAN mit WPA3 allein.
