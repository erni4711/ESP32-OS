#!/bin/bash
# Alle Testsuiten vor einem Commit: 64 Bit kern, kolibri, desktop, netsurf;
# i686 (32 Bit wie das Board) kern, kolibri, netsurf und die 32-Bit-Tests des
# Desktops. Eine Ergebniszeile je Suite, am Ende FEHLER=0 oder 1. Ein roter
# Test hält die übrigen nicht auf (--no-fail-fast).
#   bash esp32/werkzeuge/alle_tests.sh
cd "$(dirname "$0")/.." || exit 1
# Eigener Ordner für die Dateien der Tests: Im Temp-Ordner löschte etwas
# ausserhalb mitten in einem Test leere Ordner (23.12.)
mkdir -p target/tmp
if command -v cygpath >/dev/null; then
  TMP=$(cygpath -m "$PWD/target/tmp"); TEMP=$TMP
else
  TMPDIR=$PWD/target/tmp; export TMPDIR
fi
export TMP TEMP
fehler=0
lauf() {
  name="$1"; shift
  aus=$("$@" 2>&1)
  r=$?
  ergebnis=$(echo "$aus" | grep -E "^test result" | awk '{p+=$4; f+=$6} END {print p" ok, "f" fehlgeschlagen"}')
  echo "$name: Rückgabe $r, $ergebnis"
  if [ $r -ne 0 ]; then
    fehler=1
    echo "$aus" | grep -E "^error|panicked|FAILED|failures:" | head -20
  fi
}
lauf "64 kern" cargo test --release --no-fail-fast -p kern
lauf "64 kolibri" cargo test --release --no-fail-fast -p kolibri
lauf "64 desktop" cargo test --release --no-fail-fast -p desktop
# Anzeige-Kern (Streifen, Vergrössern, S3: CPU-Ausgabe gleich dem PPA-Weg)
lauf "64 pudding-core" cargo test --release --no-fail-fast -p pudding-core
lauf "i686 kern" cargo test --release --no-fail-fast -p kern --target i686-pc-windows-msvc
lauf "i686 kolibri" cargo test --release --no-fail-fast -p kolibri --target i686-pc-windows-msvc
lauf "i686 desktop (C-Programme, Startmenü, Stabilität, Leck, Extremtest)" cargo test --release --no-fail-fast -p desktop --target i686-pc-windows-msvc --lib --test c_programme --test thashview --test c_beenden --test umschalten --test konsole_sicht --test menue_start --test stabil --test browser_menue --test browser_zurueck --test konsole_touch --test standby_touch --test ersteinrichtung_kreuz --test fps_lauf --test fenster_raender --test leck_system --test extrem --test dienst_vorbehalt --test heap_zerstueckelt --test insel --test uebersicht --test mitteilungen --test galerie --test widget_stapel --test dateien_vorschau --test bild_menue --test speicher_dauer --test einstellungen_sammeln --test vorne_zuerst --test notiz_foto_widget --test desktop_menue --test menue_vorab --test ordner --test tempo --test tastatur_finger --test gesten --test uhr --test musik_cover --test musik_spulen --test suche --test notizen --test rss --test radio --test affe
cd netsurf || exit 1
lauf "64 netsurf" cargo test --release --no-fail-fast
lauf "i686 netsurf" cargo test --release --no-fail-fast --target i686-pc-windows-msvc
echo "FEHLER=$fehler"
exit "$fehler"
