# ESP32-OS, B1: NetSurf 3.11 mit QuickJS-ng und der ESP32-OS-Anbindung fürs
# Board (Programm „browser“, Rust-Einstieg netsurf::programm).
#
# Die Quellgruppen (Dateien, Pfade, Defines je Bibliothek) schreibt der
# PC-Bau (esp32/netsurf/build.rs) nach <NetSurf-Quellen>/erzeugt/
# netsurf_quellen.cmake – so übersetzt das Board genau dieselben Dateien wie
# die PC-Tests. Vor dem ersten Board-Bau also einmal `cargo test -p netsurf`.

# Erster Durchlauf von ESP-IDF (nur Abhängigkeiten, Skript-Modus: dort ist
# set_source_files_properties nicht erlaubt)
if(CMAKE_BUILD_EARLY_EXPANSION)
    idf_component_register(REQUIRES kolibri_c heap esp_psram lwip esp_netif esp_http_client esp-tls mbedtls esp_timer)
    return()
endif()

if(DEFINED ENV{NETSURF_QUELLEN})
    set(NS_Q "$ENV{NETSURF_QUELLEN}")
else()
    set(NS_Q "C:/ns/3.11")
endif()
set(NS_LISTE "${NS_Q}/erzeugt/netsurf_quellen.cmake")
if(NOT EXISTS "${NS_LISTE}")
    message(FATAL_ERROR "NetSurf: ${NS_LISTE} fehlt – zuerst am PC 'cargo test -p netsurf' (schreibt die Liste)")
endif()
include("${NS_LISTE}")

# Sicherung der statischen Daten (Neustart): ohne ns_programm.h und
# ausserhalb der umrahmten Bereiche (netsurf.lf)
set(NS_DATEN "${CMAKE_CURRENT_LIST_DIR}/../../../netsurf/c/programm_daten.c")

idf_component_register(SRCS ${NS_QUELLEN} "${NS_DATEN}"
                       LDFRAGMENTS "netsurf.lf"
                       REQUIRES kolibri_c heap esp_psram lwip esp_netif esp_http_client esp-tls mbedtls esp_timer)

# -msmall-data-limit=0: keine .sdata/.sbss (lägen sonst ausserhalb der
# umrahmten Bereiche); -fno-common: alles in .bss
# Die Quellenliste nennt absolute Pfade des PC-Baus; __FILE__ (Asserts)
# ohne Benutzerverzeichnis ins Abbild
file(TO_CMAKE_PATH "$ENV{USERPROFILE}" NS_HEIM)
if(NS_HEIM)
    target_compile_options(${COMPONENT_LIB} PRIVATE "-ffile-prefix-map=${NS_HEIM}=~")
endif()
target_compile_options(${COMPONENT_LIB} PRIVATE
    -O2 -w -fno-common -msmall-data-limit=0
    -Wno-int-conversion -Wno-incompatible-pointer-types -Wno-implicit-function-declaration)

# The LCD-X BSP also links Espressif's zlib; keep NetSurf's internal
# allocation hooks separate from that library.
if(CONFIG_BSP_LCD_TYPE_800_1280_10_1_INCH)
    target_compile_definitions(${COMPONENT_LIB} PRIVATE zcalloc=netsurf_zcalloc zcfree=netsurf_zcfree)
endif()

# Auf Grösse übersetzt, was nicht dauernd läuft: QuickJS (740 KB Code, -Os
# spart ~260 KB) und seit der neuen Oberfläche (Z81) auch NetSurf selbst –
# sonst passen die Abbilder nicht mehr in die OS-Plätze (Guition 5,8 MB,
# Waveshare 5,9 MB). Schnell bleiben Layout, Zeichnen, CSS-Auswahl und die
# Zerleger. Spätere Option gewinnt bei GCC. -msave-restore: Register sichern
# und holen über gemeinsame Routinen statt in jeder Funktion.
# In css_vorbereitung.c steht an den schnellen Funktionen selbst -O2 (SCHNELL).
set(NS_SCHNELL
    "layout[^/]*\\.c$|redraw[^/]*\\.c$|css_select_select\\.c$|libcss/src/select/(computed|hash|bloom|arena)\\.c$"
    "libnsfb/src/|libhubbub/src/(tokeniser|treebuilder)/|libparserutils/src/|libcss/src/lex/|libwapcaplet/"
    "css_select_hash\\.c$|/css/arena\\.c$|/dom/filter\\.c$|nsfb_generic\\.c$"
    "aussehen\\.c$|nativ\\.c$|flaeche_esp32os\\.c$|framebuffer\\.c$|font_internal\\.c$|inflate\\.c$|inffast\\.c$")
list(JOIN NS_SCHNELL "|" NS_SCHNELL)
foreach(q ${NS_QUELLEN})
    if(NOT q MATCHES "${NS_SCHNELL}")
        # APPEND: die Quellenliste setzt hier schon „-include ns_programm.h“
        # (Programm-Heap statt malloc des Systems) – ohne diese Zeile stürzte
        # der Browser beim ersten Laden ab
        set_property(SOURCE "${q}" APPEND PROPERTY COMPILE_OPTIONS "-Os" "-msave-restore")
    elseif(q MATCHES "css_select_hash|libcss/src/lex/|libparserutils/src/utils|/dom/filter\\.c$|libwapcaplet")
        # laufen je Zeichen oder je Wort einer Seite
        set_property(SOURCE "${q}" APPEND PROPERTY COMPILE_OPTIONS "-mno-save-restore")
    endif()
    # Liest die Texte des Browsers mit gzopen: gzclose brächte dafür auch den
    # Schreiber von gzip mit (16 KB), den hier niemand braucht
    if(q MATCHES "utils/hashtable\\.c$")
        set_property(SOURCE "${q}" APPEND PROPERTY COMPILE_OPTIONS "-Dgzclose=gzclose_r")
    endif()
    # Lesen mit sscanf nur ganze Zahlen: siscanf kann das auch, ohne den Teil
    # für Kommazahlen (8 KB), den sonst niemand braucht
    if(q MATCHES "llcache\\.c$|utils/(nsoption|time)\\.c$")
        set_property(SOURCE "${q}" APPEND PROPERTY COMPILE_OPTIONS "-Dsscanf=siscanf")
    endif()
endforeach()
