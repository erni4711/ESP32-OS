# Changelog

## Unreleased

- **Native apps:** optional embedded PNG icons and titles add opt-in desktop shortcuts, with refresh through Storage apps; existing apps and background services remain unchanged.
- **HATi shortcuts:** Panel (formerly Desktop), Gallery, Camera and Admin are packaged with desktop icons; the built-in HATi icon has been removed. Standalone Camera discovers Home Assistant camera entities through Services and opens a paginated picker.
- **LCD-X display:** reduced scanout framebuffers from three to two, saving 2,048,000 bytes of PSRAM at native resolution. Other boards retain three framebuffers.
- **HATi Camera:** separate Rust Eapp for Camera tile JPEG previews and fullscreen viewing, refreshed every two seconds through the shared Home Assistant Services connection. Reuses the bounded media engine; no MJPEG/RTSP streaming or automatic deployment.
- **Native apps:** raised the loaded-image cap from 256 KiB to 320 KiB for the Camera-enabled Desktop. The 512 KiB file cap, PSRAM reserve and per-app heap defaults remain unchanged; only the actual image size is allocated.
- **HATi:** removed the old built-in panel and firmware-owned admin server. HATi now runs through separately installed native apps; shared configuration, stored data, certificate management and native transports remain available.
- **HATi Dart app:** standalone Rust `hatidart.eapp` with a touch dartboard, 501 scoring for up to six players, optional double-out, correction, missed visits and persistent games. Runs borderless fullscreen above the taskbar with a uniformly scaled layout. Requires a `-NativeApps` OS with the backward-compatible fullscreen window extension; existing framed apps remain compatible. Audio is not supported by the current app interface.
- **Native storage apps:** independently built RV32 `.eapp` programs can load from internal storage or microSD, with a versioned window/drawing/event/file interface, a Storage apps launcher, Rust (`no_std`) and C SDKs and counter examples. Native apps are trusted, unsandboxed code. The opt-in `-NativeApps` firmware profile permits PSRAM execution while retaining internal-RAM protection; normal builds reject native execution. Cache maintenance runs on an internal-RAM task stack. The Rust counter is hardware-verified from internal storage on LCD-X revision 3.2, including touch, saving and close/reopen persistence; microSD execution remains unverified on hardware.
- **Taskbar:** Settings → Display can show free system PSRAM and free program-pool space. The values update once per second; `--` means unavailable. Free space can be fragmented, and the pool figure does not include free memory inside running programs.
- **Unit converter:** length, mass, temperature, volume (US), area, speed, data (kB and KiB) and time. Type a value on the big keypad, tap a unit to switch to the next one, *Swap* turns the direction around; a line shows what one unit is worth. In *Start → More programs*. It remembers the last area and units.
- **File manager:** a copy that fails (storage full, read error) no longer leaves a cut-off file or half a folder behind; the recycle bin keeps the origin of all entries, however many.
- **Image viewer:** *1:1* now also shows small images at their real size.
- **App store:** says so when the choice cannot be saved.
- **Calculator:** rounding leftovers like 0.3 − 0.1 − 0.2 show 0; ± after an operator starts a negative number; a digit after % starts a new number.
- **Notes:** files that are not UTF-8 open read-only instead of being damaged on save; Windows line endings are kept; closing with unsaved text asks first.
- **Weather:** a missing value in the forecast no longer shifts the following days.
- **Clock:** a paused timer keeps its remaining time when adjusted; setting the alarm past the current minute no longer rings at once.
- **Paint:** filling an area that already has the colour no longer uses up an undo step.
- **Clock:** the stopwatch keeps at most 99 laps (longer numbers did not fit the list).
- **Solitaire:** *Undo* now also works while the game finishes itself at the end; finishing continues after your next move.

## 1.2 (2026-12-18)

- **Paint:** draw with your finger in eight colours and three brush sizes, with an eraser, a fill bucket, undo (four steps) and *Save* as PNG to `Zeichnungen` on the microSD card (internal flash without a card). The canvas starts drawing as soon as the finger touches it.
- **Number Slide:** a 4 × 4 sliding number puzzle (swipe or arrow keys, best score kept), in *Start → Games*.
- **Mine Field:** 14 × 8 fields with 18 mines; tap to open (the first tap is always safe), hold to place a flag, or switch *Tap: flag* on. In *Start → Games*.
- **Sudoku:** a new puzzle every time with exactly one solution, three levels, a big number pad, hints, and conflicts shown in red. In *Start → Games*.
- **Four in a Row:** 7 × 6 against the computer, three levels; who starts alternates. In *Start → Games*.
- **Snake:** swipe, tap beside the head or use the arrow keys; the snake grows and speeds up with every apple, best score kept. In *Start → Games*.
- **Pairs:** a memory game with 24 cards showing system icons; fewest moves kept. In *Start → Games*.
- **Solitaire:** Klondike (draw one) for the finger: tap a card, then where it goes; tap it twice to place it automatically. Undo, auto-finish at the end, best time kept. In *Start → Games*.
- **Clock:** new *Stopwatch* tab with tenths of a second and lap times.
- The firmware is about 165 KB smaller: the standard library no longer carries code to turn stack traces into function names (the boards have no debug information to look them up).
- The start menu keeps at most 15 entries; programs that do not fit move to the front of *More programs* (their desktop icon stays).
- For programs: `sys::zeichenflaeche_setzen` marks a drawing area where a finger drags right away instead of scrolling.

## 1.1 (2026-12-14)

- **Guition: updates over Wi-Fi and rollback.** Two firmware slots, the update loads only `guition-esp32os.bin`, checks its SHA-256 and falls back to the old slot if the new one does not start. The partition layout changes: install 1.1 once over USB with the web flasher; Guition settings are lost once.
- **Screen rotation:** *Settings → Display → Rotate screen 180 degrees*, also for Doom, Quake and screenshots; touch follows the rotation.
- **Browser, memory:** large pages with many pictures (for example 20min.ch) load: pages left behind no longer keep loading in the background, big pictures are decoded smaller, and pictures that do not fit are left out instead of stopping the page. HTML is cut off by free memory instead of always after 512 KB; a page that runs out of JavaScript memory is reloaded without JavaScript (this no longer hangs on the Guition).
- **Browser, CSS:** rounded corners (`border-radius`), shadows (`box-shadow`) and `display: grid` columns; transitions jump to their end state. Changing a class from JavaScript now takes effect.
- **PDF viewer:** embedded fonts (TrueType, CFF, Type 1) are drawn instead of the system font, fax images (CCITT group 3 and 4) are shown, and files over 4 MB open (read in blocks; limit 2 GB).
- Stability (2-hour stress test on the Guition, cross-check on the Waveshare): 17 faults fixed, among them start menu taps, game switching, large programs starting next to music, and Doom loading its WAD straight from the microSD card (1.9 s instead of a 39 s copy).
- JavaScript (QuickJS) is compiled for size so both images fit their slots again; scripts may run a little slower.

## 1.0.9 (2026-12-06)

- Guition: the picture no longer freezes in the browser. The picture processor (PPA) sometimes never finished a job while pages loaded; the CPU now scales and rotates the desktop itself, as on the Waveshare.
- Browser: when a page needs more memory than the browser has, the status bar says "Error loading: not enough memory (page too large)" instead of "no connection". Errors of embedded frames (for example a blocked consent frame) no longer turn the bar red.

## 1.0.8 (2026-12-05)

- New board, contributed by aramix (PR #3): Guition JC4880P443C_I_W (4.3" 480×800 ST7701, 16 MB flash), selected at build time; the Waveshare board stays the default. On the Guition the 640×360 desktop is shown scaled ×1.25 with black bars, log and flashing use the USB Serial/JTAG port, and updates over Wi-Fi are off. New build script for macOS/Linux: `esp32/firmware/build_flash.sh --board guition|waveshare`.

## 1.0.7 (2026-11-29)

- Browser: the status bar follows the language setting – English by default ("Loading …", "Page too large – cut off after 512 KB", "JavaScript memory full – page shown without JavaScript", "Error loading: no connection" and so on), German when the system language is German.
- Browser: the detail line on the error page ("Connection refused", "Address … not found (DNS error) …", "Secure connection … failed (TLS) …") also follows the language setting; before it was always German.
- Browser: the notes in the status bar belong to the tab that is loading (before, two tabs loading at the same time could mix them up).
- Taskbar: a tap while the taskbar redraws can no longer switch to the wrong window when another window closes at the same moment.
- Log (developer tool): lines written while a screenshot is sent over the serial line are kept and printed afterwards instead of being lost.
- Wikipedia on the board: the "connection aborted" seen once during the 1.0.6 work did not come back in the board test (en.wikipedia.org/wiki/Germany loads, cut off after 512 KB as intended); the cause of that one failure is not known, read errors are now logged with their cause.

## 1.0.6 (2026-11-29)

- On-screen keyboard: fast typing no longer loses letters. The system kept only one pressed key per window, so a second fast tap overwrote the first; now up to 32 taps wait in line. Switching to capitals or numbers redraws the keys in place, so the keyboard is never shown half drawn and taps during the switch still count. Measured: 10 minutes of fast typing (20 keys per second, two fingers) in Notes and in the browser, no crash and the right text. The crash that was reported while typing fast could not be reproduced; these are the input faults found while looking for it.
- No more light-blue flash when the board starts (166 ms of empty background before the first window). Windows are no longer shown half drawn: while a program redraws, the screen keeps the previous picture for up to 100 ms. Programs that redraw all the time still update at least every 100 ms.
- Browser: a thin status bar at the top says what is happening instead of a blank white page: "Lädt … N KB" while loading, a note when a page was cut off after 512 KB or shown without JavaScript (JavaScript memory full, or the page did not appear in time), and the reason when loading fails (no connection, timeout, certificate invalid, address not found, connection aborted). The texts are in German only for now.
- Start menu: opening and closing it quickly no longer loses taps or leaves it open by mistake (on the board 20 of 20 quick taps arrived). The open menu no longer shows up as a taskbar entry.
- Taskbar: every open window gets an entry (before, the third of three windows had none); entries get narrower when needed and keep their order.
- A tap on a button is no longer lost when the program redraws between press and release.
- Music player: the "No music files" note is no longer cut off. Task manager: "Fäden" with umlaut.
- Support: a Ko-fi link in the README and in the footer of the web flasher. ESP32-OS stays free and open source.
- Measured: two 75-minute endurance runs during this work (all programs, Start menu, browser, sleep mode): 0 crashes, 0 restarts, internal RAM stable (218 → 214 KB).

## 1.0.5 (2026-11-28)

- Music player: also plays Ogg Vorbis files (.ogg, .oga) with stb_vorbis 1.25 (MIT / public domain). Broken or cut-off files end with a message or at the last readable part, never with a crash.
- New App store: Doom and Quake can be removed and installed again over Wi-Fi from the latest GitHub release (HTTPS, SHA-256 from SHA256SUMS). Pudding Panic, Cube World, PasswordGen, TinyHashView and the example programs can be removed from and put back into the Start menu and desktop; they stay part of the firmware. The core system cannot be removed. Removing Doom or Quake asks for a second tap.
- App store: a download that fails or does not match its checksum leaves the game marked as not installed (never a half-written image). A Wi-Fi update and the App store never write to flash at the same time.
- Browser: the JavaScript button is translated ("No JS" / "With JS" in English).
- Start menu: the App store is under *More programs...*.
- Browser: no more half-minute freezes at the end of very large pages. The browser's memory manager now finds free blocks in a tree sorted by address (same placement as before, so no extra waste) instead of walking a long list. Measured on 30 test pages: no page ends early, no freeze, no restart.
- Stability: with system memory almost full, the system no longer stops; programs and windows are refused instead (40-minute test with only 600 KB left: 0 crashes).

## 1.0.4 (2026-11-27)

- Weather: new app with current weather and a 5-day forecast from Open-Meteo (no API key). Choose the place by touch in the app or in *Settings → Weather place*; without Wi-Fi it says so. Icon on the desktop and in the Start menu.
- On-screen keyboard: typing in Notes redraws only the text area, about 31 to 33 frames per second instead of 24 to 30.
- A program that cannot start (for example not enough memory) now shows a message with the reason instead of doing nothing.
- Music player: also plays WAV files (8 and 16 bit PCM, mono and stereo) and MIDI files (.mid, format 0 and 1, with a small built-in synthesizer); an empty folder says "No music files (MP3, WAV, MIDI)" and names the folder on a second line.
- Console: no more "File '/sys/settings/.shell' not found" at every start.
- Taskbar: long titles end with "..". File manager: in the recycle bin only "Recycle bin" is highlighted.
- Texts no longer contain characters the system font cannot show (boxes instead of "..." and "-").
- Stability: a program that is force-closed while it holds its own memory lock is now really ended; before, its memory stayed reserved and large programs (browser) could no longer start.
- Memory: opening the Start menu no longer leaves about 108 KB of PSRAM behind each time (about 1 MB per hour of heavy use, also in 1.0.3), and starting a program no longer leaves a few bytes of internal RAM behind (about 7–9 KB per 75 minutes of heavy use, also in 1.0.3). Programs no longer start when system memory is almost full, and an almost full system memory no longer restarts the board. Measured: 75-minute endurance run with all programs, the Start menu, the browser and sleep mode: 0 crashes, internal RAM and PSRAM stable.
- Smoother scrolling: on the desktop the processor enlarges and rotates the picture for the display itself instead of the 2D unit (about 40 MB/s). Swiping in the file manager 25 → 47 frames per second, in the browser 25 → 31.
- Memory: the desktop background picture needs 450 KB less; the browser gets 10.5 instead of 10 MB.
- Windows of original KolibriOS programs no longer open partly behind the taskbar (PasswordGen: the "Generate!" and "Copy" buttons were hidden).
- Image demo: no longer crashes when its picture in internal flash is damaged; the file is checked at start-up and written again.
- Browser: CSS variables (`var()`), `calc()` with one unit, the space syntax of `rgb()`/`hsl()` and logical properties such as `margin-inline-start` now work; `<script type="module">` and import maps are skipped like in a browser without modules; new `document.currentScript`, `ResizeObserver`, `IntersectionObserver`, `new Image()`, `performance.timing`. JavaScript may use up to 6 MB as long as 3 MB stay free for the page. Measured on 30 well-known pages: JavaScript errors 61 → 17, CSS declarations dropped because of `var()` 8677 → about 700; 22 pages load, 8 are cut off at 512 KB of HTML, none ends early.
## 1.0.3 (2026-11-25)

- Browser: tapping the Start button while the browser is open no longer crashes the system. A page that cannot load shows a readable reason (name not found, no connection, timeout) instead of an error code; DNS falls back to 1.1.1.1 when the router's server does not answer.
- Firmware update: connection errors are shown as readable text instead of codes like -28674.
- Stability: a program that uses up its own memory ends with "memory full" instead of taking the system down; windows and buffers are only created when the system keeps a reserve; new network connections need 48 KB of internal RAM.
- Internal RAM under load: about 206 KB free instead of 86 KB (display strips of the desktop and variables of the C programs moved to PSRAM).
- Large programs (browser, PDF viewer, image viewer) start reliably after long use: their memory comes from a pool reserved at start-up, so PSRAM no longer breaks into small pieces.
- A hardware fault in a program (for example a load or store access fault) ends only that program. On the board this protection never triggered before; it now uses the FreeRTOS critical-section counter instead of the interrupt threshold.
- Browser: starting the browser a second time no longer crashes the board (a static lock lived in the heap of the first browser).
- Windows of original KolibriOS programs (PasswordGen, TinyHashView, example GUI) no longer draw into the taller touch title bar; title bars and borders of all windows are complete.
- After a crash and restart, the message names the reason and the memory state at the time.
- File manager: recycle bin with restore; scrolling redraws only the list.
- Taskbar: a window's entry appears together with the window.
- Start button: tapping it again closes the open menu.
- First-run wizard: closing it with the X counts as done; it no longer appears at every start.
- Console: the KolibriOS shell runs in a native console window, and a new Matrix program shows falling characters.
- Shell: output redirection (>, >>), input from a file (<) and pipes (|) for built-in commands; new commands cat, grep, wc, head, tail and sort. Fixed two bugs of the original shell (ls -1, script detection).
- Sleep mode from the Start menu: the screen turns off, a tap wakes the board.

## 1.0.2 (2026-11-24)

- Quake: "New Game" no longer aborts with "progs.dat has wrong version number". The firmware treated the end of the PAK directory as the end of the file; in the shareware `pak0.pak` the game code lies behind the directory and was read as zeros.
- On-screen keyboard: a key is drawn smaller and darker while a finger rests on it, for every key including Shift, Backspace, Space and Enter. Only that key is redrawn.
- Defining a button (function 8) marks only the button as changed instead of the whole window.
- Browser: a page no longer takes the whole system down when internal RAM runs out. A new connection opens only with 32 KB of internal RAM left, otherwise the resource fails with "not enough memory". Closed TCP connections stay 10 s instead of 120 s in TIME_WAIT.

## 1.0.1 (2026-11-23)

- Settings opens again after power-on: it reserves 6 MB instead of 12 MB in one block (in 1.0 the largest free block after power-on was exactly 12 MB, too small for the program). Wallpapers from large photos are scaled down while loading.
- The serial log shows the largest free PSRAM block.

## 1.0 (2026-11-23)

First complete version. Acceptance tests and measurements are documented in `docs/development/PLAN.md` and `docs/nachweise/`.

- Kernel layer with the KolibriOS system functions in Rust, one heap per program, crash isolation, compositor with dirty rectangles, two firmware slots with rollback.
- Original KolibriOS C programs, unchanged: samples, PasswordGen, TinyHashView.
- Touch desktop: icons, taskbar, start menu, gestures, on-screen keyboard (Swiss German, US), English and German interface, first-run wizard.
- Programs: file manager, image viewer (large photos scaled down while decoding), PDF viewer, settings, notes, calculator, clock with alarm and timer, calendar, MP3 player, task manager, screenshot tool.
- Wi-Fi 6 through the ESP32-C6: scan, connect, remembered networks, NTP time.
- Web browser: NetSurf 3.11 with HTTPS, tabs, bookmarks, history, downloads, zoom, forms and JavaScript (QuickJS-ng).
- Games started from the desktop: Pudding-Panik, Würfelwelt, Doom, Quake.
- Firmware update over Wi-Fi from GitHub releases with checksum and rollback.
- Web flasher page and release build script with checks for credentials, development switches and game data.
