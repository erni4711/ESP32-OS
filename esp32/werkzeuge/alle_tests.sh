#!/bin/bash
# Alle Testsuiten vor einem Commit, am Ende FEHLER=0 oder 1; was läuft und
# wie, steht in alle_tests.py.
#   bash esp32/werkzeuge/alle_tests.sh
cd "$(dirname "$0")" || exit 1
python=$(command -v python || command -v python3)
PYTHONUTF8=1 exec "$python" alle_tests.py
