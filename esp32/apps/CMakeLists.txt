cmake_minimum_required(VERSION 3.20)
project(esp32os_apps C)

if(NOT CMAKE_C_COMPILER MATCHES "riscv32-esp-elf-gcc")
    message(FATAL_ERROR "Use -DCMAKE_TOOLCHAIN_FILE=toolchain.cmake with the ESP RISC-V compiler on PATH")
endif()

function(esp32os_app name)
    add_executable(${name} ${ARGN})
    set_target_properties(${name} PROPERTIES SUFFIX ".eapp")
    target_include_directories(${name} PRIVATE "${CMAKE_CURRENT_FUNCTION_LIST_DIR}/include")
    target_compile_options(${name} PRIVATE
        -march=rv32imac -mabi=ilp32 -msmall-data-limit=0 -mno-relax
        -Os -fPIC -fvisibility=hidden -ffreestanding -fno-builtin
        -fno-stack-protector -Wall -Wextra -Werror)
    target_link_options(${name} PRIVATE
        -march=rv32imac -mabi=ilp32 -mno-relax -nostdlib -shared
        -Wl,-Bsymbolic,--no-relax,--no-undefined,-e,esp32os_app_main
        -Wl,-z,max-page-size=16,-z,common-page-size=16,-s)
endfunction()

esp32os_app(counter counter.c)

add_subdirectory(lvgl)
esp32os_app(lvgl-demo lvgl/lvgl_demo.c)
target_link_libraries(lvgl-demo PRIVATE esp32os_lvgl)
target_compile_options(lvgl-demo PRIVATE -ffunction-sections -fdata-sections)
target_link_options(lvgl-demo PRIVATE -Wl,--gc-sections)
