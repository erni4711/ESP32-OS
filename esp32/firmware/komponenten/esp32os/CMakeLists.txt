# ESP32-OS: C-Helfer für ESP-IDF-Makros, die in den Rust-Bindungen fehlen.
idf_component_register(SRCS "sdkarte.c" "daten_journal.c" "absturz.c" "jpeg.c" "wlan.c" "update.c" "eingebettet.c" "flash_sperre.c" "flashtest.c" "speicherbericht.c" "panelmess.c" "dsi_takt.c" "kacheln.c" "strang.c" "glas.c" "netz_pause.c" "heap.c" "faden_ende.c" "tls.c" "p384.c" "bild_cache.c" "native_dns.c" "hati_admin_tls.c" "hati_websocket.c" "native_app.c" "frame_copy.c"
                       INCLUDE_DIRS "."
                       REQUIRES pthread fatfs sdmmc esp_driver_sdmmc esp_system esp_psram freertos esp_driver_jpeg vfs
                                esp_netif esp_event esp_timer esp_wifi_remote esp_hosted
                                esp_http_client esp_https_server esp-tls tcp_transport http_parser mbedtls app_update esp_partition spi_flash wear_levelling esp_driver_ppa esp_mm esp_hw_support esp_lcd)
idf_build_get_property(idf_pfad IDF_PATH)
idf_component_get_property(esp_lcd_dir esp_lcd COMPONENT_DIR)
target_include_directories(${COMPONENT_LIB} PRIVATE "${esp_lcd_dir}/priv_include" "${idf_pfad}/components/esp_hw_support/dma"
                           "${idf_pfad}/components/heap" "${idf_pfad}/components/heap/tlsf" "${idf_pfad}/components/heap/tlsf/include")
# (wie der Heap selbst übersetzt ist; sonst fehlt ihm der Typ seiner Sperre)
set_source_files_properties("heap.c" PROPERTIES COMPILE_DEFINITIONS MULTI_HEAP_FREERTOS)
target_link_libraries(${COMPONENT_LIB} INTERFACE "-Wl,--wrap=esp_clk_tree_src_get_freq_hz" "-Wl,--wrap=sdmmc_io_read_blocks"
                      "-Wl,--wrap=heap_caps_get_largest_free_block" "-Wl,--wrap=heap_caps_aligned_alloc_default" "-Wl,--wrap=pthread_internal_local_storage_destructor_callback" "-Wl,--wrap=_reclaim_reent" "-Wl,--wrap=esp_tls_conn_new_sync"
                      "-Wl,--wrap=mbedtls_mpi_mul_mpi" "-Wl,--wrap=mbedtls_ecp_muladd_restartable" "-Wl,--wrap=esp_cache_msync")

# Anschlussnummern für TCP: siehe tcp_nummern.h
idf_component_get_property(lwip lwip COMPONENT_LIB)
target_compile_options(${lwip} PRIVATE "SHELL:-include \"${COMPONENT_DIR}/tcp_nummern.h\"")

# Der Programmbereich ist knapp. ESP-IDF ist als Ganzes auf Tempo übersetzt
# (Speicher, Cache, DMA, Netz brauchen es); diese Teile laufen nur beim Start,
# beim Verbindungsaufbau oder selten und werden darum auf Grösse übersetzt.
function(esp32os_klein)
    foreach(t mbedtls mbedx509 http_parser esp_http_client esp-tls tcp_transport nvs_flash vfs fatfs wear_levelling
              esp_netif esp_event esp_system esp_driver_uart esp_driver_i2c esp_driver_i2s esp_driver_jpeg esp_driver_gpio esp_driver_ledc
              esp_driver_usb_serial_jtag esp_driver_sdmmc esp_hw_support esp_pm esp_adc esp_partition app_update bootloader_support
              hal sdmmc esp_driver_ppa esp_lcd esp_psram esp_mm esp_security efuse log esp_ringbuf
              esp_wifi wpa_supplicant espressif__esp_hosted espressif__esp_wifi_remote protobuf-c console driver cxx pthread
              eh_common eh_frame eh_tlv eh_proto_v1 eh_proto_v2 eh_host_autoinit eh_host_config eh_host_core eh_host_feat_rpc eh_host_feat_rpc_ext_v2
              eh_host_feat_system eh_host_feat_wifi eh_host_feat_wifi_ext_itwt)
        foreach(ziel ${t} __idf_${t})
            if(TARGET ${ziel})
                get_target_property(art ${ziel} TYPE)
                if(art STREQUAL "STATIC_LIBRARY" OR art STREQUAL "OBJECT_LIBRARY")
                    target_compile_options(${ziel} PRIVATE -Os)
                endif()
            endif()
        endforeach()
    endforeach()
endfunction()
cmake_language(DEFER DIRECTORY "${CMAKE_SOURCE_DIR}" CALL esp32os_klein)

# Dasselbe wie „+zcb“ in firmware/.cargo/config.toml für alle C-Teile (die
# spätere Angabe gewinnt): kurze Befehle für Bytes und Halbworte.
function(esp32os_zcb)
    idf_build_get_property(teile BUILD_COMPONENT_TARGETS)
    foreach(ziel ${teile} mbedtls mbedcrypto mbedx509 everest p256m)
        if(TARGET ${ziel})
            get_target_property(art ${ziel} TYPE)
            get_target_property(fertig ${ziel} IMPORTED) # fertig übersetzte Bibliotheken
            if(NOT fertig AND (art STREQUAL "STATIC_LIBRARY" OR art STREQUAL "OBJECT_LIBRARY"))
                target_compile_options(${ziel} PRIVATE "$<$<COMPILE_LANGUAGE:C,CXX>:-march=rv32imafc_zicsr_zifencei_zcb_xesppie>")
            endif()
        endif()
    endforeach()
endfunction()
cmake_language(DEFER DIRECTORY "${CMAKE_SOURCE_DIR}" CALL esp32os_zcb)
