# werkzeuge (tools)

- `alle_tests.sh`: runs every PC test suite (64-bit and 32-bit) and prints one result line per suite. Run `bash esp32/werkzeuge/alle_tests.sh` before each commit. On a slow computer, `ALLE_TESTS_GLEICHZEITIG=2` runs fewer tests at once; `ALLE_TESTS_NUR=desktop` runs only suites with that name; `ERWARTET_NEU=1` renews the expected pictures (look at them before you commit).
- `alle_tests.py`: the list of the suites and the runner behind `alle_tests.sh`.
- `packen.py`: packs one or more files into a `.z` file that is built into the firmware.
- `daten_packen.py`: packs the `.z` and `.png` data of the crates again with 7-Zip, without loss, and keeps what got smaller. Run it after you have generated such data anew.
- `spieldaten_pruefen.py`: checks that firmware images contain no Doom or Quake game data (part of the release build).
- `test_mp3.py`, `test_cover.py`, `test_midi.py`: generate small music files for the tests (MP3 tones, MP3 with title and cover, a MIDI melody).
- `test_aac.py` (with `test_aac_windows.ps1`): the AAC files of `desktop/tests/aac.rs`, encoded by Windows, and random AAC frames with what the decoder of Windows makes of them. Needs Windows and ffmpeg.
- `test_pdf_en.py`, `test_pdf_y4.py`: generate the PDF files for the tests.
- `schrift_bauen.py`, `umrisse_bauen.py`: build the system fonts from Inter and JetBrains Mono.
- `zeichen_bauen.py`, `glassymbole_bauen.py`: build the symbols of the interface and the glass icons.
- `hintergruende_bauen.py`: computes the wallpapers.
- `c6_bauen.ps1`: builds firmware for the Wi-Fi chip, for experiments only. The releases never change this chip.
- `board/`: scripts and touch sequences for test runs on a real board, and the evaluation of their logs. They are made for the maintainer's test setup, and some change settings and files; do not run them on a device with your own data.
