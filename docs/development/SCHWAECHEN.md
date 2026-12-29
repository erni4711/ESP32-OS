# Bekannte Schwächen und was daraus wurde

Stand 29.12.2026, Entwicklungsstand von 1.4. Die Nummern mit K stehen mit Ursache, Behebung und Nachweis in [PLAN.md](PLAN.md). Rund 170 ältere Schwächen waren schon am 26.12. behoben; hier stehen die, die danach noch offen waren.

## Behoben

| Schwäche | Heute | Nachweis |
|---|---|---|
| Beim Rollen sah man, wie Zeilen nachladen | Ein Vorrat rund um den sichtbaren Teil ist fertig, bevor man rollt | K302: Bilder mit leeren Zeilen in den Einstellungen 140 von 174, jetzt 0 |
| 20min.ch schloss den Browser, einmal das ganze Gerät | Voller Speicher beendet höchstens den Browser, zehn Fehler dabei behoben | K303: Wechsel zwischen zwei schweren Seiten ohne Absturz |
| Widgets fehlten nach dem Schliessen zwei Sekunden | Der Desktop bleibt stehen, bis der neue fertig ist | K304, Fotos |
| Jeder Start des Browsers liess etwas Speicher liegen | Beide Ursachen behoben | K309, Stresstest |
| Ein Programm endete mit „Speicher voll“, wenn gerade ein anderes schloss | Sein Fenster wartet kurz auf den frei werdenden Speicher | K311, K316, Stresstest |
| Nach vielen verschiedenen Fensterschatten blieb das Gerät bis zum Neustart langsamer | Selten gebrauchte Schatten machen Platz | K312, Stresstest |
| Wollte ein Programm gleich nach dem Einschalten ins Netz, startete das ganze Gerät neu | Der Netzteil des Systems steht vor allen Programmen bereit | K318 |
| Waveshare: Neben der offenen Fernbedienung öffnete der Browser erst nach 3 bis 5,5 s oder gar nicht | Nach rund 0,8 s | K320 |
| Waveshare: Neben Browser und Fernbedienung stürzte das Startmenü ab | Die Fernbedienung lässt den Vortritt, das Menü wartet kurz auf Platz | K321 |
| Guition: Gleich nach dem Schliessen des Browsers meldete „Malen“ „zu wenig Speicher“ | Der Start wartet, bis der Browser fertig gesichert hat | K322 |
| Waveshare: Neben dem PDF-Betrachter mit offener Dateiauswahl gingen die Einstellungen nicht auf, und das Startmenü stürzte ab | Programme geben unbenutzten Speicher auch dann ab, wenn sie auf ihren eigenen Dialog warten | K323 |
| Waveshare: Im Kalender kam der neue Monat 3 bis 4 Bildwechsel nach dem Finger | In Ruhe schafft das System Platz für die zweite Seite, sie hängt am Finger | K324 |
| Waveshare: Über drei offenen Programmen rollten Listen mit 14 Bildern in 1,3 s | In Ruhe werden ganz verdeckte Fenster gepackt und verstreute Symbole zusammengerückt, die Rollfläche liegt samt Glas bereit | K325 |
| Waveshare: Neben drei offenen Programmen fielen beim Umblättern im Kalender Bilder aus | Das Glas unter der Seite liegt fertig bereit, Platz dafür entsteht beim Aufsetzen des Fingers | K326 |
| Waveshare: Nach einem Wechsel des Hintergrunds bekam der Browser manchmal 9,3 statt 10,6 MB Speicher | Zuerst rücken die grossen Bilder, die Kachel der App-Symbole liegt im Speicher des Systems | K327 |
| Waveshare: War die freie Lücke genau so gross wie ein Fensterbild, fehlten Übergang und Blättern am Finger | Die Lücke zählt jetzt als gross genug | K328 |
| Waveshare: Neben drei offenen Programmen ruckelten App-Store und Kalender je nach Durchgang | Auch ein Wisch zählt als Berührung: Das System zeichnet nichts mehr vor, während jemand blättert | K329 |
| Dateien, Taskmanager und App-Store rollten selten ruckelig, wenn das Startmenü schon vorgezeichnet war | Das System macht so viel Platz, wie das Rollen braucht, und das Startmenü weicht zuerst | K330 |
| Waveshare: Im Kalender fiel je Wisch ein Bild aus, während der neue Monat erschien | Das weiche Erscheinen rechnet jetzt mit Vektorbefehlen | K331 |
| Waveshare: Neben drei offenen Programmen bekam der Browser selten 8,1 statt 9,3 MB Speicher | Ein kleines gemerktes Bildstück lag im Weg und rückt jetzt vor jedem Start zur Seite; der Test stellt die Lage gezielt her | K332 |
| Waveshare: Aus dem offenen Startmenü startete der Browser neben mehreren Programmen nicht | Das Menü gibt seine Bilder vor dem Start her | K335 |
| Browser: Ein Tipp in den ersten 1,5 s nach einem Wisch ging verloren, wenn die Seite ganz auf den Schirm passt | Der Finger hält nur an, was sich wirklich bewegt; der Tipp gilt | K349: am Guition vorher 1 von 6 angekommen, jetzt auf beiden Geräten 8 von 8 |
| Waveshare: Mit offener Fernbedienung stand das Bild einzeln bis zu 0,4 s still | Die Fernbedienung wartet nicht mehr auf ein Programm, das gerade zeichnet | K336 |
| Waveshare: Zeichnete beim Start gerade ein anderes Fenster, bekam der Browser 7,3 statt 9,3 MB Speicher | Der Start wartet kurz, bis es fertig ist | K337 |
| Waveshare: Neben drei offenen Programmen stürzte der App-Store beim Öffnen einmal ab | Fehlt der Speicher für die rollende Liste, rollt sie ohne Zwischenspeicher weiter | K338 |
| Waveshare: Neben mehreren Programmen startete der Browser aus dem Startmenü in 1 von 4 Versuchen nicht | Fehlt ihm wenig am Stück, fängt er kleiner an | K339 |
| Waveshare: Nach dem Tipp auf „Browser“ blieb das Startmenü neben mehreren Programmen bis zu 1 s stehen | Schliesst sofort | K340 |
| Waveshare: Gleich nach dem Schliessen des Browsers öffnete sich das Startmenü erst nach bis zu 4,5 s | Er übergibt Verlauf und Cookies dem System und ist sofort weg | K341 |
| Rollte eine Seite im Browser noch aus, ging er erst beim zweiten Tipp auf das Kreuz zu | Neben dem Inhalt gilt jeder Tipp sofort | K342 |
| Fernbedienung: Ein Tipp vom PC aus wurde manchmal zu langem Drücken | Eingaben werden auch während eines Bilds gelesen, beim Lesen wie beim Senden | K343, K347 |
| Waveshare: Der Browser startete neben anderen Programmen selten nicht („zu wenig Speicher“) | Er wartet länger auf ein Fenster, das gerade zeichnet, statt aufzugeben; kleine Programme teilen den freien Speicher nicht mehr | K344 |
| Browser: Seiten, die ohne JavaScript neu geladen wurden, fehlten im Verlauf und bei „Zurück“ | Sie kommen beim zweiten Versuch in den Verlauf | K345 |
| Waveshare: Der Bildschirm stand selten 0,2 bis 0,45 s still, wenn im Hintergrund das Bild des Schreibtischs gepackt oder neu gezeichnet wurde | Verdecktes hält das Fenster davor nicht mehr auf, und der Schreibtisch zeichnet sich erst nach dem Verschieben neu | K346 |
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
| Browser: Schliessen während des Ladens dauerte bis 1 s | 23 von 23 Tipps wirken in höchstens 0,02 s | K350 |
| Browser: Fotos blieben beim Wischen bis 0,8 s leer | Ein Foto mit 500 × 333 Punkten ist in 0,05 bis 0,1 s da | K351 |
| Browser: progressive JPEG langsam | 0,05 bis 0,1 statt 0,3 bis 0,4 s | K352 |
| Browser: Stocken nach einem Seitenwechsel, über 1 s vor dem ersten Bild | Längste Lücke 0,27 s, beim Wischen 1 von 915 Bildern mit fehlenden Zeilen statt 23 von 832 | K353 |
| Browser: Sehr selten scheiterte die erste Verbindung nach dem Einschalten, mit falscher Begründung | Ursache behoben, der Browser versucht es von selbst noch einmal | K354 |

## Beleg am Gerät (Endstand, 29.12.2026)

| | Waveshare | Guition |
|---|---|---|
| 30 Minuten Stresstest der Messversion, beide zugleich | bestanden, 0 Abstürze, 0 KB Verlust | bestanden, 0 Abstürze, 0 KB Verlust |
| 30 Minuten Stresstest mit der Endfassung, vom PC über die Fernbedienung bedient, beide zugleich | bestanden, 37 Minuten, 192 Programme, 0 Abstürze | bestanden, 32 Minuten, 224 Programme, 0 Abstürze |
| Tipp auf das Kreuz des Browsers, während er lädt (23 Tipps), am PC gesehen, mit 0,5 bis 1,5 s für die Übertragung (Mitte, längster) | 2,3 und 3,6 s → 1,7 und 2,2 s; in Ruhe 1,7 bis 1,8 s | 0,86 und 1,8 s → 0,79 und 1,1 s; in Ruhe 0,77 bis 0,92 s |
| Ausgelassene Bilder im Stresstest der Messversion | 336 von 47.458 | 1 von 37.748 |
| Gewöhnliche Bedienung, rund 150 Bewegungen: ausgelassen (24.12. → heute) | 2676 → 6 (zweiter Lauf 11) | 1299 → 0 |
| Tippen und Blättern neben offenen Programmen: ausgelassen | 0 von 1162 und 1 von 1161 | 0 von 903 |
| Bedienung während eines Downloads (18 bis 29 Mbit/s): ausgelassen | 28 von 1495 und 34 von 1472, ohne Download gleich viele | 0 von 1241 und 0 von 1223 |
| Rollen durch Einstellungen, Dateien, App-Store | 0 von 1057 | 0 von 985 |
| Vom Einschalten zum Desktop | 2,6 s | 2,1 s |

In den Messungen bleiben einzelne „späte“ Reaktionen stehen, die keine sind: Bei Uhr, Wetter, Radio und WLAN-Analyse ist es deren eigene Anzeige, die sich nach dem Zug weiterdreht. Beim PDF bewegt sich der Messfinger so langsam, dass er die 8 Punkte, ab denen es als Ziehen gilt, erst nach 64 ms zurückgelegt hat; schnell gezogen folgt die Seite nach höchstens zwei Bildern.

Messwerte: [Waveshare](../nachweise/h3/waveshare_vergleich.md), [Guition](../nachweise/h3/guition_vergleich.md), Stresstest [Waveshare](../nachweise/v14/stress_waveshare.txt), [Guition](../nachweise/v14/stress_guition.txt), [mit der Endfassung](../nachweise/v14/stress_ausgeliefert.txt). Fotos vom Bildschirm: [Waveshare](../nachweise/v14/bilder_waveshare.jpg), [Guition](../nachweise/v14/bilder_guition.jpg).

## Grenze der Hardware

| Schwäche | Beweis | Versuchte Wege |
|---|---|---|
| Waveshare: Beim Ziehen eines grossen Fensters fehlen einzelne Bilder | Jedes Bild bewegt 3,7 MB, das dauert 14 bis 15 von 15,1 ms (K159) | Zwei DMA-Paare, Kopie durch die CPU in acht Aufteilungen, Pixelbeschleuniger, heisser Code im internen Speicher (K146): kein Gewinn |
| Waveshare: Wischt man im App-Store schnell zurück und sind drei weitere Programme offen, kommen 2 von 11 Berührungen nach drei statt zwei Bildern (45 statt 30 ms) | Rollen und Ausgeben brauchen dort 13 von 15,1 ms auf beiden Kernen, für neue Zeilen bleibt kaum Rechenzeit; die ganze Liste samt Glas bräuchte 5,1 MB am Stück (K334) | Ganze Liste ohne fertiges Glas: 2 zu spät, Bilder bis 20 ms; zwei Drittel mit Glas: 2 zu spät, Bilder bis 17 ms (so geblieben); in Ruhe umräumen für die ganze Liste: 1 bis 3 zu spät und auch vorwärts gebremst, zurückgenommen |
| Waveshare: Blättert man im Kalender und sind drei weitere Programme offen, fehlt rund 1 von 230 Bildern (fünf Messungen: 14 von 3293) | Jedes Bild braucht dort im Mittel 12,5 von 15,1 ms auf beiden Kernen; hält etwas einen Kern 3 ms auf, reicht es nicht mehr | Glas unter der Seite nur einmal rechnen (K326: 20 auf 12 ms je Bild, vorher 17 von 200 Bildern weg), Platz für beide Seiten schon beim Aufsetzen des Fingers (K324, K329), weiches Einblenden mit Vektorbefehlen (K331: 16,6 auf 13 ms) |
| Waveshare: Zieht man grosse Fenster, während etwas Grosses lädt, fehlen rund 2 von 100 Bildern | Genauso viele wie ohne Download (28 und 34 von 1480 gegen 34 und 32): Es ist dieselbe Grenze wie beim Ziehen | Pausen beim Lesen aus dem Netz, Fenster in kleinen Feldern abgelegt (K156), verdeckte Flächen nicht mehr gezeichnet (K185, K189): 590 von 753 auf 28 von 1495 gesenkt |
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
