# Native storage apps (ABI 1)

ESP32-OS can load independent `.eapp` programs from internal FAT storage or
microSD without rebuilding the firmware for each app. The firmware must first
be rebuilt with this framework and the opt-in `-NativeApps` profile.
No partition-table change is needed.

**Run trusted apps only.** These are native RISC-V programs in the firmware's
address space, not sandboxed plugins. A faulty or malicious app can corrupt
memory, access other data, or crash the device. ELF validation checks the
supported format; it does not certify the code or authenticate its publisher.
The host simulator validates images but never executes RISC-V instructions.
Hardware-verified on a Waveshare LCD-X 10.1-inch, ESP32-P4 revision 3.2:
the Rust counter runs from internal storage, accepts touch input, saves its
count and restores it after closing and reopening. SD-card execution and
other boards/revisions still require hardware validation.

## Firmware prerequisite

The normal firmware keeps PSRAM heap non-executable. Native apps require a
deliberate opt-in: pass `-NativeApps -Nur esp32os` to the firmware build script,
together with the correct board/revision options. For example, a **build-only**
check for the default Waveshare LCD-5 is:

```powershell
.\esp32\firmware\bauen_flashen.ps1 -NativeApps -Nur esp32os -NurBauen
```

This profile uses a separate build directory (the normal output path with
`n` appended, such as `C:\eon`). It sets
`CONFIG_SPIRAM_PRE_CONFIGURE_MEMORY_PROTECTION=n`, allowing execution from
PSRAM heap, while retaining `CONFIG_ESP_SYSTEM_PMP_IDRAM_SPLIT=y` for internal
RAM protection. This relaxes PSRAM protection for all programs, not just
`.eapp` apps. Without this profile the launcher rejects native execution
before task creation instead of causing an instruction-access fault.
Use the existing board-appropriate update procedure; do not change a device's
partition table just to install apps.

## Build the Rust apps

Rust is supported through the local `esp32os-app` SDK. Apps use `no_std` and
the stable `riscv32imac-unknown-none-elf` target; no ESP-IDF or C compiler is
needed for Rust apps. From the repository root in PowerShell:

```powershell
rustup target add riscv32imac-unknown-none-elf
.\esp32\apps\rust\build.ps1
cargo run --manifest-path esp32\kern\Cargo.toml --example check_app -- esp32\target\native-rust-apps\rust-counter.eapp
cargo run --manifest-path esp32\kern\Cargo.toml --example check_app -- esp32\target\native-rust-apps\hatidart.eapp
```

The installable apps are `esp32\target\native-rust-apps\rust-counter.eapp`
and `esp32\target\native-rust-apps\hatidart.eapp`.
The script uses Cargo and the Rust toolchain's bundled linker, then copies
the executable to its `.eapp` filename. It does not rebuild or flash the OS.
The last two commands check and relocate the actual ELFs in host buffers;
they do not execute RISC-V code.

The [Rust counter](rust/counter/src/main.rs) creates a window with Increment
and Save buttons, restores its saved count, and shows storage failures.

### HATi Dart

[HATi Dart](rust/hatidart/src/main.rs) is a standalone Rust port of
MyESPhome's `hatidart.cpp`, using the native SDK rather than LVGL or ESPHome.
It requires a `-NativeApps` OS with the fullscreen window extension described
below. Older native-app firmware must be updated once; installing later app
updates still does not require reflashing. The original component is not modified.

- 501 scoring for 1-6 players, with a touch dartboard in standard number order.
- Select x1/x2/x3, then a board number. The multiplier returns to x1 after
  each dart. Bull scores 25 or 50; triple bull is rejected.
- Submit up to three darts, remove the latest with **Correction**, or end
  the entire visit with **Fail (0)**. Completed and busted visits advance
  to the next player unless there is a winner.
- Double-out is enabled by default and can be toggled to straight-out.
  **New game** asks for the player count and resets all scores and rules.
- Autosaves after each successful action, including unfinished visits.
  Closing and reopening restores players, scores, pending darts, multiplier
  and double-out selection. A failed save stays visible until a later
  successful save. An invalid or unreadable save is not overwritten until
  the user explicitly selects a new game.

The app opens borderless fullscreen above the taskbar, using the display's
actual dimensions. Its board, digits and touch targets scale uniformly and
the layout is centered, preserving a circular board in both orientations.
The entire display is painted, including any margins. ABI-1 text retains its
fixed-size font. Displays must be at least 690 x 668 pixels; smaller screens
are rejected explicitly. **Close** returns to the desktop.
The board is drawn using integer rectangle spans; there are no additional
dependencies, floating-point runtime or allocator. Click/win audio is not
ported because ABI 1 has no audio interface.

The [game rules](rust/hatidart/src/game.rs) preserve the intended 501 behavior,
with two corrections to the original implementation: leaving one is a bust
only in double-out mode, and autosaving happens **after** a visit is cleared
and the next player is selected, including single-player busts and checkouts.

Install `hatidart.eapp` using the paths below, substituting it for
`rust-counter.eapp`. Its versioned binary save is
`hatidart.eapp.data/game.bin`; it does not import or overwrite the original
SPIFFS JSON state. To launch from a HATi Dart tile, install it specifically at
`/sys/apps/hatidart.eapp` and build firmware with `-NativeApps`. HATi resumes
the same folder after Dart closes, keeping its Home Assistant connection running
in the background. The tile handoff has not yet been verified on hardware.
The Dart app has host scoring, real-entry/event-loop,
storage-error and touch-target tests and passes real ELF load/relocation
validation. Fullscreen opening, closing back to the desktop and reopening
have been verified on the LCD-X 10.1-inch, ESP32-P4 revision 3.2.
Full gameplay and SD-card execution still need hardware validation.

## Build the C example (optional)

Use CMake, Ninja, and Espressif's `riscv32-esp-elf-gcc` on `PATH`. From the
repository root in PowerShell:

```powershell
$toolchain = (Resolve-Path esp32\apps\toolchain.cmake).Path
cmake -S esp32\apps -B esp32\target\native-apps -G Ninja "-DCMAKE_TOOLCHAIN_FILE=$toolchain"
cmake --build esp32\target\native-apps
cargo run --manifest-path esp32\kern\Cargo.toml --example check_app -- esp32\target\native-apps\counter.eapp
```

The last command checks the actual ELF and performs a load/relocation into a
host buffer. It does not execute the app.

`counter.c` creates a window with Increment and Save buttons. It restores its
saved counter on reopening, reports read/write failures in the window, and
returns when the window's Close button is pressed.

## Install and launch

Copy the file to either location (create the directories if absent).
Use `hatidart.eapp` for Dart or `counter.eapp` for the C example instead
of `rust-counter.eapp`:

| Medium | File Manager path | FTP path |
| --- | --- | --- |
| Internal | `/sys/apps/rust-counter.eapp` | `/apps/rust-counter.eapp` |
| microSD | `/sd0/1/ESP32-OS/apps/rust-counter.eapp` | `/sdcard/ESP32-OS/apps/rust-counter.eapp` |

FTP must be enabled explicitly in Settings; use a trusted network and turn it
off afterwards. Alternatively copy onto the card with a computer.

Open **Start → Storage apps** (possibly under **More programs**) and tap the
app. Refresh rescans both folders; identical filenames on different media are
separate entries labeled Internal or microSD. Up to 64 apps are listed; an
excess is reported, not silently truncated. Only files directly in these two
directories are scanned. Each directory is limited to 256 entries (including
non-app files); larger scans fail explicitly and log the limit.
File Manager can also open a `.eapp` at another mounted path;
`kern::datei::starten(path, arguments)` supports the same files.
The combined absolute path, separator and arguments must fit 256 characters.
Do not remove the SD card while the app is reading or saving.

Each executable has its own adjacent data directory, created on first write:
`rust-counter.eapp.data/count.bin` in the Rust example. Internal and SD copies keep
separate state. Replacing an executable preserves its data; removing or
renaming it does not remove or move that directory. The loader never formats
either storage device and does not change SD mount recovery behavior.

Invalid apps fail explicitly. Format details are written to the system log;
failures after task creation are reported through the existing program crash
dialog. File removal/replacement between launch and task startup is checked
again before execution.

## Write a Rust app

Use the [Rust counter crate](rust/counter/Cargo.toml) as a template and add
your crate to `members` in [the Rust app workspace](rust/Cargo.toml).
Depend on `esp32os-app` with a local path. Keep the workspace's PIC/linker
configuration and `panic = "abort"` profiles; a normal bare-metal executable
without these settings cannot be loaded as an `.eapp`.

```rust
#![no_std]
#![no_main]

use esp32os_app::{App, BUTTON_CLOSE, EVENT_BUTTON, EVENT_REDRAW, Result, WAIT_FOREVER};

esp32os_app::entry!(run);

fn draw(app: &App<'_>) -> Result<()> {
    app.redraw(true)?;
    app.window(24, 12, 380, 200, "My Rust app")?;
    app.text(14, 14, 0x202020, "Hello from Rust")?;
    app.redraw(false)
}

fn run(app: &App<'_>, _arguments: &str) -> Result<()> {
    draw(app)?;
    loop {
        let event = app.event(WAIT_FOREVER)?;
        if event.kind == EVENT_BUTTON && event.value == BUTTON_CLOSE {
            return Ok(());
        }
        if event.kind == EVENT_REDRAW {
            draw(app)?;
        }
    }
}
```

The `entry!` macro emits the ABI note, validates the host table and UTF-8
arguments, and exports the entry point. `App` wraps the drawing, event, file
and logging callbacks with strings/slices and `Result`; `Error` contains
the original negative host error code. File operations return byte counts,
so handle short reads/writes. The raw C-compatible table is also available
as `esp32os_app::raw::Api`.

Use core and fixed-size buffers; `std`, a global allocator and `alloc`
collections are not provided. Panics execute an abort trap and may reset
the entire device: use `Result` and visible error messages for recoverable
errors. Native Rust is not memory-isolated from the firmware.

To build your crate, run Cargo from `esp32\apps\rust` so its
`.cargo\config.toml` is loaded:

```powershell
Push-Location esp32\apps\rust
cargo build --release -p my-app
Pop-Location
Copy-Item esp32\target\native-rust-apps\riscv32imac-unknown-none-elf\release\my-app esp32\target\native-rust-apps\my-app.eapp
```

The shipped build script builds the workspace and copies the Rust counter and
HATi Dart to their `.eapp` output filenames. Add new output names to its copy
list, or use the manual command above. The firmware does not need rebuilding
for new apps.

## Write a C app

Include [esp32os_app.h](include/esp32os_app.h), emit `ESP32OS_APP_NOTE` once,
and implement:

```c
int32_t esp32os_app_main(const esp32os_api *api,
                         const char *arguments, uint32_t arguments_len);
```

Check `abi_version == ESP32OS_APP_ABI` and `struct_size >= sizeof(*api)`.
Arguments are UTF-8 bytes with an explicit length; they need not be
NUL-terminated. Return zero on normal exit; other return codes are reported
as an app failure. Add `esp32os_app(my_app my_app.c)` to the SDK's CMake file.

ABI 1 has two `uint32_t` header fields followed by the function pointers in
the header's exact order (52 bytes on RV32). `esp32os_event` is 20 bytes.
Do not reorder fields or retain the interface after the program exits.
Only the app's main thread is exposed in this version.

## Shared host interface and limits

These limits apply to both SDKs. Rust uses `bool` for `redraw`'s flag and
returns errors through `Result`.

- **Drawing:** coordinates are relative to the window's client area.
  `window` takes outer dimensions including the title bar; colors are
  `0xRRGGBB`. Wrap a complete redraw in `redraw(1)` / `redraw(0)`.
  Text is length-delimited UTF-8, at most 4096 bytes; titles at most 128.
  For borderless fullscreen, use Rust's `App::fullscreen(title)` instead of
  `window`, starting with the first redraw. It returns `(width, height)`.
  The equivalent C call is `window(0, 0, 0, 0, title, title_len)`, returning
  the actual dimensions packed as `(width << 16) | height`; normal window
  calls still return zero. Fullscreen covers the taskbar; closing the app
  reveals it again. The ABI-1 table layout is unchanged. Earlier firmware
  rejects the zero-size request explicitly rather than silently opening a
  framed window. One zero dimension or a nonzero fullscreen origin is invalid.
- **Buttons and touch:** IDs start at 2; 1 is reserved for Close.
  `event` returns redraw, key, button, pointer or timeout events.
  Pointer coordinates and button state are client-relative; touch follows
  the desktop's existing touch-to-mouse behavior.
  `ESP32OS_WAIT_FOREVER` blocks; 0 polls; other millisecond timeouts round
  up to 10 ms. Button values are IDs; key values use `sys::taste()` encoding.
- **Files:** `file_read` and `file_write` access simple filenames in the
  app's data directory. No paths or traversal; names are at most 64 bytes.
  Reads support offsets and return bytes read (zero at EOF).
  Writes replace the whole file and return bytes written.
  Each operation is limited to 64 KiB. Writes are not transactional;
  power loss or a removed/full card may leave an incomplete file.
- **Memory:** `alloc`/`free` use the program heap. Do not mix them with a
  different allocator. Allocation failure returns null. All program heap,
  stack, window and executable allocations are reclaimed after termination,
  including forced termination without stack unwinding.
- **Errors:** other functions return zero on success or a negative error.
  File-not-found is -5, file-system errors -9, invalid input/image -33,
  unsupported execution platform -34. A failed operation is also logged.
  Buffers must be valid and remain alive for the synchronous call.

The app gets a 512 KiB heap and 64 KiB main stack in PSRAM, plus a separate
PSRAM executable allocation. Images are limited to 256 KiB on disk and
128 KiB loaded, including data, BSS and gaps. Normal system memory reserves
still apply; an app may fail to start if memory is insufficient. Process and
task-manager names are currently `native-app`; window titles identify apps.

## Executable contract

The SDK produces position-independent ELF32, little endian, `ET_DYN`,
machine RISC-V, RV32IMAC with the soft-float ILP32 calling convention.
All host-interface parameters use integer/pointer types. The entry point is
the ELF entry, not an imported firmware symbol. No firmware addresses are
baked into the app.

Load segments must start at virtual address zero, not overlap, and require
at most 128-byte alignment. The required ELF note has name `ESP32OS\0`,
name size 8, descriptor size 4, type 1, and a little-endian ABI version 1.
Only symbol-free `R_RISCV_RELATIVE` and `R_RISCV_NONE` dynamic relocations
are supported. The loader zeroes BSS and relocates absolute data pointers.
Imports, shared libraries, TLS, ELF interpreters and constructors/destructors
are rejected. Standard C/C++ runtime libraries are not linked; use the host
interface or app-local freestanding code. Other languages must produce
this same ELF and C interface.

Code runs from PSRAM. The ESP32-P4 firmware writes back the data/L2 caches
and invalidates both instruction caches before the first call. This runs on
a short-lived internal-stack task: disabling caches from the app's PSRAM
stack triggers an ESP-IDF assertion before the app can start. Executable
memory belongs to the kernel process table and is freed only after all
program tasks have stopped; it does not depend on app cleanup code.

## Focused checks

Run Rust app tests on the host (substitute your host target from `rustc -vV`
if not using Windows MSVC):

```powershell
cargo test --manifest-path esp32\apps\rust\Cargo.toml --workspace --target x86_64-pc-windows-msvc --target-dir esp32\target\native-rust-apps
```

These execute the Rust counter against a simulated host interface, covering
GUI/events, persistence, failed/partial I/O, ABI/argument rejection and host
error propagation. Also build and validate the real RISC-V file as above.

```powershell
cargo test --manifest-path esp32\kern\Cargo.toml --lib native
cargo test --manifest-path esp32\kern\Cargo.toml --test stored_apps --test datei
cargo test --manifest-path esp32\desktop\Cargo.toml --test stored_apps --features hati
```

With a host C compiler on `PATH`:

```powershell
clang -std=c11 -Wall -Wextra -Werror -I esp32\apps\include esp32\apps\counter.c esp32\apps\tests\counter_test.c -o esp32\target\counter_test.exe
.\esp32\target\counter_test.exe
```

The C test executes the example against a simulated host interface, covering
GUI calls, button events, persistent state, a failed save and ABI rejection.
Before relying on this on hardware, verify launch from each medium,
Increment/Save/Close/reopen, both copies running concurrently, forced
termination with memory recovery, and a missing/removed card. No device
flashing, formatting or file upload is performed by these host checks.
