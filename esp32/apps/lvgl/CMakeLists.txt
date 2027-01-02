cmake_minimum_required(VERSION 3.20)
project(esp32os_lvgl LANGUAGES C)

set(LVGL_ROOT "${CMAKE_CURRENT_LIST_DIR}/../third_party/lvgl")
file(GLOB_RECURSE LVGL_SOURCES CONFIGURE_DEPENDS "${LVGL_ROOT}/src/*.c")

add_library(lvgl STATIC ${LVGL_SOURCES})
target_compile_definitions(lvgl PUBLIC LV_CONF_INCLUDE_SIMPLE LV_KCONFIG_IGNORE LV_LVGL_H_INCLUDE_SIMPLE)
if(ESP32OS_LVGL_COMPACT)
    target_compile_definitions(lvgl PUBLIC ESP32OS_LVGL_COMPACT)
endif()
target_include_directories(lvgl SYSTEM PUBLIC
    "${LVGL_ROOT}"
    "${LVGL_ROOT}/src"
    "${CMAKE_CURRENT_LIST_DIR}")
target_compile_options(lvgl PRIVATE
    -march=rv32imac -mabi=ilp32 -msmall-data-limit=0 -mno-relax
    -Os -fPIC -fvisibility=hidden -ffreestanding -fno-builtin
    -fno-stack-protector -ffunction-sections -fdata-sections -Wall -Wextra)
set_target_properties(lvgl PROPERTIES ARCHIVE_OUTPUT_DIRECTORY "${CMAKE_BINARY_DIR}/lib")

add_library(esp32os_lvgl_runtime STATIC esp32os_lvgl_runtime.c)
target_compile_options(esp32os_lvgl_runtime PRIVATE
    -march=rv32imac -mabi=ilp32 -msmall-data-limit=0 -mno-relax
    -Os -fPIC -fvisibility=hidden -ffreestanding -fno-builtin
    -fno-stack-protector -ffunction-sections -fdata-sections -Wall -Wextra -Werror)
set_target_properties(esp32os_lvgl_runtime PROPERTIES ARCHIVE_OUTPUT_DIRECTORY "${CMAKE_BINARY_DIR}/lib")

add_library(esp32os_lvgl STATIC esp32os_lvgl.c esp32os_lvgl_native.c)
if(LVGL_NATIVE_DIRECT)
    target_compile_definitions(esp32os_lvgl PRIVATE LVGL_NATIVE_DIRECT=1)
endif()
if(ESP32OS_TOUCH_EVENTS)
    target_compile_definitions(esp32os_lvgl PRIVATE ESP32OS_TOUCH_EVENTS=1)
endif()
target_include_directories(esp32os_lvgl PUBLIC
    "${CMAKE_CURRENT_LIST_DIR}"
    "${CMAKE_CURRENT_LIST_DIR}/../include")
target_link_libraries(esp32os_lvgl PUBLIC lvgl esp32os_lvgl_runtime)
target_compile_options(esp32os_lvgl PRIVATE
    -march=rv32imac -mabi=ilp32 -msmall-data-limit=0 -mno-relax
    -Os -fPIC -fvisibility=hidden -ffreestanding -fno-builtin
    -fno-stack-protector -ffunction-sections -fdata-sections -Wall -Wextra -Werror)
set_target_properties(esp32os_lvgl PROPERTIES ARCHIVE_OUTPUT_DIRECTORY "${CMAKE_BINARY_DIR}/lib")

add_library(hatidart_lvgl_ui STATIC ../rust/hatidart/lvgl/ui.c)
target_include_directories(hatidart_lvgl_ui PRIVATE
    "${CMAKE_CURRENT_LIST_DIR}/../rust/hatidart/lvgl")
target_link_libraries(hatidart_lvgl_ui PUBLIC lvgl)
target_compile_options(hatidart_lvgl_ui PRIVATE
    -march=rv32imac -mabi=ilp32 -msmall-data-limit=0 -mno-relax
    -Os -fPIC -fvisibility=hidden -ffreestanding -fno-builtin
    -fno-stack-protector -ffunction-sections -fdata-sections -Wall -Wextra -Werror)
set_target_properties(hatidart_lvgl_ui PROPERTIES ARCHIVE_OUTPUT_DIRECTORY "${CMAKE_BINARY_DIR}/lib")
