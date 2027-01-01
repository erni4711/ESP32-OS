# Third-party notices

ESP32-OS as a whole is distributed under the **GNU General Public License,
version 2** (see [`LICENSE`](LICENSE)). Because it contains and links code
that is licensed under GPL-2.0 (KolibriOS parts, NetSurf: "version 2 only"),
the combined work and the firmware images are GPL-2.0.

The crate of the root Cargo workspace, `spatz` (software 3D engine), is the
project's own code and is licensed under **MIT OR Apache-2.0** (`license` in
the root `Cargo.toml`). Built into the firmware (the games use it), it is
part of the GPL-2.0 combined work.

Note for binary releases: the firmware also links ESP-IDF and esp_hosted
(Apache-2.0). Whether a firmware image combining them with GPL-2.0-only code
may be distributed is still to be clarified before the first binary
release.

This file lists the third-party code and data that ESP32-OS contains or uses.
The original copyright notices in the individual files are kept unchanged.

## Contained in this repository

| Component | Where | Copyright | License |
|---|---|---|---|
| **KolibriOS** – system fonts `char.mt`, `charUni.mt`, mouse cursor `arrow.cur`, skin *Shkvorka* (built into `shkvorka.skn` from `skins/Leency/Shkvorka`) | `esp32/kern/daten/` | KolibriOS team (parts: MenuetOS, Ville Mikael Turjanmaa) | GPL-2.0 |
| **KolibriOS** – icon set `icons32.png` | `esp32/desktop/daten/` | KolibriOS team | GPL-2.0 |
| **KolibriOS** – sample programs (`basic_gui.c`, `boxlib.c`, `dialog.c`, `libimg.c`, `http_tcp_demo.c`, the `test_dialog.c` adaptation) and `logo.png` | `esp32/kolibri/c/`, `esp32/kolibri/daten/` | KolibriOS team; boxlib/libimg samples by maxcodehack and turbocat2001 (Logaev Maxim) | GPL-2.0 |
| **KolibriOS** – programs *PasswordGen* (`passwordgen.c`) and *TinyHashView* (`thashview.c`), window layout and fonts adapted to ESP32-OS | `esp32/kolibri/c/` | Rustem Gimadutdinov (rgimad); Logaev Maxim (turbocat2001) | GPL-2.0 |
| **crypto-algorithms** as KolibriOS *libcryptal* – MD5, SHA-1, SHA-256 (`md5.c`, `sha1.c`, `sha256.c`, `memory.h` and the `cryptal/*.h` headers), unchanged | `esp32/kolibri/c/cryptal/`, `esp32/kolibri/include/cryptal/` | Brad Conte | public domain (the author asks for, but does not require, acknowledgement) |
| **KolibriOS** – C headers of the ktcc/libc "clayer" (`clayer/*.h`, `sys/socket.h`) and `sys/ksys.h` (converted from the original by `esp32/kolibri/werkzeuge/ksys_nativ.py`) | `esp32/kolibri/include/` | KolibriOS team; Logaev Maxim (turbocat2001) | GPL-2.0 |
| **Inter 4** (*Inter* and *Inter Display*, rasterised to the sizes in use) | `esp32/kern/daten/schrift/glatt.z` | The Inter Project Authors (https://github.com/rsms/inter) | SIL Open Font License 1.1 (`esp32/kern/daten/schrift/LICENSE.txt`) |
| **JetBrains Mono** (rasterised to the sizes in use) | `esp32/kern/daten/schrift/glatt.z` | The JetBrains Mono Project Authors (https://github.com/JetBrains/JetBrainsMono) | SIL Open Font License 1.1 (`esp32/kern/daten/schrift/LICENSE.txt`) |
| **Material Icons** (49 symbols, rasterised to the sizes in use) | `esp32/desktop/daten/glassymbole.z` | Google LLC (https://github.com/google/material-design-icons) | Apache-2.0 (license text: `esp32/firmware/komponenten/esp_lcd_st7701/license.txt`) |
| **doomgeneric** (based on Chocolate Doom and the id Software Doom source) | `esp32/doom/doomgeneric/` | id Software, Inc.; Simon Howard; Ben Ryves (`mus2mid.c`); ozkl (doomgeneric) | GPL-2.0-or-later (`esp32/doom/doomgeneric/LICENSE`) |
| **quakegeneric** (based on the id Software WinQuake source) | `esp32/quake/quakegeneric/` | id Software, Inc.; the quakegeneric authors – upstream presumably https://github.com/erysdren/quakegeneric (not recorded in the imported files) | GPL-2.0-or-later (`esp32/quake/quakegeneric/LICENSE`) |
| **stb_vorbis v1.25** (Ogg Vorbis decoder, unchanged; from the official repository https://github.com/nothings/stb, file `stb_vorbis.c` at commit 033efa1bcb750136ac98e997d53833b758e0089b, SHA-256 97a8febc738e6a29fafc8d8bc557c7f17ad3db7ba6544485f59395cc6008b764) | `esp32/desktop/c/stb_vorbis.c` | Sean Barrett and contributors | MIT or Public Domain (Unlicense), at the user's choice (license text at the end of the file) |
| **Ogg Vorbis test sound** ("En-voristu-daring heart.ogg" from Wikimedia Commons, https://commons.wikimedia.org/wiki/File:En-voristu-daring_heart.ogg, unchanged, SHA-256 96267911d4240ddc99c95fcbb25e89609f52916f59cb454de0076abc821f78f3) | `esp32/desktop/tests/daten/cc0_daring_heart.ogg` | Wikimedia Commons user Voristu | CC0 1.0 (public domain dedication) |
| **esp_lcd_st7701 1.1.3** (LCD driver, from Guition's demo package: init sequence for this panel; panel ID read removed) | `esp32/firmware/komponenten/esp_lcd_st7701/` | Espressif Systems; init sequence: Guition | Apache-2.0 (`license.txt`) |
| **LVGL 9.3.0** (GUI library for native EApps; pinned source submodule at commit `c033a98afddd65aaafeebea625382a94020fe4a7`) | `esp32/apps/third_party/lvgl/` | LVGL Kft and contributors | MIT (`LICENCE.txt`) |
| **TLSF 3.1** (LVGL built-in memory allocator) | `esp32/apps/third_party/lvgl/src/stdlib/builtin/` | Matthew Conte | BSD (`LICENSE_TLSF.txt`) |
| **mpaland/printf** (LVGL built-in formatting implementation) | `esp32/apps/third_party/lvgl/src/stdlib/builtin/` | Marco Paland | MIT (`LICENSE_SPRINTF.txt`) |
| **Montserrat Medium and Font Awesome 5 glyphs** (embedded in LVGL's Montserrat 14 font) | `esp32/apps/third_party/lvgl/src/font/lv_font_montserrat_14.c` | The Montserrat Project Authors; Fonticons, Inc. | SIL OFL 1.1 (`scripts/built_in_font/font_license/Montserrat/OFL.txt`, `.../FontAwesome5/LICENSE.txt`) |
| **waveshare/waveshare_boards 0.3.9** (4.3-inch board timings and ST7701 register sequence adapted to Rust) | `esp32/firmware/src/board/waveshare_43.rs` | Waveshare | Apache-2.0 (`LICENSES/Apache-2.0.txt`) |

KolibriOS: https://kolibrios.org, source https://git.kolibrios.org/KolibriOS/kolibrios.
The ESP32-OS kernel (`esp32/kern`) re-implements the KolibriOS system
function interface natively in Rust, following the KolibriOS documentation
(`kernel/trunk/docs/sysfuncs.txt`).

doomgeneric: https://github.com/ozkl/doomgeneric.

## Downloaded at build time (not contained in this repository)

These sources are fetched by scripts with a fixed version and a SHA-256
check and are compiled into the firmware.

| Component | Fetched by | Copyright | License |
|---|---|---|---|
| **NetSurf 3.11** (browser core and framebuffer front end) | `esp32/netsurf/werkzeuge/quellen_holen.py` | The NetSurf developers | GPL-2.0-only (artwork: MIT) |
| NetSurf libraries **libcss, libdom, libhubbub, libparserutils** | same | J-M Bell and the NetSurf developers | MIT |
| **libwapcaplet** | same | The NetSurf Browser Project | MIT |
| **libnsutils, libnsfb** | same | Vincent Sanders, Michael Drake | MIT |
| **libnsbmp, libnsgif** | same | Richard Wilson, Sean Fox, Michael Drake | MIT |
| NetSurf internal bitmap font (`glyph_data`; only up to version 1.2, now replaced by the system font) | same | Tim Tyler, Michael Drake | MIT |
| **utf8proc** (as shipped with NetSurf; in the firmware up to 1.2, since then only in the PC tests) | same | Steven G. Johnson, Jiahao Chen, Tony Kelman, Jonas Fonseca, Public Software Group | MIT (plus Unicode data license) |
| **QuickJS-ng 0.18.0** (amalgamation) | same | Fabrice Bellard, Charlie Gordon, the QuickJS-ng contributors | MIT |
| **zlib 1.4** | same | Jean-loup Gailly, Mark Adler | zlib license |
| **ESP-IDF v5.5.5** | esp-idf-sys (Cargo build) | Espressif Systems | Apache-2.0 (components with their own licenses) |
| **esp_hosted 3.1.0**, **esp_wifi_remote 1.6.5** | `esp32/firmware/werkzeuge/komponenten_holen.py`, ESP component manager | Espressif Systems | Apache-2.0 |
| **esp_lcd_hx8394 2.1.0** (LCD driver), **esp_lcd_touch_gt911 1.2.1**, **esp_lcd_touch 1.2.1** | ESP component manager | Waveshare (hx8394); Espressif Systems | MIT (hx8394); Apache-2.0 |
| **Only in the experimental 10.1-inch build** (`-Board waveshare-lcd-x`, no release files): board package esp32_p4_wifi6_touch_lcd_x 2.0.4 with esp_lcd_ili9881c, esp_lcd_jd9365, esp_codec_dev, esp_lvgl_adapter, LVGL 9.6.1, FreeType, libpng, zlib, qoi, esp_new_jpeg and helpers (all versions: `esp32/firmware/components_lcd_x.lock`) | ESP component manager | Waveshare; Espressif Systems; LVGL Kft; the FreeType, libpng and zlib authors; Dominic Szablewski | Apache-2.0, MIT, FreeType, libpng and zlib licenses; esp_new_jpeg: Espressif MIT (for Espressif chips only). Each component is downloaded with its license text |
| **nanomp3 0.2.0**, **nanomp3-core 0.2.0** (MP3 decoder of the music player, a Rust port of minimp3) | Cargo (`Cargo.lock`) | Robert B. Langer; minimp3: lieff (CC0-1.0) | MIT OR Apache-2.0 |
| **serde_json**, **serde_core**, **itoa**, **zmij** (experimental HATi JSON model and dependencies; versions in each Cargo lockfile) | Cargo (`Cargo.lock`) | serde_json contributors; serde_core: Erick Tryzelaar and David Tolnay; itoa and zmij: David Tolnay | MIT option selected; [`LICENSES/MIT-serde-json.txt`](LICENSES/MIT-serde-json.txt) |
| **memchr** (serde_json dependency) | Cargo (`Cargo.lock`) | Andrew Gallant | MIT option selected; [`LICENSES/MIT-memchr.txt`](LICENSES/MIT-memchr.txt) |
| **md-5**, **sha2**, **digest**, **crypto-common**, **block-buffer**, **generic-array**, **typenum**, **cpufeatures** (experimental ESPHome OTA and dependencies; versions in Cargo lockfiles) | Cargo (`Cargo.lock`) | See each included upstream license text | MIT option where dual-licensed; `LICENSES/MIT-ota-*.txt` |
| **subtle** 2.6.1 (constant-time comparison for experimental ESPHome OTA) | Cargo (`Cargo.lock`) | Isis Agora Lovecruft; Henry de Valence | BSD-3-Clause; [`LICENSES/BSD-3-Clause-subtle.txt`](LICENSES/BSD-3-Clause-subtle.txt) |
| Rust crates (esp-idf-svc, esp-idf-hal, esp-idf-sys, log, …) | Cargo (`Cargo.lock`) | their authors | mostly MIT OR Apache-2.0 – see each crate |

## Game data (never contained, never distributed)

Doom and Quake need the shareware game data. It is **not** part of this
repository or of any firmware image. Helper scripts download it for local
use only:

- `esp32/doom/wad/holen.py` – `DOOM1.WAD` (Doom shareware 1.9, id Software)
- `esp32/quake/pak/holen.py` – `pak0.pak` (Quake shareware 1.06, id Software)

The shareware data is subject to id Software's shareware license terms.
