# User guide

[Deutsch](anleitung.md)

This guide takes you from an empty board to everyday use. It describes version **1.4**, which is not released yet, in the styles *Liquid Glass* and *Plain*. What is different in the style *KolibriOS* is listed [below](#the-style-kolibrios). Version 1.3 looks like that style and does not have everything described here; what is new in 1.4 is in the [README](../README.md#new-in-14).

[Install](#install) · [First start](#first-start) · [Find your way around](#find-your-way-around) · [Make it yours](#make-it-yours) · [Programs](#programs) · [Files and the microSD card](#files-and-the-microsd-card) · [Back up your data](#back-up-your-data) · [Lock and sleep](#lock-and-sleep) · [Update](#update) · [Start over or go back](#start-over-or-go-back) · [If something goes wrong](#if-something-goes-wrong)

## Install

You need one of the two boards, a USB **data** cable (some cables only charge), and Chrome or Edge on a computer. Firefox 151 or later should work too, but has not been tried with ESP32-OS yet.

| Board | Port to connect |
|---|---|
| Waveshare ESP32-P4-WIFI6-Touch-LCD-5 | the USB-C port marked *USB TO UART*; on the computer it is called *USB-Enhanced-SERIAL CH343* or *USB Single Serial* |
| Guition JC4880P443C_I_W | the port that shows up on the computer as *USB JTAG/serial debug unit* |

Check the full name of your board: other ESP32-P4 boards are not supported, even if they look similar. The chip must have revision v1.x. You can only read the revision from the connected board (`espflash board-info`), so ask the seller before you buy.

1. Connect the board to the computer.
2. Open the [web flasher](https://theunkn0wnc0de.github.io/ESP32-OS/) and choose your board. Click *Connect*, pick the port of the board and click *Install ESP32-OS*. Leave *Erase device* unticked (it deletes everything on the internal storage), click *Next*, then *Install*. This takes a few minutes; leave the cable plugged in.
3. Press **RESET** on the board.

The installation replaces whatever was on the board. If you may want the original firmware back, [save it first](#save-the-original-firmware).

**A microSD card is optional.** You need one for Doom and Quake and for backups, and it gives you room for music and photos. On the Guition it is especially useful: its internal storage has only 768 KB, shared with the settings and saved games; the Waveshare has 16 MB. The card must be formatted as **FAT32**. Cards with 64 GB or more usually come as exFAT, which the device cannot read; Windows often offers FAT32 only up to 32 GB, so a larger card may need a separate formatting tool.

## First start

The device asks a few questions, one per page. You can change every answer later in *Settings*.

1. **Language:** English or German. If a card with a backup is inserted, you can restore it here.
2. **Look:** the style, and light, dark or automatic. *KolibriOS* is preselected; this guide describes *Liquid Glass* and *Plain*.
3. **Keyboard:** Swiss German or US layout.
4. **Wi-Fi:** tap your network and type the password. *Skip* works too. The device only sees 2.4 GHz networks.
5. **Time zone:** choose a city in your zone. Summer time is taken care of.
6. **Date and time:** with Wi-Fi the clock sets itself.

## Find your way around

| Do this | And this happens |
|---|---|
| Tap | opens, selects, presses |
| Press and hold | opens a menu, like a right click; tap beside it to close it |
| Swipe | scrolls, or turns the page in the calendar, in pictures and in PDF files |
| Swipe in from the left edge | goes one level back |
| Swipe up from the taskbar | shows all open windows; tap one, or swipe it up to close it |
| Drag the title bar | moves the window |
| Tap the cross or the dash at the top right of a window | closes it or puts it away into the taskbar |
| Double tap on the title bar | makes the window fill the screen, or small again |
| Two fingers apart or together | zooms in pictures, PDF files and the browser |
| Double tap in a picture or PDF file | zooms in at that spot; another double tap goes back |

**Start menu.** The round button at the bottom left opens it. It shows the main programs, and on the right the folders *Games*, *More* (with the folder *Network*) and *System*. The field at the top searches programs, settings, notes, appointments and files. Everyday words work too: *photos* finds *Pictures*. It also calculates: type `12*7`.

**Taskbar.** Next to the start button are the open programs. A tap brings one to the front, a second tap puts it away. Press and hold a program there for a second window or to close it. In the middle, a pill shows music, radio, a running timer or a file transfer; tap it for its buttons. On the right:

- the keyboard symbol shows or hides the on-screen keyboard; if no window is showing, it opens the search
- a tap on Wi-Fi or battery opens the quick settings: Wi-Fi, light or dark, lock, sleep, brightness, volume and the last notifications
- a tap on the clock opens the calendar, or the notifications while a dot shows that something is new
- pressing and holding the clock takes a screenshot

**Keyboard.** It opens by itself when you tap a text field. Hold a letter for its accents, tap shift twice for capital letters only, and swipe on the space bar to move the cursor. Sentences start with a capital letter by themselves; you can switch that off with *Settings → Touch & keys → Capitalise sentences*.

**Restart:** *Start → System → Restart*. The *Task manager* is there too, in case a program hangs.

**Tiny buttons** in old programs are easier to hit with *Start → System → Touchpad on*: your finger then moves a pointer, and a tap clicks there. Holding is a right click, tapping and touching again at once drags, and two fingers scroll. *Start → System → Touchpad off* switches it off.

## Make it yours

**Look:** in *Settings → Personalise* you choose the style, light or dark, the accent colour, the icons and the wallpaper. *Automatic* is dark from 7 pm to 7 am.

**Your own wallpaper:** *Settings → Personalise → Own picture*. Or open a picture in *Files*, tap the three dots and choose *Set as wallpaper*.

**Desktop:** press and hold a free spot and choose *Arrange desktop*. Drag icons and widgets where you want them. One icon dropped on the middle of another makes a folder. Tap to finish. To put a program on the desktop or take it off, press and hold it in the start menu.

**Widgets:** clock, weather, battery, alarm, next appointment, month, note, photo, and music and radio. Switch them on and off in *Settings → Personalise*. If there is no room for all, some lie behind others: dots on the widget show how many, and a swipe up shows the next one. The battery widget is only offered if the board can measure its battery, like the Waveshare.

**Weather for your place:** *Settings → Personalise → Place for the weather*.

## Programs

| Program | What it does |
|---|---|
| Files | Your files on the card and in the internal storage. A tap opens pictures, music, PDF and text files with the right program. Press and hold a file to rename or delete it. To copy or move it, choose *Copy* or *Cut* there, open the other folder and tap *Paste*. *Select* picks several files. |
| Notes | Your notes save themselves and are named after their first line. The one you edited last is at the top. Press and hold a note to delete it, or a word in the text to select, copy and paste. |
| Clock | Clock, alarm, timer and stopwatch. Choose weekdays for the alarm, or none for once. *Snooze* gives you 10 minutes; if nobody is there, the alarm snoozes up to three times by itself. It also rings while the device sleeps. In a full-screen game the device saves the game, returns to the desktop and rings there (Doom and Quake need their new version for this). |
| Calendar | Tap a day, then *+* for an appointment. The reminder comes at the start, 15 minutes, an hour or a day before, or not at all. Tap an appointment to change its title, time or reminder, or to move it to another day. |
| Weather | The weather now and a forecast for five days. Tap a day for its temperature curve. Needs no account. |
| Music | MP3, AAC (.aac, .m4a), WAV, Ogg and MIDI. Drag the bar to skip within a track. |
| Radio | Internet radio in MP3 and AAC. Four stations are preset, and you can add your own. |
| News | Up to four RSS or Atom feeds. |
| Browser | Web pages with tabs, bookmarks (the star), history and downloads. Very long pages are cut off, and a message says so. Very large web applications do not load. Hold a word to copy it; for more text, hold briefly and then drag across it. If a page does not work or its pictures are missing, choose *Load without JavaScript* in the menu with the three dots. Downloads are in *Files*, internal storage, folder *Downloads*. Uploading a file to a web page is not possible. |
| Paint | Draw with your finger; saves as PNG. A drawing you have not saved yet is still there after a power cut. |
| Calculator, Unit converter | The calculator copies the result when you tap the display. |
| Pictures | All photos, drawings and screenshots (JPEG, PNG, GIF, BMP and WebP). Press and hold one to set it as wallpaper or delete it. |
| PDF viewer | Tap the page number to jump to a page or to find text: type a word instead of a number. *OK* once more shows the next place. A file opens where you stopped reading. |
| App store | Removes and installs games and small programs. Doom and Quake are downloaded; the others are only hidden and shown again. |
| Info | Device, version and free memory. *User guide* shows a QR code that opens this guide on your phone. |
| Task manager | Shows the running programs and how much memory they use. *End program* closes one that hangs; it can save its work first if it still answers. |

In *Start → More* you also find *Unit converter*, *Passwords* (makes strong passwords, does not store them), *Checksums*, *Console*, the *PDF viewer* and a few small examples.

In *Start → More → Network*:

| Program | What it does |
|---|---|
| Wi-Fi files | [Copies files](#copy-files-without-a-cable) between the device and a PC or phone, in the browser. |
| Remote control | Shows the screen in a browser in the same Wi-Fi, where you can use it with mouse, finger and keyboard. A right click is the same as holding. You can put the window away meanwhile. One browser at a time: the last one to connect takes over. |
| Wi-Fi analyser | Shows which channels are busy, and draws a map of the signal in your rooms. |
| Network tools | Connection, ping, devices, ports and a speed test (up to 60 MB of data). |
| Wake-on-LAN | Wakes up to five computers. |
| Meshtastic (beta) | Messages by radio, only with an SX1262 LoRa module on the Waveshare, for the European 868 MHz band. Not tried over the air yet. |

**Games.** Number Slide, Mine Field, Sudoku, Four in a Row, Snake, Pairs, Solitaire and Chess run in a window. Pudding Panic, Cube World, Doom and Quake fill the screen: open programs save and close first, and you get back to the desktop with the round button with the house at the top left (in Pudding Panic with the last entry of its main menu, *To the desktop*). Doom and Quake need their game file on the card, see below.

## Files and the microSD card

You can insert the card at any time. Then open *Settings → Storage*: the device looks for it; if needed, tap *Look for the card*. Unplug the device before you take the card out.

Put your files into these folders. Create the folders yourself if they do not exist yet:

| Folder on the card | For |
|---|---|
| `ESP32-OS/Musik`, `Musik` or `Music` | music |
| `ESP32-OS/Fotos`, `Fotos`, `Bilder`, `Pictures` or `DCIM` | photos, also for the photo widget and the lock screen |
| `ESP32-OS/doom/` | `DOOM1.WAD` (shareware 1.9) |
| `ESP32-OS/quake/` | `pak0.pak` (shareware 1.06) |

The two game files are free shareware from id Software, but not included. `DOOM1.WAD` is in the Debian package `doom-wad-shareware`, `pak0.pak` in the archive `quake106.zip`: open it with 7-Zip, then open the file `resource.1` in it the same way. If you have the source code and Python, `esp32/doom/wad/holen.py` and `esp32/quake/pak/holen.py` download and check both files.

Created by the device: `ESP32-OS/Notizen` (notes), `ESP32-OS/Sicherung` (backup), `Zeichnungen` (drawings) and `Screenshots`. *Files* shows the names in your language. Without a card, notes, drawings, screenshots and music are in the internal storage.

**Deleted files** go to the recycle bin in *Files*. On the card this only works if it has a folder `ESP32-OS`; otherwise they are deleted for good. The question before deleting tells you.

### Copy files without a cable

1. Open *Start → More → Network → Wi-Fi files*.
2. On a PC or phone in the same Wi-Fi, open the address on the screen, or scan the QR code.
3. Open a folder in the browser, then download files or upload your own.

With a microSD card inserted you see the card; without one, your own folders in the internal storage (music, photos, documents, notes, drawings, screenshots, downloads). To get a download while a card is inserted, first copy it to the card with *Files*.

Renaming and deleting only work after you switch on *Allow rename and delete* on the device. Access ends when you close the window. The connection is not encrypted, so use it in your own Wi-Fi only. The same goes for *Remote control*.

## Back up your data

*Settings → Storage → Back up now* writes a backup to the microSD card. With *Back up automatically* the device does it by itself, first five minutes after switching on and then every six hours, if something has changed. The previous backup is kept.

| In the backup | Not in the backup |
|---|---|
| settings, wallpaper, bookmarks | Wi-Fi passwords, PIN |
| appointments, the Wi-Fi map | cookies and history of the browser |
| notes, drawings, screenshots, photos, documents and music from the internal storage | downloads, files larger than 4 MB, files in subfolders, anything beyond 500 files |
| saved games and Cube World | |

Copy other files to the card with *Files*, or to your PC with *Wi-Fi files*. With a card inserted, drawings and screenshots are saved on it. Browser downloads always stay in the internal storage, and so do notes if you already had some there or the card has no folder `ESP32-OS`.

To restore: *Settings → Storage → Restore*, then tap again. This replaces the settings, appointments and saved games, keeps your notes and files that are still there, and restarts the device. In the first-run setup you can restore on the first page. Then type your Wi-Fi password again.

## Lock and sleep

All of this is in *Settings → Lock & power*.

- **Lock after** some time without touch, or at once with *Lock* in the start menu. With **Set a PIN** (4 to 8 digits) only you can unlock. Keep the PIN safe: nobody can look it up, and without it you have to [install again](#start-over-or-go-back).
- **Always-on display:** instead of going dark, the screen dimly shows the clock, or your photos. It then never sleeps.
- **Screen off after** and **Sleep after** save power. A touch wakes the device. Programs keep running while it sleeps, so music goes on and the alarm rings.

On the Waveshare a notification tells you when the battery is below 20 % and again below 10 %.

There is no button for switching off. You can unplug the device; what you have saved stays. Close programs first if you are writing something. After a power cut without Wi-Fi the clock is behind; set it in *Settings → Date & time*.

## Update

1. Make a [backup](#back-up-your-data). It is not required, but it is good to have.
2. Open *Settings → Updates* (in 1.3 and in the style KolibriOS: *Settings → System*) and tap *Check for updates*, then the *Install* button with the new number. The device needs Wi-Fi.
3. Tap *Restart now*.

Settings, files, saved games and Wi-Fi networks stay. Every update is checked before it is used, and if the new version does not start, the previous one comes back by itself.

After updating from 1.3, choose your time zone in *Settings → Date & time* if the clock is wrong, and a new look in *Settings → Personalise* if you like.

Doom and Quake are not part of this update. If the *App store* shows *New version available* at a game, tap *Update* there. (In the style *KolibriOS* and up to version 1.3: *Remove* twice, then *Install*.) Your saved games stay.

You can also update with the [web flasher](https://theunkn0wnc0de.github.io/ESP32-OS/). Leave *Erase device* unticked: ticking it deletes everything on the internal storage. A Guition with version 1.0.x has to be updated this way once, and loses its settings that one time.

## Start over or go back

**Erase everything of yours,** for example before you give the device away: *Settings → Updates → Erase this device*. This deletes settings, notes, appointments, pictures, saved games, Wi-Fi passwords and the PIN. Game files for Doom and Quake in the internal storage stay. The microSD card stays as it is, so take it out. If you have set a PIN, the device asks for it first.

**Install again:** use the web flasher and tick *Erase device*. This is also the way if you forgot the PIN.

### Save the original firmware

This only works *before* the first installation, with the program espflash. Download the file for your system from the [releases of espflash](https://github.com/esp-rs/espflash/releases), unpack it and open a terminal in that folder (in PowerShell type `.\espflash` instead of `espflash`). It reads the whole memory and takes several minutes:

```powershell
espflash read-flash --baud 921600 0 0x2000000 original.bin   # Waveshare (32 MB)
espflash read-flash --baud 921600 0 0x1000000 original.bin   # Guition (16 MB)
```

To write it back: `espflash write-bin --baud 921600 0 original.bin`. (Checked against the documentation of espflash 4.7, not tried on a board yet.) Without a copy, use the demo firmware from the maker of your board. Keep the file to yourself: if a Wi-Fi network was saved, its password is in there.

### Go back to an older version

Download the files of that version from the [releases](https://github.com/TheUnkn0wnC0DE/ESP32-OS/releases) and write them with espflash. The commands are in the [README](../README.md#without-a-browser-espflash); **the two boards use different addresses.** They apply from version 1.1 on; for older versions they are in the release notes. Settings can get lost, so [back them up first](#back-up-your-data). Version 1.3 cannot read a backup made with 1.4. So before you update from 1.3, keep a copy of the folder `ESP32-OS/Sicherung` on your PC, and copy notes and files to the card yourself.

## If something goes wrong

| What you see | What to do |
|---|---|
| **The computer does not find the board** | Try another USB cable, one that carries data, and the port named [above](#install). Close other programs that use the port. Then hold **BOOT**, press **RESET**, release **BOOT** and try again. If the Device Manager of Windows shows the Waveshare with a warning sign, its driver is missing: it is called CH343 and comes from WCH, the maker of the USB chip. On Linux your user needs access to serial ports (often the group `dialout`). |
| **The installation stopped halfway** | Start it again. The board can always be written again over USB. |
| **The screen stays dark after the installation** | Press **RESET** once. If it stays dark, the other board was probably selected: choose the right one and install again. If that does not help, your board may have chip revision v3.x, for which there are no ready-made files; `espflash board-info` shows it. |
| **The picture is upside down** | *Settings → Display → Rotate by 180°*. |
| **The screen is dark during use** | Touch it: it is off or asleep. If nothing happens, press **RESET**. |
| **My Wi-Fi is not in the list** | The device only sees 2.4 GHz. Switch on 2.4 GHz in your router. For a hidden network, tap *Other network…*. |
| **Wi-Fi does not connect** | Tap the network again and type the password again; *Show* makes it visible. Networks that ask for a user name (companies, universities) and the old encryptions WEP and WPA do not work. |
| **The Wi-Fi symbol is missing** | The Wi-Fi chip needs a few seconds after switching on. If it does not come, restart the device. |
| **The microSD card is not found** | It must be FAT32. Then *Settings → Storage → Look for the card*. Up to version 1.3, insert the card and restart the device. |
| **“SD card does not answer”** | The card was taken out while the device was running. Insert it and restart the device. |
| **The clock is wrong** | Check *Settings → Date & time*: *Set from the internet* on, the right time zone, and Wi-Fi connected. |
| **No sound** | Turn up the volume in the quick settings or in *Settings → Sound*. Only alarm and timer ring even at 0. |
| **“Storage almost full”** | Empty the recycle bin and move files to the card. Settings and notes also need this space. |
| **A program does not start** | Memory is short: close the program that the message names. If that does not help, restart the device. |
| **Doom or Quake asks for a file** | Copy the game file to the [right folder](#files-and-the-microsd-card) on the card. |
| **A program closed by itself** | Open it again. The reason is in the file `SETTINGS/CRASH.TXT` in the internal storage (open it with *Files*). It holds the version, the program and technical details, and helps us if you attach it to a bug report. |
| **An update fails** | Check the Wi-Fi and try again. The version you have keeps working. |
| **I forgot the PIN** | There is no way around it. [Install again](#start-over-or-go-back) with *Erase device* ticked, and restore your backup in the first-run setup. |

Something else? Ask in the [Discussions](https://github.com/TheUnkn0wnC0DE/ESP32-OS/discussions) or [report a bug](https://github.com/TheUnkn0wnC0DE/ESP32-OS/issues), in English or German.

## The style KolibriOS

*KolibriOS* keeps the look and the menus of version 1.3. It stays selected when you update from 1.3. To switch, open *Settings → Personalise*.

| | In the style KolibriOS |
|---|---|
| Start menu | *More* is called *More programs...*, *Touchpad on* is *Touchpad mode on*; to search, tap *Search...* |
| Paint, Pictures, News and App store | in *More programs...* |
| Radio | in *More programs... → Network...* |
| Settings of the keyboard | *Settings → Touch* |
| Updates and *Erase this device* | *Settings → System* |
| Lock, sleep and PIN | *Settings → Power* |
| Dark mode and widgets | *Settings → Display* |
| Place for the weather | *Settings → Weather* |
| Card not found | open *Settings → Storage* again after you insert it |
| Tap on the Wi-Fi symbol | opens the Wi-Fi settings; there are no quick settings and no list of notifications |
| Restart | *Start → System...*, without a question before |
| Tap on a program that is already open | opens a second window |

Only the other two styles have:

- **Desktop and taskbar:** swiping back from the left edge, the overview of open windows, the pill in the taskbar, the menu of a program in the taskbar, folders on the desktop, putting programs from the start menu on the desktop, and the widgets for appointment, month, note, photo and music
- **Search and keyboard:** results from files, notes and appointments, the search behind the keyboard symbol, accents by holding a letter, and capital letters at the start of a sentence
- **Files and Pictures:** small previews, *Select*, folder names in your language, the photo gallery and *Set as wallpaper*
- **Notes:** saving by themselves (in the style *KolibriOS*, tap *Save*) and the latest note at the top
- **Weather and Info:** the temperature curve of a day, and the QR code
- **Alarm and lock screen:** weekdays, and the choice of alarm sounds and clocks. To pick another alarm sound, switch to one of the two styles for a moment; it stays when you switch back.
