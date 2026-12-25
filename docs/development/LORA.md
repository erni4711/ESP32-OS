# LoRa / Meshtastic am Waveshare (Planung, 20.12.)

Wunsch des Nutzers: Meshtastic auf dem Waveshare mit einem **LoRa-Modul an
der Stiftleiste** (kein fertiges Meshtastic-Gerät). ESP32-OS soll selbst ein
Meshtastic-Knoten werden. Stand: Recherche, Modul noch nicht gekauft. Funk
lässt sich erst mit dem Modul prüfen; Protokoll, Treiber (gegen eine
SPI-Nachbildung) und App gehen vorher am PC.

Quellen: Waveshare-Wiki und Schaltplan
(`hardware/schematic/ESP32-P4-WIFI6-Touch-LCD-5-Schematic.pdf` im Repo
`waveshareteam/ESP32-P4-WIFI6-Touch-LCD-5`), meshtastic.org
(`overview/mesh-algo`, `overview/radio-settings`), Meshtastic-Firmware
(`src/mesh/RadioInterface.*`, `CryptoEngine.*`, `Channels.*`, Varianten) und
`protobufs` (`mesh.proto`, `portnums.proto`). Vor dem Einbau auf einen
Release-Stand der Firmware festlegen (die Angaben stammen aus `develop`).

## Stiftleiste J3 (laut Schaltplan; Pin 1 = 5 V, nicht wie beim Raspberry Pi)

| Pin | Signal | Pin | Signal |
|-----|--------|-----|--------|
| 1 | 5V | 2 | 3V3 |
| 3 | 5V | 4 | GPIO7 (SDA) |
| 5 | GND | 6 | GPIO8 (SCL) |
| 7 | GPIO37 (UART0, meiden) | 8 | GPIO2 (Touch-INT, meiden) |
| 9 | GPIO38 (UART0, meiden) | 10 | GND |
| 11 | GPIO5 | 12 | GPIO3 |
| 13 | GND | 14 | GPIO4 |
| 15 | GPIO21 | 16 | GPIO28 |
| 17 | GPIO22 | 18 | 3V3 |
| 19 | GND | 20 | GPIO29 |
| 21 | GPIO24 (USB) | 22 | GPIO30 |
| 23 | GPIO25 (USB) | 24 | GPIO31 |
| 25 | USBD_N | 26 | GND |
| 27 | USBD_P | 28 | GPIO34 (Strapping) |
| 29 | GND | 30 | GPIO35 (BOOT) |
| 31 | GPIO32 | 32 | GPIO49 |
| 33 | GND | 34 | GPIO50 |
| 35 | GPIO46 (SD-Bank) | 36 | GPIO51 |
| 37 | GPIO47 (SD-Bank) | 38 | GPIO52 |
| 39 | GPIO48 (SD-Bank) | 40 | GND |

Sonst belegt: C6-SDIO GPIO14–19 (dazu 6 und 54), microSD GPIO39–44 (45 =
Versorgung), I²S-Eingang GPIO11. GPIO46–48 hängen an der Spannung des
SD-LDO – nicht für LoRa. Frei (3,3 V, kein Strapping): **3, 4, 5, 22, 28,
29, 30, 31, 32** (49–52 nur ohne die optionalen Knöpfe).

**Offen zu prüfen:** Laut Schaltplan geht BAT_ADC (Akkuspannung) an
**GPIO20** – die Firmware nimmt an, die Platine messe den Akku nicht, und
schlägt einen eigenen Teiler an GPIO21 vor (`board/mod.rs`). Mit Board
nachmessen, dann ggf. die Akkuanzeige ohne Bastelei einschalten.

## Verdrahtung (Vorschlag)

| SX1262 | GPIO | Leisten-Pin |
|--------|------|-------------|
| NSS | 28 | 16 |
| MISO | 29 | 20 |
| SCK | 30 | 22 |
| MOSI | 31 | 24 |
| BUSY | 3 | 12 |
| DIO1 (IRQ) | 4 | 14 |
| NRESET | 5 | 11 |
| RF-Schalter (RXEN bzw. Pico-GP22) | 22 | 17 |
| TXEN (falls nötig) | 32 | 31 |
| 3V3 | – | 18 |
| GND | – | 19 |

## Modul

Empfehlung: **Waveshare Pico-LoRa-SX1262-868M** – 2,54-mm-Leiste (Kabel
ohne Löten), 22 dBm, Antenne (IPEX→SMA, 2 dBi) dabei. Meshtastic kennt die
Belegung (`variants/rp2040/rpipico`): DIO2 als RF-Schalter, TCXO 1,8 V über
DIO3, „RF switch B“ an GP22 → hier GPIO22. Alternative: Core1262-HF (2,54-mm
Lötkanten, Stiftleisten selbst anlöten, IPEX→SMA-Antenne extra). Nicht:
E22-900M30S (30 dBm, zu viel für EU), E22-900M22S (1,27 mm, SMD).

## Meshtastic über Funk (Standardkanal LongFast, EU_868)

- 869,525 MHz (EU_868: 869,40–869,65 MHz, ein Kanalplatz), BW 250 kHz,
  SF 11, CR 4/5, Sync-Wort 0x2B, Präambel 16, CRC an; EU: 10 % Sendezeit,
  27 dBm ERP höchstens (Modul 22 dBm).
- Kopf 16 Byte (LE): to u32, from u32, id u32, flags (hop_limit 0x07,
  want_ack 0x08, via_mqtt 0x10, hop_start 0xE0 >> 5), Kanal-Hash u8,
  next_hop u8, relay_node u8. Danach verschlüsselte `Data`-Protobuf
  (höchstens 239 Byte).
- AES-CTR (16-Byte-Schlüssel = AES-128): Nonce 16 Byte = id u32 LE, 0 u32,
  from u32 LE, 0 u32; Zähler 4 Byte. „AQ==“ (PSK 1) = `d4 f1 bb 3a 20 29 07
  59 f0 bc ff ab cf 4e 69 01`. Kanal-Hash = XOR der Namensbytes XOR XOR der
  Schlüsselbytes („LongFast“ + Standard: 0x08).
- `Data`: portnum=1, payload=2, want_response=3, dest=4, source=5,
  request_id=6, reply_id=7, emoji=8, bitfield=9. Ports: TEXT_MESSAGE 1,
  POSITION 3, NODEINFO 4, ROUTING 5. `User`: id=1 („!%08x“), long_name=2,
  short_name=3, hw_model=5, role=7, public_key=8.
- Weiterleiten: hop_limit 3 (max 7); nicht weiterleiten, wenn ein anderer
  zuerst weiterleitet; Wartezeit nach SNR (CW 3…8, Slot ≈ 2,25 Symbole +
  7,6 ms). Knoten-ID aus der MAC (letzte vier Byte), Rundruf 0xFFFFFFFF.
- Direktnachrichten nutzen seit 2.5 Public-Key-Verschlüsselung – zuerst nur
  der öffentliche Kanal.

## Umsetzung (Z47, Beta, 21.12.)

Geprüft gegen Firmware **v2.7.26** und protobufs **v2.7.26** (Kopf,
Nonce, Standardschlüssel, Kanal-Hash 0x08, Feldnummern, LongFast/EU 868 =
869,525 MHz, Zeitschlitz 28 ms, CW 3…8, Weiterleiten mit `hop_limit − 1`
und `relay_node` = letztes Byte, Knoteninfo alle 3 h). Testvektor: echtes
LongFast-Paket aus `uarix/meshtastic_sdr` („TestingCLU1234“).

- `desktop/src/aes.rs` – AES-128 und CTR (FIPS-197, SP 800-38A).
- `desktop/src/mesh.rs` – Kopf, Ver-/Entschlüsseln, Protobuf (Data, User,
  Position), Knoten: Doppelte erkennen, Weiterleiten nach SNR-Wartezeit
  (verzichten, wenn ein anderer schneller war), 10 % Sendezeit pro Stunde,
  Knoteninfo beim Start und alle 3 h, Antwort auf Knoteninfo-Anfragen,
  „weitergeleitet“ für eigene Nachrichten.
- `desktop/src/sx1262.rs` – Treiber (Datenblatt Kap. 13/15) gegen die
  Schnittstelle `Bus`; `nachbildung` prüft am PC jeden Befehl.
- `desktop/src/meshtastic.rs` – App „Meshtastic (Beta)“ (Mehr → Netzwerk).
- `firmware/src/lora.rs` – Bus über die Stiftleiste (SPI per GPIO), nur
  Waveshare; Pins erst beim Öffnen der App.

Grenzen der Beta: Funk nur bei offenem Fenster (während der
Bildschirmtastatur wird nicht abgefragt), nur der öffentliche Kanal
LongFast in EU 868, keine Direktnachrichten mit öffentlichem Schlüssel
(PKI), keine eigene Position. Am Board ohne Modul geprüft („Kein
LoRa-Modul gefunden“); Funk erst mit dem Modul.
