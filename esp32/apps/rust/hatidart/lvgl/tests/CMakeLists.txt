cmake_minimum_required(VERSION 3.20)
project(hatidart_lvgl_test LANGUAGES C)

set(APPS "${CMAKE_CURRENT_LIST_DIR}/../../../..")
file(GLOB_RECURSE LVGL_SOURCES CONFIGURE_DEPENDS "${APPS}/third_party/lvgl/src/*.c")
add_library(lvgl_host STATIC ${LVGL_SOURCES})
target_compile_definitions(lvgl_host PUBLIC
    LV_CONF_INCLUDE_SIMPLE LV_KCONFIG_IGNORE LV_LVGL_H_INCLUDE_SIMPLE ESP32OS_LVGL_COMPACT)
target_include_directories(lvgl_host PUBLIC
    "${APPS}/third_party/lvgl"
    "${APPS}/third_party/lvgl/src"
    "${APPS}/lvgl"
    "${APPS}/include")

add_executable(hatidart_lvgl_test ui_test.c)
target_link_libraries(hatidart_lvgl_test PRIVATE lvgl_host)
target_compile_options(hatidart_lvgl_test PRIVATE -UNDEBUG)

add_executable(hatidart_lvgl_bridge_test bridge_test.c
    "${APPS}/lvgl/esp32os_lvgl.c" "${APPS}/lvgl/esp32os_lvgl_native.c")
target_link_libraries(hatidart_lvgl_bridge_test PRIVATE lvgl_host)
target_compile_options(hatidart_lvgl_bridge_test PRIVATE -UNDEBUG)
