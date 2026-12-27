# netsurf

The web browser: upstream NetSurf 3.11 with its framebuffer frontend, running as the ESP32-OS program `browser`, with QuickJS-ng as JavaScript engine (`c/js_quickjs.c`, `js/vorspann.js`). The upstream sources are not in this repository. `werkzeuge/quellen_holen.py` downloads fixed archives (NetSurf, QuickJS-ng, zlib), checks their SHA-256 and unpacks them to `C:\ns`; `build.rs` compiles them together with the patches in `c/`.

The firmware compiles the same files: `build.rs` writes their list to `C:\ns\3.11\erzeugt\netsurf_quellen.cmake`. With the environment variable `NETSURF_LIST_ONLY=1`, `cargo build -p netsurf` (in `esp32/`) writes only this list, which is enough before a firmware build. The list contains the absolute paths of the working copy that wrote it last; with several copies, write it again from the right one.

Test: `python esp32\netsurf\werkzeuge\quellen_holen.py` once, then `cargo test --release` in `esp32/netsurf` (add `--target i686-pc-windows-msvc` for the 32-bit program path).
