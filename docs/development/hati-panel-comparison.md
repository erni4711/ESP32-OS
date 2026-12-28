# HATi panel: renderer comparison and licensing review

**Scope:** compare Rust-native and LVGL rendering for ESP32-OS on the LCD-X,
and review HATi/LVGL, font, icon, and browser-admin licenses. This is a
technical licensing review, not a legal opinion.

## Renderer comparison

| | Rust-native ESP32-OS renderer | LVGL through a Rust/C boundary |
|---|---|---|
| Integration | Uses the existing compositor, input, window and process lifecycle. | Requires an LVGL display/input adapter, event loop and ownership/cleanup rules alongside the compositor. |
| HATi parity | Widgets and visual behavior need to be independently implemented. | LVGL widgets are closer to HATi, but its renderer is still coupled to ESPHome, ArduinoJson, storage and other services. |
| LCD-X firmware experiment | A linked one-tile prototype added 5,040 bytes to the baseline. | Retaining 21 LVGL entry points added 391,008 bytes before the bridge, tile code, HA code or admin assets. |
| Risk | One LCD-X preview build with the feature-gated HTTPS admin fit the OTA slot with about 42 KiB remaining; full renderer and Home Assistant behavior still need sizing and hardware checks. | The tested LVGL configuration already exceeds the current OTA slot before the app is added. Reconfiguration or different packaging may change this. |

**Recommendation:** begin with Rust-native rendering under the existing slot
layout and measure the actual app as features are added. This is a decision
for the tested configuration, not proof that the full panel will fit or that
all LVGL configurations are infeasible.

### Measurements and limits

- Both session-only prototypes were exercised on the host with a 1280×800
  7×5 layout, simulated touch, one switch, a local HTTP state/service mock,
  framebuffer changes and exit, repeated three times. The LVGL prototype
  crossed a Rust/C boundary and called `lv_deinit`. It did **not** port the
  HATi renderer. The mock is not an authenticated Home Assistant or WebSocket
  implementation; its blocking callbacks are not a production design.
- The native LCD-X release baseline is 5,943,040 bytes. With the Rust
  prototype statically registered it is 5,948,080 bytes, leaving 277,840
  bytes of the 6,225,920-byte OTA slot. Its example reserves 256 KiB of
  program heap plus a 48 KiB stack; the full-screen RGB565 window
  itself is 2,048,000 bytes in the system graphics allocator.
- As a separate firmware linker-retention experiment, the unmodified baseline
  plus the 21 non-diagnostic LVGL entry points used by the host prototype
  produced 6,334,048 bytes: **108,128 bytes over the slot**. This links
  functions but does not execute or integrate the bridge, so it is not a
  complete LVGL app or an exact measure of a different LVGL configuration.
  The current SDK configuration reports LVGL 9.6.1 and a 65,536-byte LVGL
  memory pool; the HATi sample documents LVGL 9.5.
- The LVGL-retention experiment increased summed static DRAM data/BSS
  sections by 66,144 bytes; the native prototype increased them by 64 bytes.
  These exclude runtime allocations, networking and graphics buffers.
  The LVGL host prototype used 11,360 of 62,152 reported heap bytes and a
  40,960-byte partial buffer; neither figure is a board workload measurement.
- The existing HATi editor's compressed JavaScript and CSS total 103,992 bytes.
  Their inclusion and license treatment remain separate design decisions.
  On the device, the existing native desktop reported 210 KiB free internal
  RAM after loading and an 11,336 KiB program pool. A later preview build was
  flashed to the LCD-X app slot, but its rendering and interaction were not
  visually validated.
- The baseline and native-prototype images were built offline with
  `cargo build --offline --release --bin pudding-p4 --features waveshare-lcd-x`
  from `esp32/firmware`, with the LCD-X SDK/component configuration and
  `ESP32OS_NATIVE_LCD_X=1`, `ESP32OS_DIRECT_LCD_X=1` (historical flags, now
  removed; not current build instructions). The LVGL experiment
  used `cargo rustc` with the same build configuration and linker `-u` roots
  for display, input, button, label, event, tick, initialization and cleanup
  functions. Sizes were obtained with `espflash save-image` and checked
  against [`partitions.csv`](../../esp32/firmware/partitions.csv); static RAM
  sections were compared with `riscv32-esp-elf-size -A`.

Physical touch, real panel frame time, peak internal RAM and PSRAM during HA
traffic, forced termination, and end-to-end HATi compatibility remain
unverified. LVGL 9.6.1 compatibility with the actual HATi source is also
unverified. The legacy native-resolution desktop has since been retired;
current rendering profiles are documented in
[`firmware/README.md`](../../esp32/firmware/README.md#lcd-x-rendering-profiles).

## Native implementation status and compatibility inventory

Historical inventory: the built-in preview described below has since been
removed in favor of the native HATi apps. Shared configuration, core logic,
certificate handling and Eapp transports remain; see the current
[app documentation](../../esp32/apps/README.md#experimental-hati-document-and-settings-service).

The opt-in `hati` feature registers **HATi panel preview**, a fullscreen
experimental app with a Settings dialog for exit and persisted autostart. It
warns in that dialog when the display is not 1280×800; autostart defaults off and does not
cover first-time setup. At startup it reads folder 0 and optional folder
metadata from `/daten/hati` and renders the 7×5 layout. Stored folder names
appear as type 4 navigation labels when tile titles
are absent; missing names use localized defaults. Empty tiles remain blank;
type 4 navigates to another stored folder, type 7 opens Settings, type 8 returns to folder 0, type 9
shows local time/date and an optional battery percentage, and type 10 shows
word-wrapped text, bounded to the tile and marked with an ellipsis if it does
not fit. Experimental sensor, switch/light and climate tiles use Home Assistant
state; scene tiles run configured scenes or scripts, and climate tiles support target
temperature and advertised HVAC mode controls; larger climate tiles show an
approximate 5–35 °C gauge. WLED tiles display light brightness and preset state
and open existing light controls on tap, but do not offer preset selection or
restart. Experimental weather forecasts,
Energy Dashboard statistics, media metadata, a darts illustration, and up to
four bounded Home Assistant camera snapshots are also rendered. These newer
dashboard additions are not yet hardware-verified and do not provide full
visual or interaction parity: media artwork and controls, detailed popups, and
the darts game remain unimplemented. Forecast data depends on
`sensor.owm_onecall_daily`; the large-tile hourly chart also uses
`sensor.owm_onecall_hourly`. Other tile types are explicitly labeled unsupported. Clock formats,
weekday names, alignment, and optional shadow follow the stored settings; font sizes are
approximated with the system font or an optional data-partition bitmap font. Clock tiles redraw when the local minute
changes. If the current grid has no visible Settings tile, a fallback button
opens the same dialog, including for missing or invalid grids. The dialog
provides brightness, screen-off timeout, device information, confirmed
reboot, and the previous header actions. A setup button stores an HTTPS Home Assistant URL and a masked
long-lived token in system settings; the screen warns that the token is
stored unencrypted. Live Home Assistant behavior remains unverified on hardware.
With the opt-in `hati` feature, firmware also starts an HTTPS admin
service on port 443 after Wi-Fi connects. Its clean-room `/admin` page
configures the Home Assistant HTTPS URL and token, provides basic visual
editing for empty, sensor, switch/light, climate, folder, settings, home, clock and text tiles and folder names/icons,
including the preview's clock formats, alignment, fonts, shadow and battery
options and text size. It retains a JSON editor for other fields. Supported folder
icons are rendered when the optional bitmap font is installed. The settings route never
returns the saved token; tile, folder and settings routes enforce an optional
panel-configured admin PIN and bound request bodies. Admin access defaults to
unprotected, including for installations previously using the admin token.
It is not yet the full visual HATi
editor. A
device-generated self-signed certificate includes the current IPv4 address,
and its SHA-256 fingerprint is shown on the panel and at `/admin/status`.
The admin PIN and Home Assistant token are stored unencrypted in system
settings, and the certificate private key is stored unencrypted in NVS. A
changed device IP regenerates the certificate, so the browser must verify
and trust the new fingerprint.
Missing or invalid stored grids are reported on screen.
It currently reserves 512 KiB of program heap plus a 48 KiB stack; its
fullscreen RGB565 window is allocated separately by the system. These are
provisional budgets, not measured board peaks.

The independently implemented Rust JSON models accept a bare grid array, a
legacy `tiles` wrapper, and a bounded full backup. The full-backup model
preserves unknown fields, numeric tile IDs, folder metadata, ordinary grids,
the separate screensaver grid/configuration, and legacy top-level
screensaver fields. It accepts both the export's folder array and the API's
`{"folders":[...]}` wrapper without flattening unknown fields. It validates
IDs, 7-by-5 geometry, and grids against the 128 KiB tile-request ceiling.
Full backups are limited to 1.5 MiB. Host tests cover synthetic round-trips
and an ignored read-only round-trip against the local fixture.
The single-grid model parses the stored folder-0 grid at startup; the
full-backup model is not connected to app input or the web editor, which
handles only folders and individual grids. `serde_json::Value` peak memory on
the ESP32-P4 has not been measured, including for the bounded stored-grid
parser. Do not connect full-backup imports to device input until
their peak memory has been measured. Run the synthetic tests with
`cargo test --manifest-path esp32/Cargo.toml -p desktop --features hati --lib
hati::`; the local fixture test additionally requires `HATI_TEST_BACKUP` and
`-- --ignored`.

The storage helper uses ESP32-OS's internal FAT mount at `/daten/hati`, with
HATi-compatible grid names `t_f0.json` through `t_f9.json` and
`t_folders.json`. It bounds file reads, serializes access, and replaces
individual files through a synced temporary file plus a recoverable previous
version. The storage layer caps each saved grid at 65,536 bytes because the
active HATi tile reader ignores larger grid files, despite the larger upload
body limit. Folder JSON is capped at 8,191 bytes, matching HATi's strict
on-disk read bound. Host tests cover round-trips, size errors, and recovery
after an interrupted replacement. The preview loads each saved grid on folder
navigation and uses valid stored folder names where available. Invalid or
missing metadata falls back to default names; invalid metadata is reported in
the system debug log. FAT rename and power-loss behavior remain unverified
on the LCD-X.

An LCD-X `HatiPreview` build with the Settings dialog produced a
6,183,232-byte image, leaving 42,688 bytes in the 6,225,920-byte OTA slot.
This includes the preview renderers,
Home Assistant setup UI, HTTPS admin server, certificate generator and
embedded JSON editor; the full-backup parser can still be discarded by the
linker. The build is **not** a measurement of runtime memory or full HATi
compatibility. Parsing builds an in-memory JSON tree, so peak allocations can
exceed the input limit and must be measured against the program heap before
connecting backup imports to device input.
Host tests cover layout, overlap handling, folder labels, bounded text
wrapping, menu startup, autostart, taskbar startup/restart and exit. A prior preview image
without wrapped text was flashed to the LCD-X app slot and matched on
read-back; the current source revision has not been flashed, and visual tile
rendering and interactions have not been verified on the panel.

This is an initial implementation inventory, **not** a completed parity
matrix: each item still needs field-level, interaction, error and lifecycle
tests. Types 0, 1, 2, 4, 5, 7, 8, 9, 10 and 17 have experimental rendering;
other types currently display an unsupported placeholder. The following type
numbers come from HATi's active `hatilvgl/tiles_lvgl.h` and dispatch in
`tiles_lvgl.cpp`; full parity is not implemented yet.

| ID | HATi behavior to cover |
|---|---|
| 0 | Empty tile |
| 1 | Sensor value and gauge |
| 2 | Scene/script activation |
| 4 | Folder navigation |
| 5 | Switch/light control |
| 7 | Settings overlay |
| 8 | Back navigation |
| 9 | Clock and date |
| 10 | Text |
| 12 | Weather and forecast |
| 14 | Energy and recorder statistics |
| 15 | Media player |
| 16 | Animation placeholder in current renderer |
| 17 | Climate controls |
| 18 | Camera |
| 19 | Cover placeholder in current renderer |
| 20 | Darts |
| 21 | WLED |
| 22 | Gallery: SD, HA image or HA media |

Other numeric IDs must not be reassigned. Ordinary folder creation uses IDs
0–9; the screensaver has a separate grid with ID 100. Current browser
exports place that grid and its settings and source layout under
`screensaver`, separately from `grids`. Exports also carry folder metadata,
version and other fields. Preserve these independently rather than treating a
single tile grid as a complete backup.

The upstream HATi admin registers tile, folder, entity-option, media-browser,
screensaver and hardware-I/O handlers. The browser also attempts file,
screenshot, crash-log, OTA, display and other operations; establish which
handlers actually serve each request before deciding how they map to
ESP32-OS. Hardware-specific ESPHome integrations are outside the approved
scope. Upstream's folder handler emits a JSON object containing `folders`,
whereas its browser export code checks for an array. The Rust API/model
accepts either shape; the current Rust browser editor works with folders and
individual grids, but does not implement full-backup import/export or
upstream-only operations.

The renderer uses HA REST state and service calls, plus one authenticated
WebSocket for state updates, recorder statistics and media-source requests.
The authentication, queues, limits, TLS, cancellation and reconnection
behavior remain to be implemented and verified. The configuration model was
independently written using compatibility facts; this is not a claim of a
formal clean-room process.

## Findings

### ESP32-OS

- `LICENSE` is the GPL v2 text, dated June 1991. `LICENSES/README.md` and
  `THIRD_PARTY_NOTICES.md` declare the project and firmware GPL-2.0-only.
- `THIRD_PARTY_NOTICES.md` is explicit that KolibriOS/NetSurf code is
  GPL-2.0-only and that the ESP-IDF, `esp_hosted`, and `esp_wifi_remote`
  Apache-2.0 combination remains unresolved before binary release.
- `Cargo.toml` declares `spatz` `MIT OR Apache-2.0`; `CONTRIBUTING.md` says
  contributors license changes under the license of the changed repository
  part. Apache-2.0 and MIT are separately declared contributions, but `spatz`
  is stated to become part of the GPL-2.0 combined firmware.
- No LVGL, HATi, Font Awesome, or admin-template declaration was found in
  ESP32-OS. A proposed HATi copy therefore needs a build/provenance review
  before implementation or binary distribution.

### MyESPhome / HATi

- The repository root `LICENSE` is Apache License 2.0.
- HATi-specific component manifests are in:
  `config/external_components/hatiadmin/component.yaml`,
  `config/external_components/hatilvgl/component.yaml`,
  `config/external_components/hatifonts/component.yaml`, and
  `config/external_components/hatidart/component.yaml`. They declare versions
  and files but no SPDX/license field.
- In the absence of an applicable overriding notice, the repository-level
  Apache-2.0 declaration is the apparent declaration for HATi source; counsel
  should confirm authorship and whether any files or dependencies use other
  terms.
- `config/external_components/hatiadmin/assets/admin.js` and
  `admin.css` contain no third-party license header found in this review.
  Clean-room implementation of equivalent behavior may avoid copying these
  files, but no repository text establishes a clean-room record.
- `config/external_components/hatiadmin/web_admin_fonts.cpp` declares
  Inter 4.1 and points to
  `config/external_components/hatifonts/Inter-LICENSE.txt`.
- Inter and the configured Gothic A1, Roboto, and Roboto Mono font files carry
  SIL OFL 1.1 notices:
  `config/external_components/hatifonts/Inter-LICENSE.txt`,
  `config/fonts/GothicA1/OFL.txt`, `config/fonts/Roboto/OFL.txt`, and
  `config/fonts/Roboto_Mono/OFL.txt`.
- `config/external_components/hatifonts/mdi_icons*.c` contain LVGL-generated
  Material Design Icons glyph ranges. The accompanying
  `config/external_components/hatifonts/MaterialDesignIcons-LICENSE.txt`
  states Pictogrammers/MDI icons and fonts are Apache-2.0 and code is MIT.
  `config/fonts/Material_Symbols_Sharp/LICENSE.txt` contains Apache-2.0.
- `config/include/lv_conf.h` and `include/lv_conf.h` enable LVGL snapshot
  support and `LV_FONT_MONTSERRAT_16`; no LVGL license file is present in
  those HATi paths.

## GPL-2.0-only / Apache-2.0 implications

The Apache Software Foundation documents the FSF's position that Apache-2.0
is compatible with GPLv3 but not GPL-2.0-only, citing Apache-2.0's patent
termination and indemnification provisions.

Therefore, if HATi code or other Apache-2.0 components are linked into or
incorporated with the existing GPL-2.0-only ESP32-OS firmware:

- MIT-licensed LVGL core code is GPL-compatible and may be used with the
  GPL, provided LVGL's copyright and permission notices are retained.
- Apache-2.0 ESP-IDF, Espressif LVGL port, and Apache-licensed icon/font
  assets require counsel to determine whether the resulting firmware is a
  GPL-2.0-only derivative or must be treated as an incompatible combination.
- Separate works may be distributed together under their own licenses, but
  packaging them together does not by itself establish that they are separate
  works; boundary and linking facts remain relevant.
- A separately compiled HATi process or genuinely separate work may have a
  better aggregation boundary, but device linkage, shared address space,
  APIs, and distribution mode must be analyzed factually.

## LVGL and font asset conditions

LVGL is MIT and the LVGL Espressif registry package labels LVGL itself MIT.
Before copying or rebuilding:

1. Record the exact LVGL version, source commit/tag, and generated font
   provenance.
2. Retain LVGL's MIT copyright and permission notice in source and binary
   documentation as applicable.
3. Audit `LV_USE_*` features and optional libraries. LVGL's optional
   modules can introduce Apache-2.0, GPL-2.0-or-later, MPL-2.0, OFL-1.1,
   Zlib, or other notices, depending on build configuration.
4. Treat generated LVGL/C font binaries as font assets. Retain applicable
   OFL copyright and license text and any reserved-font-name restrictions.
5. MDI/Pictogrammers and Material Symbols Apache-2.0 notices must accompany
   distributed copies as required by Apache-2.0 sections 4(a)-(d); retain
   any NOTICE data and mark modified files.
6. Browser-served WOFF2/WOFF or other font files need OFL copyright/license
   text or equivalent machine-readable metadata in each distributed copy.

## Browser assets / separate distribution

For the proposed app, the browser `admin.js`, `admin.css`, Inter WOFF2 assets,
and any embedded glyph/icon assets may be separately downloaded from the
device. They should be inventoried and licensed as distributed assets, not
assumed to share the firmware's license.

- Apache-2.0: retain the license and any NOTICE file, preserve other notices,
  and mark modified files.
- OFL-1.1: retain copyright/license text or easily viewable metadata and
  observe reserved font names.
- Pictogrammers/Google icon notices: preserve the applicable Apache-2.0 or
  other component notice.
- Clean-room implementation is distinct from copying. A clean-room process
  may document independent implementation and treat interfaces/functionality
  as non-expression where the governing law provides that rule; it does not
  erase license obligations for assets that are copied or generated from
  licensed sources.
- Whether device-served JavaScript/CSS/fonts are a separate work, an
  aggregate, or a derivative remains a fact- and jurisdiction-dependent
  question. Do not rely on "served locally" as a legal conclusion.

## Actionable conditions

1. Obtain counsel review of the GPL-2.0-only Apache-2.0 boundary for the final
   firmware and distribution model.
2. Before implementation, add a source manifest that names the HATi license
   basis and exact upstream revisions for LVGL, Espressif, fonts, icons, and
   browser assets.
3. Preserve the HATi Apache-2.0 root declaration only if ownership and
   contribution terms support it; otherwise add explicit per-component
   declarations and SPDX headers.
4. If clean-room development is used, retain contemporaneous process records
   (requirements, public-source inputs, independent implementer review,
   no-source-code transfer) and separate reusable asset copies from clean-room
   implementation files.
5. Add copied asset notices to `LICENSES/` and `THIRD_PARTY_NOTICES.md` in
   ESP32-OS before the app or asset bundle is built.

## Primary-source citations

- GPL v2 text and the corresponding-license, aggregation, linking, and output
  terms: <https://www.gnu.org/licenses/old-licenses/gpl-2.0.html>
- FSF license compatibility: <https://www.gnu.org/licenses/license-compatibility.en.html>
- Apache License 2.0, sections 1-9:
  <https://www.apache.org/licenses/LICENSE-2.0.txt>
- Apache/FSF GPL compatibility statement:
  <https://www.apache.org/licenses/GPL-compatibility.html>
- FSF GPL FAQ on linking and web-distributed GPL programs:
  <https://www.gnu.org/licenses/gpl-faq.html>
- LVGL 9.6.1 MIT license: <https://raw.githubusercontent.com/lvgl/lvgl/v9.6.1/LICENCE.txt>
- LVGL bundled copyrights and third-party licenses:
  <https://raw.githubusercontent.com/lvgl/lvgl/master/COPYRIGHTS.md>
- LVGL ESP registry: <https://components.espressif.com/components/lvgl/lvgl>
- Espressif LVGL port license:
  <https://components.espressif.com/components/espressif/esp_lvgl_port>
- SIL OFL 1.1 authoritative text:
  <https://openfontlicense.org/open-font-license-official-text/>
- Font Awesome split license policy:
  <https://fontawesome.com/license/free>
- Google Material Symbols/Icons Apache-2.0 declaration:
  <https://raw.githubusercontent.com/google/material-design-icons/master/README.md>
- Pictogrammers/Material Design Icons license:
  <https://pictogrammers.com/docs/general/license/>
- German software copyright non-protection rule:
  <https://www.gesetze-im-internet.de/urhg/__69a.html>
- CJEU SAS Institute judgment summary (functionality, language, and data
  formats are not copyright expression):
  <https://eur-lex.europa.eu/legal-content/EN/TXT/HTML/?uri=CELEX:62010CJ0406_SUM>
