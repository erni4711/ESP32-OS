# Bekannte Schwächen und was daraus wurde

Stand 30.12.2026, Version 1.4. Die Nummern mit K stehen mit Ursache, Behebung und Nachweis in [PLAN.md](PLAN.md). Rund 170 ältere Schwächen waren schon am 26.12. behoben; hier stehen die, die danach noch offen waren.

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
| Fernbedienung: Rollte der Browser am Waveshare, stand das Bild am PC über 1 s und mischte zwei Stellen der Seite | Es geht beim unterbrochenen Streifen weiter; neben einem Programm, das dauernd zeichnet, vorher über 10 s ohne neues Bild, jetzt höchstens 1 s | K359 |
| Fernbedienung: Stockte das WLAN beim Aufsetzen über 0,6 s, wurde aus einem Wisch langes Drücken; einmal startete so ein Spiel | Der Browser schickt mit, wie lange der Finger liegt; reisst die Verbindung ab, verfällt die Berührung | K360 |
| Escape schloss den Dateidialog nicht | Wie in allen anderen Fenstern | K361 |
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
| Sehr grosse GIF, BMP und progressive JPEG: „Bild zu gross“ | Öffnen sich verkleinert, am Guition 48 Megapixel in 3,2 s, 12 Megapixel in 2,3 bis 2,9 s | K356 |
| Lange GIF-Animationen brachen nach wenigen Bildern ab, manchmal war ein Bild halb alt | Laufen ganz durch, jedes Bild erscheint auf einmal | K358 |
| Waveshare: Beim Ziehen grosser Fenster fehlten einzelne Bilder, immer an denselben Stellen | Ursache gefunden: Das Programm im Fenster zeichnete dabei seinen Vorrat zum Rollen weiter. Jetzt ruht es: News 0 statt 2 von 180 | K362 |
| Waveshare: Pudding PANIK zeigte nur jedes zweite Bild, 33 je Sekunde | 55 Bilder je Sekunde, jeder Bildwechsel bringt ein neues; Würfelwelt 33 statt 22 bis 29 in voller Auflösung und Sicht | K366 |
| Waveshare: Doom zeigte nur jedes zweite Bild, 33 je Sekunde (1.3: 55) | 55 Bilder je Sekunde, 0 von 3028 ausgelassen, 12,3 statt 17,2 ms je Bild | K366 |
| Spiele: Beim Start eines Levels stand das Bild 0,06 bis 0,11 s still | Buchstaben werden vorab gemalt, längstes Bild 23 ms | K366 |
| Waveshare: Neben offenem „Bilder“ endeten andere Programme mit „Speicher voll“ (News in 3 von 3 Versuchen) | „Bilder“ hält nur Platz für vorhandene Bilder (vier: 0,45 statt 5,5 MB) und gibt ihn im Hintergrund her; ein neues Programm wartet kurz, statt sofort aufzugeben | K367: News 3 von 3, Stresstest |

## Beleg am Gerät (Endstand, 30.12.2026)

| | Waveshare | Guition |
|---|---|---|
| 30 Minuten Stresstest der Messversion, beide zugleich | bestanden, 0 Abstürze, 0 KB Verlust | bestanden, 0 Abstürze, 0 KB Verlust |
| 30 Minuten Stresstest mit der Endfassung, vom PC über die Fernbedienung bedient, beide zugleich | bestanden, 35 Minuten, 160 Programme, 0 Abstürze | bestanden, 33 Minuten, 224 Programme, 0 Abstürze |
| Letzte Suchrunde: alle Programme und Einstellungen mit der Endfassung | kein neuer Fund | kein neuer Fund |
| Tipp auf das Kreuz des Browsers, während er lädt (23 Tipps), am PC gesehen, mit 0,5 bis 1,5 s für die Übertragung (Mitte, längster) | 2,3 und 3,6 s → 1,7 und 2,2 s; in Ruhe 1,7 bis 1,8 s | 0,86 und 1,8 s → 0,79 und 1,1 s; in Ruhe 0,77 bis 0,92 s |
| Ausgelassene Bilder im Stresstest der Messversion | 336 von 47.458 | 1 von 37.748 |
| Gewöhnliche Bedienung, rund 150 Bewegungen: ausgelassen (24.12. → heute) | 2676 → 1 von 6844 | 1299 → 0 von 5015 |
| Tippen und Blättern neben offenen Programmen: ausgelassen | 0 von 1032 | 0 von 981 |
| Bedienung während eines Downloads (18 bis 29 Mbit/s), über drei anderen Programmen: ausgelassen | 23 von 1492, ohne Download gleich viele (21 von 1476) | 0 von 1228 und 0 von 1220 |
| Rollen durch Einstellungen, Dateien, App-Store | 0 von 1057 | 0 von 985 |
| Spiele, Bilder je Sekunde (ausgelassen): Pudding PANIK | 55 (8 von 2193) | 60 (0 von 2424) |
| Würfelwelt | 33 (2 von 828) | 30 (1 von 759) |
| Doom, Quake | 55 (0 von 3027), 33 (0 von 996) | 60 (0 von 3333), 30 (0 von 1648); das Testgerät hat keine Speicherkarte, darum las eine Messversion die Spieldateien aus freiem Flash |
| Tearing: So oft las die Anzeige den Bildspeicher, in den gerade gezeichnet wurde | 0 von 214.614 Prüfungen | 0 von 12.932 |
| Vom Einschalten zum Desktop | 2,6 s | 2,1 s |

Das Guition antwortet auf jede Berührung nach höchstens zwei Bildern. Am Waveshare gelang das im ganzen Ablauf bis auf 2 Fälle (vorher 1212): ein erster Wisch zurück (einmal im Kalender, in der Wiederholung in den News) und der Titel des App-Stores, je drei statt zwei Bilder (45 statt 30 ms). In den Messungen bleiben ausserdem einzelne „späte“ Reaktionen stehen, die keine sind: Bei Uhr, Wetter, Radio und WLAN-Analyse ist es deren eigene Anzeige, die sich nach dem Zug weiterdreht. Beim PDF bewegt sich der Messfinger so langsam, dass er die 8 Punkte, ab denen es als Ziehen gilt, erst nach 64 ms zurückgelegt hat; schnell gezogen folgt die Seite nach höchstens zwei Bildern.

Messwerte: [Waveshare](../nachweise/h3/waveshare_vergleich.md), [Guition](../nachweise/h3/guition_vergleich.md), [Spiele](../nachweise/v14/spiele.txt), [Tearing](../nachweise/v14/tearing.txt), Stresstest [Waveshare](../nachweise/v14/stress_waveshare.txt), [Guition](../nachweise/v14/stress_guition.txt), [mit der Endfassung](../nachweise/v14/stress_ausgeliefert.txt). Fotos vom Bildschirm: [Waveshare](../nachweise/v14/bilder_waveshare.jpg), [Guition](../nachweise/v14/bilder_guition.jpg).

## Grenze der Hardware

| Schwäche | Beweis | Versuchte Wege |
|---|---|---|
| Waveshare: Beim ersten Wisch zurück im Kalender und beim schnellen Ziehen im App-Store, je neben drei offenen Programmen, kommen 1 bis 3 von rund 1000 Antworten nach drei statt zwei Bildern (45 statt 30 ms). Ausgelassen wird dabei nichts mehr (0 von 9081) | Das erste Bild braucht dort 13,6 bis 14,5 von 15,1 ms auf beiden Kernen. Kommt die Berührung später als 1 ms nach einem Bildwechsel, ist es für den nächsten zu spät fertig | Glas unter der Seite nur einmal rechnen (K326: 20 auf 12 ms je Bild); die Seite sofort bewegen und den neuen Monat nachreichen; nur Reihen mit Inhalt zeichnen; die Ausgabe sofort wecken statt nachsehen lassen (K363). App-Store: ganze Liste ohne Glas, zwei Drittel mit Glas (so geblieben), Umräumen in Ruhe (K334) |
| Waveshare: Zieht man ein grosses Fenster über drei andere offene Programme, fehlen 4 bis 6 von 85 Bildern. Ohne andere Programme fehlte in 4 von 7 Messläufen ein einziges Bild beim Anfassen des Wetterfensters (1 von 93); im letzten Lauf war es das einzige von 6844 | Allein das Ausgeben der geänderten 222.000 Punkte braucht 11,5 bis 12,5 von 15,1 ms, begrenzt vom PSRAM; das ganze Bild im Mittel 14,9, mit unverdeckten Rändern dahinter bis 18,8 ms. Beim Anfassen geht das ganze Fenster einmal neu hinaus: beim Wetter 16,1 bis 17,4 ms. Ein Download nebenher ändert nichts (23 von 1492 gegen 21 von 1476 ohne) | Fenster in kleinen Feldern abgelegt (K156), verdeckte Flächen nicht mehr gezeichnet (K185, K189), Programme zeichnen beim Ziehen nicht weiter (K362): 590 von 753 auf 21 von 1476 gesenkt |
| Waveshare: Ist der Browser mit einer grossen Seite offen und dazu vier weitere Programme, rollt „Dateien“ mit rund 40 statt 66 Bildern je Sekunde | Der Speicher ist voll (1,1 von 15,8 MB frei). Fertiges Glas unter der Liste braucht 0,8 MB am Stück; ohne muss es jedes Bild neu gerechnet werden, 22 statt 9 ms | Der Browser gibt ab, was er nicht braucht (8,2 auf 4,3 MB), verdeckte Fenster werden gepackt, das Glas darf bis auf 96 KB alles nehmen: 52 statt 15 Bilder in 1,3 s (26.12.). Weniger behält der Browser nicht, sonst lädt er keine Bilder mehr |
| Grosse Webseiten brauchen rund 10 s | Reine Rechenzeit eines Prozessors mit 360 MHz | Lesen in Stücken (K163: „Schweiz“ in Wikipedia nach 12 s lesbar statt nach über 20 s), Suche nach Elementen in C statt in JavaScript (K152), weniger Rechnen bei den Stilen: watson.ch 13,9 auf 10,4 s |
| Browser höchstens 10,5 MB, sehr lange Seiten gekürzt | 32 MB für alles zusammen | Kürzen nach freiem Speicher, Skripte ohne Quelltext, andere Programme weichen aus |
| GIF-Animationen, bei denen sich jedes Mal das ganze Bild ändert, zeigen am Guition höchstens rund 10 Bilder je Sekunde (480 × 270) | Entpacken 31 ms, Vergrössern 47 ms: reine Rechenzeit eines Kerns mit 360 MHz | Nur der geänderte Teil (Teilbilder 293 → 18 ms), gleich auf die Leinwand entpackt (43 → 10 ms), drei Farben in einem Wort gerechnet (67 → 47 ms): 194 → 101 ms je Bild (K358) |
| Kein Schutz zwischen Programmen | Kein freier Eintrag im Speicherschutz des Chips (Y7) | Eigene Bereiche je Programm: ESP-IDF belegt alle 16 Einträge und sperrt sie bis zum Neustart; ESP-TEE von Espressif: kennt den P4 nicht; eigener Benutzermodus: rund 1700 Stellen rufen das System direkt auf und teilen sich Speicher mit ihm. Gemildert: Ein Absturz beendet nur das eine Programm |
| WLAN nur mit 2,4 GHz | Der Funkchip (ESP32-C6) hat nur ein Funkteil für 2,4 GHz, laut Datenblatt | Keine Frage der Software |
| Guition empfängt rund 19 dB schwächer | Am gleichen Ort −70 gegen −51 dBm, das ist die Antenne des Boards. Zu merken ist es nicht: Es lädt mit 28 Mbit/s so schnell wie das Waveshare | 40 MHz, volle Sendeleistung, ohne 802.11ax, Funkpausen: je viermal gemessen, alle 27,5 bis 28,5 Mbit/s (K357) |
| Guition misst keinen Akku, keine Uhr mit Batterie, kein Ausschaltknopf | Die Teile fehlen auf den Boards | Letzte Zeit wird gesichert |

## Entscheide

| Punkt | Entscheid |
|---|---|
| Kein Bluetooth | Brauchte eine andere Software auf dem Funkchip. Der Besitzer der Geräte hat entschieden, ihn nicht neu zu bespielen |
| SD-Karten ab 64 GB | Müssen als FAT32 formatiert sein. exFAT ist patentiert und bleibt draussen (PLAN, „Abweichungen“) |
| Gespeicherte WLAN-Passwörter sind am geöffneten Gerät lesbar | Schutz braucht eFuses, die sich nie zurücknehmen lassen; vom Nutzer abgelehnt |
| WLAN-Dateien und Fernbedienung sind nicht verschlüsselt | Bewusst so, steht in der Anleitung |
| Webseite mit allen Bildern speichern | Weggelassen; ein Bildschirmfoto geht |
| Neue Fassung von Doom und Quake | Entfernen und neu installieren im App-Store |

## Ungeprüft, weil das Gerät dafür fehlt

Meshtastic mit echtem LoRa-Modul, Fühler für Raumklima, Boards mit Chip v3.x, das Waveshare LCD-X, WLAN mit WPA3 allein.
