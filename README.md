<p align="center"><img src="docs/images/logo.svg" width="72" alt="ESP32-OS logo"></p>

<h1 align="center">ESP32-OS</h1>

<p align="center">A desktop operating system for two ESP32-P4 touch boards, with a web browser, games and everyday programs.</p>

<p align="center">
<picture>
<source media="(prefers-color-scheme: dark)" srcset="docs/images/hero-dark.webp">
<img src="docs/images/hero-light.webp" width="100%" alt="The desktop of ESP32-OS in the Liquid Glass style: program icons on the left, widgets with the time and the next appointment on the right, the taskbar at the bottom">
</picture>
</p>

<p align="center">
<a href="https://theunkn0wnc0de.github.io/ESP32-OS/"><b>Install in browser</b></a> &nbsp;·&nbsp;
<a href="docs/guide.md"><b>User guide</b></a> &nbsp;·&nbsp;
<a href="https://github.com/TheUnkn0wnC0DE/ESP32-OS/releases"><b>Releases</b></a><br>
<a href="docs/anleitung.md">Anleitung auf Deutsch</a>
</p>

ESP32-OS is a KolibriOS-compatible system that runs natively on the microcontroller, without an emulator. It turns a [5-inch Waveshare or a 4.3-inch Guition board](#supported-boards) into a small touch computer. It is free and open source, and stays that way ([support it](#support-esp32-os)).

The picture shows the style *Liquid Glass*. A new device starts in the style *KolibriOS*, the first one below, unless you pick another one in the first-run setup. You can switch at any time under *Settings → Personalise*.

## Three styles

*KolibriOS*, with its pixels and the hummingbird, is the default. *Liquid Glass* bends and blurs the wallpaper behind clear panels. *Plain* has the same layout without transparency. All three come in light and dark. Liquid Glass and Plain carry the ESP32-OS name and logo.

<p align="center">
<img src="docs/images/screen-styles.webp" width="100%" alt="Two screens: the KolibriOS style with pixel icons and the hummingbird on the start button, and in front of it the settings in dark Liquid Glass with the choice between KolibriOS, Liquid Glass and Plain"><br>
<sub>Version 1.4. This picture and the one at the top are rendered on a PC from the same code that runs on the board.<br>More: <a href="docs/images/styles.png">styles side by side</a>, <a href="docs/images/esp32-os.gif">eight screens as an animation</a> (1.2 MB)</sub>
</p>

## Web browser

NetSurf opens web pages over Wi-Fi: HTTPS with certificate check, tabs, bookmarks, downloads and JavaScript. Large web applications do not load.

<p align="center">
<img src="docs/images/screen-browser.webp" width="800" alt="The browser with its start page: address bar, search field and three suggested pages"><br>
<sub><a href="docs/images/browser.png">Screenshot</a> from the Guition board, development version of 1.4</sub>
</p>

## Games

Cube World, Pudding Panic, Doom and Quake fill the screen. Eight more run in a window, from Sudoku to [Chess](docs/images/chess.png). Doom and Quake need their shareware files on a microSD card.

<p align="center">
<img src="docs/images/screen-cube-world.webp" width="100%" alt="Cube World: trees and grass made of blocks, with touch controls and a row of building blocks"><br>
<sub>Cube World, <a href="docs/images/wuerfelwelt.png">screenshot</a> from the Waveshare board</sub>
</p>

## Widgets and windows

Time, weather and battery stay on the desktop as widgets. Liquid Glass and Plain add music, notes and your next appointment. There you can also swipe up from the taskbar to see all open windows, and a running timer or your music stays in a pill at the bottom.

<p align="center">
<img src="docs/images/screen-overview.webp" width="100%" alt="Overview of four open windows: clock, calendar, calculator and settings. A pill in the taskbar shows a running timer"><br>
<sub>Version 1.4, rendered on a PC from the same code</sub>
</p>

## Install in three steps

You need one of the two [supported boards](#supported-boards) with chip revision v1.x, a USB **data** cable, and Chrome or Edge on a computer.

1. **Connect the board.** Waveshare: the port marked *USB TO UART* (on the computer it is called *USB-Enhanced-SERIAL CH343* or *USB Single Serial*). Guition: the port that shows up as *USB JTAG/serial debug unit*.
2. **Open the [web flasher](https://theunkn0wnc0de.github.io/ESP32-OS/)**, choose your board, click *Connect*, pick the port and click *Install ESP32-OS*. Leave *Erase device* unticked unless you want to delete everything on the internal storage, click *Next*, then *Install*. It installs the latest release and takes a few minutes. Whatever was on the board before is overwritten; to keep the original firmware, [save it first](#go-back).
3. **Press RESET.** The device asks for language, look, keyboard, Wi-Fi, time zone and time. Then the desktop opens. The [user guide](docs/guide.md) shows what to do next.

<details>
<summary><b>Optional: a microSD card</b> for games, music, photos and backups</summary>

A card gives you room for games, music, photos and backups. It must be formatted as **FAT32**. Cards with 64 GB or more usually come as exFAT, which is not recognised; Windows often offers FAT32 only up to 32 GB, so a larger card may need a separate formatting tool. Insert the card before you switch the device on, or insert it later and open *Settings → Storage*. For Doom and Quake, copy the shareware files `DOOM1.WAD` (Doom 1.9) to `ESP32-OS/doom/` and `pak0.pak` (Quake 1.06) to `ESP32-OS/quake/` on the card, and leave the card in the device; the files are not included ([where to get them](docs/guide.md#files-and-the-microsd-card)).

</details>

### Update and keep your data

On the device: *Settings → System → Check for updates*. (From 1.4 the page is called *Updates* in the styles Liquid Glass and Plain.) Settings, files, saved games and Wi-Fi networks stay. A backup is still good to have: *Settings → Storage* (from 1.3, needs a microSD card). [What is in it, and what is not](docs/guide.md#back-up-your-data). The backup of version 1.3 does not contain notes or your own files: copy those to the card with *Files*. If the new version does not start, the previous one comes back by itself.

The web flasher works too. Leave *Erase device* unticked: ticking it deletes everything on the internal storage.

<details>
<summary>Doom and Quake, and Guition boards with version 1.0.x</summary>

- **Doom and Quake** are separate programs and not part of the update over Wi-Fi. If the *App store* shows *New version available* at a game, tap *Update* there (in the style KolibriOS and up to version 1.3: *Remove* twice, then *Install*). Your saved games stay. The web flasher updates them along with everything else.
- **Guition with 1.0.x:** update once with the web flasher. The memory layout changed in 1.1, so the settings are lost this one time.

</details>

### If something goes wrong

The list covers the common problems. For anything else, see the [user guide](docs/guide.md#if-something-goes-wrong), ask in the [Discussions](https://github.com/TheUnkn0wnC0DE/ESP32-OS/discussions) or [report a bug](https://github.com/TheUnkn0wnC0DE/ESP32-OS/issues).

<details>
<summary>Port, dark screen, Wi-Fi, clock, microSD card, forgotten PIN and more</summary>

| What you see | What to do |
|---|---|
| No port to choose, or the connection fails | Use a USB **data** cable (some only charge) and the port named in step 1. Close other programs that use the port. Then hold **BOOT**, press **RESET**, release **BOOT** and try again. If the Device Manager of Windows shows the Waveshare with a warning sign, its driver is missing: it is called CH343 and comes from WCH, the maker of the USB chip. On Linux your user needs access to serial ports (often the group `dialout`). |
| The installation stopped halfway | Start it again. The board can always be written again over USB. |
| The screen stays dark after the installation | Press **RESET** once. If it stays dark, either the other board was selected (choose the right one and install again), or your board has chip revision v3.x: the files are for v1.x only. `espflash board-info` shows the revision; for v3.x there are no files yet ([details](#supported-boards)). |
| The screen is dark during use | Touch it: it is off or asleep. If nothing happens, press **RESET**. |
| Your Wi-Fi is not in the list | The Wi-Fi chip of both boards only sees 2.4 GHz networks, not 5 GHz. Switch on 2.4 GHz in your router. From 1.4 you can enter a hidden network with *Other network…*. |
| Wi-Fi does not connect | Type the password again. Networks that ask for a user name (companies, universities) and the old encryptions WEP and WPA do not work. |
| The clock is wrong | From 1.4, choose your time zone in *Settings → Date & time*. The clock sets itself while Wi-Fi is connected. |
| The microSD card is not found | Format it as FAT32 (see above) and insert it. Up to version 1.3, restart the device afterwards; later versions find it under *Settings → Storage* while running. If you took it out while the device was running, insert it and restart the device. |
| PIN of the lock screen forgotten | There is no way around it, not even with a microSD card. [Install again](#install-in-three-steps) with *Erase device* ticked: settings, notes, saved games and the internal files are gone then. A backup on a microSD card can be restored in the first-run setup. |
| Give the device away, or start over | From 1.4: *Settings → Updates → Erase this device* (in the style KolibriOS: *Settings → System*). It deletes everything of yours on the device, including Wi-Fi passwords; the microSD card and game files for Doom and Quake stay. Before 1.4: [install again](#install-in-three-steps) with *Erase device* ticked. |
| Doom or Quake asks for a file | Copy the game file to the microSD card (see above). |
| Something else | See the [user guide](docs/guide.md#if-something-goes-wrong), ask in the [Discussions](https://github.com/TheUnkn0wnC0DE/ESP32-OS/discussions) or [report a bug](https://github.com/TheUnkn0wnC0DE/ESP32-OS/issues). |

</details>

### Go back

<details>
<summary>To the original firmware (save it <i>before</i> the first installation)</summary>

Save it *before* the first installation, with [espflash](https://github.com/esp-rs/espflash) ([how to get it](#without-a-browser-espflash)). This reads the whole memory and takes several minutes:

```powershell
espflash read-flash --baud 921600 0 0x2000000 original.bin   # Waveshare (32 MB)
espflash read-flash --baud 921600 0 0x1000000 original.bin   # Guition (16 MB)
```

To write it back: `espflash write-bin --baud 921600 0 original.bin`. (Checked against the documentation of espflash 4.7, not tried on a board yet.) Without a copy, use the demo firmware from the maker of your board. Keep the file to yourself: it contains the Wi-Fi password if one was saved.

</details>

<details>
<summary>To an older ESP32-OS</summary>

Download the files of that version from the [releases](https://github.com/TheUnkn0wnC0DE/ESP32-OS/releases) and write them [with espflash](#without-a-browser-espflash). From 1.1 on the addresses below apply; for older versions use the ones in their release notes. Settings can get lost, so back them up first (from 1.3: *Settings → Storage*, needs a microSD card). Version 1.3 cannot read a backup made with 1.4. So before you update from 1.3, keep a copy of the folder `ESP32-OS/Sicherung` on your PC, and copy notes and files to the card yourself.

</details>

### Without a browser (espflash)

The [release files](https://github.com/TheUnkn0wnC0DE/ESP32-OS/releases/latest) can also be written on the command line. **The two boards use different addresses.**

<details>
<summary>Steps and addresses for both boards</summary>

1. Download the files of the [latest release](https://github.com/TheUnkn0wnC0DE/ESP32-OS/releases/latest). Files without a prefix are for the Waveshare, files starting with `guition-` are for the Guition. Check them against `SHA256SUMS` or `guition-SHA256SUMS`.
2. Connect the board (same port as above).
3. Download the file for your system from the [releases of espflash](https://github.com/esp-rs/espflash/releases), unpack it and open a terminal in that folder (in PowerShell type `.\espflash` instead of `espflash`). Write the files with it. **The two boards use different addresses.** The addresses of the other board would overwrite your settings, and the games would not start.

**Waveshare ESP32-P4-WIFI6-Touch-LCD-5:**

```powershell
espflash write-bin 0x2000 bootloader.bin
espflash write-bin 0x8000 partition-table.bin
espflash write-bin 0x10000 otadata-leer.bin
espflash write-bin 0x20000 esp32os.bin
espflash write-bin 0xC00000 doomapp.bin
espflash write-bin 0xE00000 quakeapp.bin
```

**Guition JC4880P443C_I_W** (from release 1.1 on):

```powershell
espflash write-bin 0x2000 guition-bootloader.bin
espflash write-bin 0x8000 guition-partition-table.bin
espflash write-bin 0x10000 guition-otadata-leer.bin
espflash write-bin 0x20000 guition-esp32os.bin
espflash write-bin 0xBC0000 guition-doomapp.bin
espflash write-bin 0xD80000 guition-quakeapp.bin
```

</details>

## Supported boards

| Board | Panel | Flash | Install |
|---|---|---|---|
| Waveshare ESP32-P4-WIFI6-Touch-LCD-5 (default) | 5" 720×1280 | 32 MB | web flasher, release files or [build from source](#building) |
| Guition JC4880P443C_I_W | 4.3" 480×800 | 16 MB | web flasher, release files starting with `guition-`, or [build from source](#building) |
| Waveshare ESP32-P4-WIFI6-Touch-LCD-4.3 (experimental, v3.x) | 4.3" 480×800 | 32 MB | [Build from source on macOS or Linux](esp32/firmware/README.md#boards) with `--board waveshare-43`. No online updates. |
| Waveshare ESP32-P4-WIFI6-Touch-LCD-10.1 (experimental, by erni4711) | 10.1" 800×1280 | 32 MB | build from source on Windows ([firmware README](esp32/firmware/README.md)); no release files, no updates over Wi-Fi |

The release files are for chip revision v1.x. For v3.x, [build from source](#building). The 4.3-inch Waveshare build has booted on v3.2. The 5-inch v3.x build is untested. You can only read the revision from the connected board (`espflash board-info`), so ask the seller before you buy. Other ESP32-P4 boards are not supported, even if they look similar.

### Hardware

<details>
<summary>Waveshare ESP32-P4-WIFI6-Touch-LCD-5</summary>

Waveshare ESP32-P4-WIFI6-Touch-LCD-5 ([documentation](https://docs.waveshare.com/ESP32-P4-WIFI6-Touch-LCD-5)):

- ESP32-P4, dual-core RISC-V (360 MHz on chip revision v1.x, 400 MHz on v3.x), 32 MB PSRAM, 32 MB flash, hardware JPEG decoder, 2D accelerator (PPA)
- ESP32-C6 as Wi-Fi 6 co-processor (SDIO, esp_hosted), 2.4 GHz
- 5" IPS panel 720×1280 (MIPI-DSI), capacitive touch (GT911)
- ES8311 audio codec with speaker, microSD slot, LiPo connector

Up to 1.3 the desktop is drawn at 640×360 and doubled to fill the panel in landscape. From 1.4 it is drawn at the full 1280×720, and the panel runs at 66 Hz. A 3D-printable case is in [`esp32/gehaeuse/`](esp32/gehaeuse/).

</details>

<details>
<summary>Guition JC4880P443C_I_W</summary>

- ESP32-P4 (tested with chip revision v1.0), 32 MB PSRAM, 16 MB flash
- ESP32-C6 as Wi-Fi co-processor (SDIO, esp_hosted), 2.4 GHz
- 4.3" IPS panel 480×800 (MIPI-DSI, ST7701), capacitive touch (GT911)
- ES8311 audio codec, microSD slot
- Log and flashing over the P4's USB port (USB Serial/JTAG)

Up to 1.3 the same 640×360 desktop is enlarged to 800×450, with a thin black bar above and below. From 1.4 it is drawn at the full 800×480 of the panel, which runs at 60 Hz.

</details>

<details>
<summary>Waveshare ESP32-P4-WIFI6-Touch-LCD-X (experimental)</summary>

Waveshare ESP32-P4-WIFI6-Touch-LCD-X ([documentation](https://docs.waveshare.com/ESP32-P4-WIFI6-Touch-LCD-X)):

- ESP32-P4, dual-core RISC-V (360 MHz on chip revision v1.x, 400 MHz on v3.x), 32 MB PSRAM, 32 MB flash, hardware JPEG decoder, 2D accelerator (PPA)
- ESP32-C6 as Wi-Fi 6 co-processor (SDIO, esp_hosted)
- 10.1" IPS panel 800×1280 (MIPI-DSI), capacitive touch (GT9271)
- ES8311 audio codec with speaker, microSD slot, LiPo connector

The experimental native-resolution profile renders at the full panel resolution;
see the [firmware README](esp32/firmware/README.md).
A 3D-printable desktop stand is in [Design files for the stand](esp32/Touch-X_10.1_stand/).

</details>

## Features

ESP32-OS re-implements the KolibriOS system functions in Rust instead of emulating x86. Original KolibriOS C programs are compiled for the RISC-V CPU and run unchanged. On top of that run a touch desktop, system programs, the NetSurf web browser and four full-screen games.

<details>
<summary>Everything that works, by area</summary>

| Area | What works |
|---|---|
| Kernel | KolibriOS system functions in Rust, one heap per program, crash isolation with error dialog, compositor with dirty rectangles, two firmware slots with automatic rollback |
| KolibriOS programs | Original C programs: the clayer samples unchanged, PasswordGen and TinyHashView with an adapted window layout; native box_lib, libimg, proc_lib, libini, network |
| Desktop | Icons, taskbar with Wi-Fi signal and clock, optional memory indicator, start menu, tap, long press, swipe and pinch, on-screen keyboard (Swiss German, US; from 1.4 accents on hold, moving the cursor by swiping the space bar and capital letters at the start of a sentence), English and German interface, first-run wizard |
| Programs | File manager (microSD and internal flash), image viewer (JPEG in hardware, PNG, GIF, BMP, from 1.4 also WebP; phone photos up to 48 megapixels), PDF viewer, settings, notes, calculator, unit converter, paint, clock with alarm (from 1.4 by weekday and with snooze), timer and stopwatch, calendar with reminders (from 1.4 appointments can be changed and moved), weather (Open-Meteo, 5-day forecast, from 1.4 with a curve for each day, no API key), music player (MP3, WAV, Ogg, MIDI, from 1.4 also AAC), app store (remove and reinstall games and programs), password generator, checksums, task manager, screenshot tool, console with the KolibriOS shell (pipes, redirection) |
| Storage apps | Native `.eapp` windowed programs written in Rust (`no_std`) or C, loaded from internal storage or microSD, with touch events and app-local files; [SDKs and counter examples](esp32/apps/README.md). Trusted code only; requires opt-in `-NativeApps` firmware. Rust counter verified from internal storage on LCD-X revision 3.2; microSD execution is not yet hardware-verified. |
| Internet and network | Internet radio (MP3, from 1.4 also AAC), news (RSS and Atom), remote control and file transfer from a browser on your PC or phone, network tools (from 1.4 with a speed test), Wi-Fi analyser (from 1.4 with a map), Wake-on-LAN, Meshtastic (beta, needs a LoRa module) |
| Privacy and backup | Lock screen with PIN, backup on the microSD card by hand or automatically, from 1.4 erasing everything before you give the device away |
| Wi-Fi 6 | Via the ESP32-C6 (2.4 GHz): scan and connect by touch, remembered networks, time via NTP |
| Browser | NetSurf 3.11, HTTPS with certificate check, tabs, bookmarks, history, downloads, zoom, forms, JavaScript (QuickJS-ng: DOM, events, timers, fetch, cookies, localStorage), from 1.4 also SVG and WebP pictures |
| All games | Pudding Panic and Cube World (in 1.3 still called Pudding-Panik and Würfelwelt), Doom, Quake, started from the desktop; Number Slide, Mine Field, Sudoku, Four in a Row, Snake, Pairs, Solitaire and Chess (in a window) |
| Updates | Firmware update over Wi-Fi from GitHub releases with SHA-256 check and rollback; tested on the board, for example from 1.3 to 1.4 ([log](docs/nachweise/v14/update_guition_1.3_auf_1.4.txt), German) |

</details>

In Settings → Display, enable **Taskbar memory** to show free system PSRAM
(`SYS`) and unallocated program-pool space (`POOL`) in MiB. `--` means a
value is unavailable. The pool figure excludes free space inside running
programs; fragmentation can prevent an allocation even when the total fits.

In Settings → System, switch **Browser** off and restart to disable the
built-in browser and cap the shared program pool at 12 MiB. This leaves more
PSRAM available to the system, but less reserved space for other programs;
the actual saving depends on the board and available memory. Turn it back on
and restart to restore the normal pool. The browser remains in the firmware.

### New in 1.4

Unless noted otherwise, this needs the style *Liquid Glass* or *Plain* (Settings > Personalise). All details are in the [changelog](CHANGELOG.md).

<details>
<summary>Changes in 1.4</summary>

- **Sharp:** text, icons, wallpapers and windows use every pixel of the display, 1280×720 on the Waveshare and 800×480 on the Guition. Before, a picture of 640×360 was enlarged. The black bars on the Guition are gone. This applies to every style; *KolibriOS* keeps its pixel look
- **Smoother:** the Waveshare display runs at 66 instead of 55 Hz, and opening, dragging and scrolling keep up with it far better on both boards, in every style ([measured](#measured)). The start menu is drawn in advance and opens at once
- **New look, your choice:** *Liquid Glass* (clear glass panels over the wallpaper, smooth fonts), *Plain*, or *KolibriOS* as before (the default); light or dark, accent colours (or automatic, matching the wallpaper), wallpapers, seven icon sets and animations in Settings > Personalise

  ![Three looks: KolibriOS (default), Liquid Glass light and dark, each with desktop and start menu (rendered on a PC from the same code)](docs/images/styles.png)

- **Readable on any wallpaper**, your own photos too: over dark places the glass turns dark and the text white
- **Glass island:** music, radio, a running timer or a file transfer in the background shows as a pill in the taskbar; tap it for pause, next and stop
- **Clock:** a timer with a ring, quick choice from 1 to 30 minutes and repeat; an alarm by weekday or just once, with *Snooze*
- **Time zone** in the settings and in the first-run setup, with summer time (every style)
- **Erase this device** before you give it away: *Settings → Updates*, in the style KolibriOS *Settings → System*
- **microSD card while running:** insert it at any time, then open *Settings → Storage* (every style)
- **Hidden Wi-Fi networks** can be entered by name (every style)
- **Browser** (every style): SVG and WebP pictures, faster pages because connections stay open, your bookmarks on the start page, progress for downloads, and dark versions of pages that have one
- **Calendar:** tap an appointment to change it or move it to another day (every style)
- **Keyboard:** sentences start with a capital letter by themselves; hold a letter for its accents, swipe on the space bar to move the cursor
- **App overview:** swipe up from the taskbar to see all open windows side by side

  ![App overview with four windows, and the glass island as a card with a running timer (rendered on a PC from the same code)](docs/images/overview_island.png)

- **One window per program:** tapping an open program brings it to the front; press and hold it in the taskbar for a second window or to close it
- **Wi-Fi map:** draw your walls, walk around and tap where you stand; the map shows where the signal is good or weak
- **More widgets:** the next appointment, a month sheet, your last note and a photo; when there is no room they form a stack, swipe on it to see the next one
- **Folders on the desktop:** when arranging, drag one icon onto the middle of another; press and hold a program in the start menu to put it on the desktop or take it off
- **Pictures:** thumbnails of all photos, drawings and screenshots; set any of them as wallpaper from its menu. Files shows small previews too. A double tap zooms in, also in PDF files (every style)

  ![Desktop with clock, month and battery widgets, two of them stacks with dots, and the gallery with sample pictures (rendered on a PC from the same code)](docs/images/widgets_gallery.png)

- **Notifications** stay in a list in the quick settings, with a dot at the clock while something is unread
- **Lock screen clocks:** six to choose from, including hands, a ring of minutes and the time in words
- **Swipe back:** in from the left edge, one level back, also in the browser
- **Speed test** in the network tools: download, upload and response time of your internet connection
- **Music** with title, artist and cover, a bar to skip within a track, and a widget for the desktop
- **Notes** that save themselves, with the first words of every note in the list; press and hold a word to select, copy and paste
- **Files:** select several at once, copy with progress and *Cancel*, one recycle bin for microSD card and internal storage
- **Games** go on where you left off, Doom and Quake too
- **Search** for programs, settings, notes, appointments and files, also with everyday words; and it calculates too
- **User guide on your phone:** *Info* shows a QR code that opens it
- **Wi-Fi files** also creates folders in the browser, and renames and deletes (into the recycle bin if the card has a folder `ESP32-OS`) once you allow it on the device. With a microSD card inserted you see the card, without one your own folders in the internal storage
- **Room temperature** and humidity in Weather, with an SHT3x sensor on the I²C pins (tried by erni4711 on the 10.1-inch board); free memory in the taskbar as an option (both ideas by erni4711)

</details>

### New in 1.3

<details>
<summary>Changes in 1.3</summary>

- **Remote control:** a browser on a PC or phone in the same Wi-Fi shows the screen and controls the device with mouse, finger and keyboard (random key in the address, QR code; not encrypted, so for your own Wi-Fi only)
- **Wi-Fi files:** upload to and download from the microSD card in the browser, with progress and QR code
- **Backup on the microSD card:** settings, appointments, wallpaper, bookmarks and saved games (notes and your own files only from 1.4); restore from the settings or the first-run setup (never included: Wi-Fi passwords, PIN, cookies, browser history)
- **Photo frame:** the always-on display can show photos from the microSD card
- **Settings survive** a reset or power cut in the middle of a save (journal for the internal storage)
- **Internet radio:** MP3 stations over HTTP with title display and automatic reconnect
- **Lock screen** with PIN, always-on clock and lock after a set time; **dark mode**; **desktop widgets** and free arrangement of the icons; search in the start menu
- **News** (RSS and Atom), calendar appointments with reminder, Wake-on-LAN, Wi-Fi analyser, network tools, chess
- **Meshtastic (beta):** needs an SX1262 LoRa module; tested against an emulated chip only, not over the air
- **Battery level** on the Waveshare without soldering
- The OS image is about 390 KB smaller than 1.2 (Guition: 89 % instead of 96 % of its slot)

</details>

## Measured

On real boards. Unless noted otherwise: Waveshare, chip revision v1.x, 360 MHz, release 1.3 or earlier. Rows marked *1.4* were measured with the last builds before the release of 1.4.

| | Value | Evidence |
|---|---|---|
| Power-on to desktop | 3.5 s with a microSD card, about 6.5 s without (the Waveshare waits 3 s for one); Guition 2.9 s | [o4_1_apps_log.txt](docs/nachweise/o4/o4_1_apps_log.txt), [starttest_release_v1.3.txt](docs/nachweise/v13/starttest_release_v1.3.txt) |
| Power-on to desktop, *1.4* | 2.6 s (Waveshare) and 2.1 s (Guition). From the start screen to the desktop it takes 0.66 s and 0.52 s | [start_entwicklungsstand.txt](docs/nachweise/v14/start_entwicklungsstand.txt) |
| Display, *1.4* | 1280×720 at 66.1 Hz (Waveshare), 800×480 at 60.5 Hz (Guition) | [h1/](docs/nachweise/h1/) |
| Smooth movement, *1.4* | Dropped pictures while opening, dragging and scrolling, automatic run with about 150 movements: Guition 0 of 5,015, Waveshare 1 of 6,844 | [Guition](docs/nachweise/h3/guition_vergleich.md), [Waveshare](docs/nachweise/h3/waveshare_vergleich.md) (German, before and after) |
| Browser scrolling | 32 frames/s (Wikipedia article) | [o1_scroll_log.txt](docs/nachweise/o1/o1_scroll_log.txt) |
| PDF page (A4 with photo, text, shapes) | 0.24 s | [z1_board_log.txt](docs/nachweise/z1/z1_board_log.txt) |
| Games | Pudding Panic 55, Doom 55 (the limit of the display before 1.4), Cube World 27.6, Quake 27.5 frames/s | [o4/](docs/nachweise/o4/) |
| Games, *1.4* | Waveshare: Pudding Panic 55, Doom 55, Cube World 33, Quake 33 frames/s. Guition: Pudding Panic 60, Doom 60, Cube World 30, Quake 30 frames/s. 3D scenes at 640×360 and 640×384, Doom and Quake in their own 320×200 and 320×240 | [spiele.txt](docs/nachweise/v14/spiele.txt) (German) |
| Wi-Fi throughput (TCP) | 11.6 Mbit/s to the board, 9.8 Mbit/s from the board | [w8_durchsatz.txt](docs/nachweise/w8_durchsatz.txt) |
| Endurance | 40 + 35 min with release 1.3 on the Guition (34 programs, menu, browser; 928 program starts): 0 crashes, 0 resets, internal RAM stable (197 → 204 KB) | [dauerlauf_guition_v1.3.txt](docs/nachweise/v13/dauerlauf_guition_v1.3.txt) |
| Stress test, *1.4* | 30 min on both boards at the same time, programs opened, dragged and closed without a pause: 0 crashes, 0 resets, no memory lost | [Waveshare](docs/nachweise/v14/stress_waveshare.txt), [Guition](docs/nachweise/v14/stress_guition.txt) (German) |

## Limitations

- Wi-Fi passwords are stored unencrypted in flash (no flash encryption, no eFuses).
- The browser has 10.5 MB of memory (12.5 MB on the Guition). Large web applications do not load; some web APIs are missing. Files cannot be uploaded to web pages.
- The PDF viewer draws embedded TrueType, CFF and Type 1 fonts and CCITT fax images and opens files up to 2 GB (over 4 MB read in blocks); JBIG2 and JPEG 2000 images are shown as a grey placeholder.
- The browser lays out grids in a simplified way: rows are as high as their content (no `grid-template-rows`). There are no animations (transitions jump to their end state), and a box shows only one of its shadows. SVG pictures appear without text, filters and masks. Very long pages are cut off.
- The image viewer scales large JPEG and PNG photos down while decoding (JPEG by 1/2, 1/4 or 1/8). A 12-megapixel phone photo opens in 5.9 s, a 48-megapixel image in 11.4 s; 39 to 45 % of that is reading the microSD card ([p2g_messung.txt](docs/nachweise/p2_gross/p2g_messung.txt)). Since 1.4 large progressive JPEG, GIF and BMP files are scaled down too: on the Guition a progressive JPEG with 48 megapixels opens in 3.2 s, a GIF or BMP with 12 megapixels in under 3 s ([measurement](docs/nachweise/v14/grosse_bilder_guition.txt)). Long GIF animations are decoded picture by picture; when the whole picture changes every time, the Guition manages about 10 pictures per second at 480 × 270.
- All programs share one address space. A faulty program is stopped and reported, but can still disturb the system.
- AAC in Radio and Music means AAC-LC in mono or stereo. Stations in HE-AAC play without their highest tones (only the AAC-LC core is decoded, SBR is skipped), HE-AAC v2 also in mono. AAC files show neither artist nor cover.
- No battery gauge chip and no camera module on the boards. The Waveshare measures its battery voltage itself since 1.3 (the charging state is not visible to the software).
- Release images combine GPL-2.0 code (NetSurf, KolibriOS) with Apache-2.0 code (ESP-IDF). Whether binaries may be distributed in this combination has not been settled; the source code is not affected.
- Guition: the microSD slot was tested by the contributor of this board, not by the maintainer. Doom and Quake were measured there without a card, with a test build that reads the game files from free flash.

Full list with reasons: [`docs/development/PLAN.md`](docs/development/PLAN.md), section "Abweichungen" (German).

## Building

```sh
git clone https://github.com/TheUnkn0wnC0DE/ESP32-OS.git
cd ESP32-OS
```

### macOS or Linux (Guition and Waveshare 4.3-inch and 5-inch boards)

<details>
<summary>Requirements and commands</summary>

Requirements: Git, Python 3 with Pillow, perl, [rustup](https://rustup.rs), LLVM (`brew install llvm` on macOS) and `cargo install ldproxy espflash --locked`. ESP-IDF 5.5 is downloaded on the first build. Tried on macOS only.

On Linux the port is usually `/dev/ttyACM0` (`ls /dev/ttyACM* /dev/ttyUSB*` shows it). Packages on Debian or Ubuntu (not tested): `sudo apt install git perl clang libclang-dev python3-venv python3-pil pkg-config libudev-dev`.

```sh
cd esp32/firmware
./build_flash.sh --board guition                                # build all images
./build_flash.sh --board guition --port /dev/cu.usbmodem101     # build and flash
./build_flash.sh --board guition --release <version>            # Guition release files (publishes nothing)
```

Use `--board waveshare` for the 5-inch Waveshare (v1.x) or `--board waveshare-43` for the 4.3-inch Waveshare (v3.x). `<version>` must match `VERSION` in `esp32/desktop/src/shell.rs`. Flashing replaces the firmware and partition table on the board. Doom and Quake also need their game data on a microSD card.

</details>

### Windows (both boards)

<details>
<summary>Requirements and commands</summary>

Requirements (Windows, PowerShell):

- [Git for Windows](https://git-scm.com) in its default folder (it brings the Perl that the browser sources need)
- Python 3 with Pillow (`pip install pillow`)
- [rustup](https://rustup.rs) with the Visual Studio C++ build tools that its installer offers
- LLVM in its default folder (`winget install LLVM.LLVM`)
- `cargo install ldproxy espflash --locked`
- a free drive letter `O:` for the 5-inch Waveshare and Guition builds; LCD-X builds use isolated short build directories without changing drive mappings

The Rust toolchain is pinned in `esp32/firmware/rust-toolchain.toml` and installed on the first build, and so is ESP-IDF 5.5 (1 to 2 GB). Run all commands in the folder of the repository.

1. Build all images (add `-Board guition` for the Guition). The first build also fetches the browser sources (NetSurf, QuickJS-ng, zlib; SHA-256 checked, stored in `C:\ns`):
   ```powershell
   powershell -ExecutionPolicy Bypass -File esp32\firmware\bauen_flashen.ps1 -NurBauen
   ```
   The default profile is for chip revision v1.x. For v3.x (Waveshare only, not tested on the 5-inch board), add `-ChipRevision rev3_x` here and when flashing.
2. Flash (use your COM port; again with `-Board guition` for the Guition):
   ```powershell
   powershell -ExecutionPolicy Bypass -File esp32\firmware\bauen_flashen.ps1 -Port COM3
   ```
   An experimental Waveshare LCD-X 10.1-inch build is available with
   `-Board waveshare-lcd-x -Nur esp32os -NurBauen`; desktop and touch have
   been checked on one board. Standard release images are not compatible.
   An optional SHT3x-D at I²C address `0x44` on SDA GPIO7 / SCL GPIO8
   provides indoor readings in Weather, including offline. Power off before
   wiring; see the firmware README for electrical precautions. Sensor support
   has not yet been verified on hardware.
   For an LCD-X with v3.x, add `-ChipRevision rev3_x` to its build command;
   this uses a separate build directory.
3. Optional game data for local use: `python esp32\doom\wad\holen.py` and `python esp32\quake\pak\holen.py` (needs [7-Zip](https://www.7-zip.org)). Then copy `esp32\doom\wad\DOOM1.WAD` to `ESP32-OS/doom/` and `esp32\quake\pak\pak0.pak` to `ESP32-OS/quake/` on the microSD card.

</details>

<details>
<summary>Tests and release files</summary>

PC tests (Git Bash): `bash esp32/werkzeuge/alle_tests.sh`. They need the browser sources: build the firmware once, or run `python esp32\netsurf\werkzeuge\quellen_holen.py`. They also run in 32 bits like the board; install that target once with `rustup target add i686-pc-windows-msvc`. The release files of both boards are built with `powershell -ExecutionPolicy Bypass -File esp32\firmware\release_paket.ps1 -Version <version>` (must match `VERSION` in `esp32/desktop/src/shell.rs`; publishes nothing).

</details>

## Repository layout

| Path | Content |
|---|---|
| [`esp32/`](esp32/) | ESP32-OS source: kernel, KolibriOS layer, desktop, browser, games, firmware |
| [`spatz/`](spatz/) | software 3D engine used by the games |
| [`docs/`](docs/) | images, release notes, evidence, development documents |
| [`LICENSES/`](LICENSES/) | license texts of all third-party components |

## License

ESP32-OS is licensed under the GNU General Public License v2.0 ([`LICENSE`](LICENSE)). The `spatz` crate is MIT OR Apache-2.0; built into the firmware it is part of the GPL-2.0 work. Third-party components and their licenses are listed in [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md). Doom and Quake game data are not included.

## Press

- Featured in [Waveshare's official ESP32-P4-WIFI6-Touch-LCD-5 docs](https://docs.waveshare.com/ESP32-P4-WIFI6-Touch-LCD-5/Resources-And-Documents) (Community Showcase)
- [Adafruit Blog](https://blog.adafruit.com/2026/11/30/esp32-os-a-little-desktop-os-for-the-esp32-p4-with-a-browser-doom-and-quake/), 30 November 2026
- [GadgetReactor](https://www.gadgetreactor.com/2026/11/esp32-p4-desktop-os/), 30 November 2026
- [XDA Developers](https://www.xda-developers.com/someone-used-claude-code-to-make-a-kolibrios-compatible-os-that-runs-off-an-esp32-p4/), 25 November 2026

Project pages: [Hackster.io](https://www.hackster.io/theunkn0wnc0de/esp32-os-a-desktop-os-for-the-esp32-p4-touch-board-9f79d9), [Hackaday.io](https://hackaday.io/project/207491)

## Support ESP32-OS

ESP32-OS is free and open source (GPL-2.0), and it will stay that way: no paid version, no features behind a paywall. If you'd like to support it, you can leave a tip on Ko-fi. It goes into test hardware (more boards and displays to try things on) and time for new features and fixes.

<a href="https://ko-fi.com/theunknowncode"><img src="https://ko-fi.com/img/githubbutton_sm.svg" alt="Support ESP32-OS on Ko-fi" /></a>

Tips are entirely optional. Bug reports, testing on your own board and pull requests help just as much.

## Credits

- [KolibriOS](https://kolibrios.org): system function interface, C programs, libraries, skin, fonts and icons
- [NetSurf](https://www.netsurf-browser.org): web browser
- [QuickJS-ng](https://github.com/quickjs-ng/quickjs): JavaScript engine
- [doomgeneric](https://github.com/ozkl/doomgeneric): Doom port
- [quakegeneric](https://github.com/erysdren/quakegeneric): Quake port

ESP32-OS was developed with Claude Code.

Follow the progress on TikTok: [@The_Unknown_Coder](https://www.tiktok.com/@The_Unknown_Coder)
