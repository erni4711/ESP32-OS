// ESP32-OS: eigene Anschlussnummern für TCP, vor jeder Datei von lwIP gelesen.
// lwIP zählt erst hoch und vergleicht dann mit dem Ende. Würfelt es beim Start
// genau das Ende (0xffff), läuft der Zähler auf 0 über: Die erste Verbindung
// nach dem Einschalten scheitert mit ENOBUFS, danach kommen 1, 2, 3 … statt
// der Nummern ab 49152 (am Guition gesehen, 29.12.). Hier bleibt der Startwert
// unter dem Ende.
#pragma once
#define TCP_LOCAL_PORT_RANGE_START 0xc000
#define TCP_LOCAL_PORT_RANGE_END 0xffff
#define TCP_ENSURE_LOCAL_PORT_RANGE(port) \
    ((u16_t)(TCP_LOCAL_PORT_RANGE_START + (port) % (TCP_LOCAL_PORT_RANGE_END - TCP_LOCAL_PORT_RANGE_START)))
