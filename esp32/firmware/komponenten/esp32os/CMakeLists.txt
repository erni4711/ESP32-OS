# ESP32-OS: C-Helfer für ESP-IDF-Makros, die in den Rust-Bindungen fehlen.
idf_component_register(SRCS "sdkarte.c" "daten_journal.c" "absturz.c" "jpeg.c" "wlan.c" "update.c" "native_dns.c" "eingebettet.c" "flash_sperre.c" "flashtest.c" "speicherbericht.c" "hati_admin_tls.c" "hati_websocket.c" "native_app.c" "frame_copy.c"
                       INCLUDE_DIRS "."
                       REQUIRES fatfs sdmmc esp_driver_sdmmc esp_system esp_psram esp_mm freertos esp_driver_jpeg vfs
                                esp_netif esp_event esp_timer esp_wifi_remote esp_hosted
                                esp_http_client esp_https_server esp-tls tcp_transport http_parser mbedtls app_update esp_partition spi_flash esp_lcd wear_levelling)

idf_component_get_property(esp_lcd_dir esp_lcd COMPONENT_DIR)
target_include_directories(${COMPONENT_LIB} PRIVATE "${esp_lcd_dir}/priv_include")
