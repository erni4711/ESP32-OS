# desktop

The shell and the system programs of ESP32-OS. What they do for the user is in the [user guide](../../docs/guide.md).

| Part | Files in `src/` |
|---|---|
| Desktop, start menu, search, taskbar with glass island, app overview | `shell.rs`, `startmenue.rs`, `suche.rs`, `leiste.rs`, `insel.rs`, `uebersicht.rs` |
| Widgets, arranging, folders | `widgets.rs`, `anordnung.rs`, `ordner.rs` |
| Lock screen, first-run setup, quick settings, notifications (`@notify`) | `sperre.rs`, `ersteinrichtung.rs`, `schnell.rs`, `notify.rs` |
| Settings, stored values, backup | `einstellungen.rs`, `konfig.rs`, `sicherung.rs` |
| On-screen keyboard, touch gestures | `tastatur.rs`, `gesten.rs` |
| Everyday programs | Files, Pictures (gallery and viewer), PDF viewer (reader in `pdf.rs`), Notes, Calculator, Unit converter, Clock, Calendar, Weather, Music, Radio, News, Paint, App store, Task manager, Screenshot |
| Network | Wi-Fi analyser with map, Network tools, Wake-on-LAN, Wi-Fi files, Remote control, Meshtastic |
| Small games | Number Slide, Mine Field, Sudoku, Four in a Row, Snake, Pairs, Solitaire, Chess |
| The style *KolibriOS* | `alt.rs` and `alt/` |

The list of all programs with their names is `anwendungen()` in `src/lib.rs`.

Remote input transports share `fern::FernSitzung`: starting an authenticated
session takes over from the previous one, releases its held touch, and rejects
its subsequent input. A transport must stop sending screen data after takeover
and drop its session on disconnect or timeout. The manager does not itself
authenticate clients; HATi Admin verifies authorization before using it.

Test (in `esp32/`): `cargo test --release -p desktop`. The tests drive the programs with touch input and write screenshots to `tests/erwartet/`; image checksums (`.fnv`) are renewed with `ERWARTET_NEU=1`. Tests that need the KolibriOS C programs run in 32 bits only, for example `cargo test --release -p desktop --target i686-pc-windows-msvc --test c_programme`. The tests that `alle_tests.sh` runs in 32 bits are listed under `DESKTOP_32` in [`../werkzeuge/alle_tests.py`](../werkzeuge/alle_tests.py).
