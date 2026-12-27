# EApps

An **EApp** is an independently built native ESP32-OS application, stored as
a `.eapp` file. It can be installed, replaced, and launched from storage
without rebuilding the OS firmware for each application.

EApps are native RISC-V executables, not scripts, ESPHome components, or
separate firmware images. They can provide windows, games, background services,
or clients of another EApp. HATi Panel, HATi Services, HATi Admin, the shared
LVGL service, and HATi Dart are examples.

**Run trusted EApps only.** They share the firmware's address space and are
not sandboxed. Image validation checks format compatibility, not publisher
identity or whether the code is safe.

## Architecture

```mermaid
flowchart TD
    Source[Rust or freestanding C source] --> SDK[SDK and application build]
    SDK --> ELF[Position-independent RISC-V ELF]
    ELF --> Package[EApp package with optional metadata]
    Package --> Storage[Internal FAT storage or microSD]
    Storage --> Loader[ESP32-OS native loader]
    Loader --> Process[Native application process]
    Process <-->|Versioned host callbacks| Kernel[ESP32-OS kernel and firmware]
    Process <-->|Optional local IPC| Service[Other EApps and services]
    Kernel --> Hardware[Display, input, storage, network and audio]
```

The firmware must support native execution before an EApp can run. The
`-NativeApps` firmware profile allows execution from PSRAM while retaining
the existing internal-RAM protection. This is a deliberate relaxation of
PSRAM protection for the whole system, not a private sandbox around each app.
Installing an EApp does not change the partition table or install firmware.

## Executable and package format

The executable is a restricted, position-independent ELF:

- ELF32, little endian, RISC-V, `ET_DYN`.
- RV32IMAC with the soft-float ILP32 calling convention.
- A required `ESP32OS` ELF note declaring application ABI version 1.
- Load segments starting at virtual address zero, without overlap, and with
  alignment no greater than 128 bytes.
- Only the supported symbol-free relative relocations; no imported firmware
  symbols, ELF interpreters, TLS, shared-library dependencies, or runtime
  constructors/destructors.

The loader supplies the host interface at entry, rather than linking the app
against fixed firmware addresses. Other languages can be used if they produce
the same executable contract and C-compatible interface.

Optional metadata is appended without modifying the ELF:

```text
ELF executable
  + optional EAPPMEM memory-reservation trailer
  + optional desktop title/icon payload and EAPPDESK footer
```

The version-1 `EAPPMEM` trailer is 20 bytes and selects heap and main-stack
reservations in KiB. Desktop metadata contains a UTF-8 title and a 32 x 32 PNG
icon. It makes the app eligible for a desktop shortcut; it is not required to
launch an app from Storage apps. Recognized malformed or unsupported memory
metadata is rejected.

Use [desktop_icon.py](../esp32/apps/desktop_icon.py) to package metadata instead
of editing the binary by hand. The existing
[Rust build script](../esp32/apps/rust/build.ps1) packages titles, icons, and
selected memory profiles where appropriate.

## Loading and lifecycle

When an EApp is launched, the OS:

1. Resolves the path and checks the file size, executable format, and memory
   metadata before creating a process.
2. Creates a native runner with the requested reservations.
3. Reads and validates the package again before execution, detecting removal
   or incompatible replacement between the initial check and startup.
4. Allocates the loaded image in PSRAM, copies its segments, zeroes BSS,
   applies supported relocations, and synchronizes caches.
5. Calls the ELF entry point with the host interface and launch arguments.

The application owns its event loop and decides how to handle redraw, input,
IPC, and close requests. Returning ends the app; a crash or forced termination
is handled by the OS. Executable storage is owned by the kernel process table
and released only after the application's tasks have stopped, rather than
depending on application cleanup code.

Multiple apps can run concurrently within the system's resource limits.
Launching one app does not automatically stop another. A background service
can remain running after its client closes; the HATi and LVGL services use
this model.

## SDK and runtime capabilities

Rust apps use the local [esp32os-app SDK](../esp32/apps/rust/esp32os-app/).
They are `no_std` programs; the SDK's `entry!` macro creates the entry point
and ABI note. Optional `alloc` collections use the process allocator.
Freestanding C apps use [esp32os_app.h](../esp32/apps/include/esp32os_app.h).

The base interface exposes drawing, events, app-local files, and logging.
Additional interfaces are discovered by capability and version, including:

- Clocks, device status, brightness, and screen timeout.
- Fonts, RGB565 drawing, redraw control, and image buffers.
- Process launch and status, local IPC, and peer notifications.
- Atomic app-local storage, named storage, and registered settings adapters.
- Audio, SD media, and explicitly enabled HTTP/HTTPS/WebSocket transports.

Capability discovery does not guarantee that a particular storage namespace,
backend, or operation is available. Apps must handle unsupported capabilities,
timeouts, and other errors explicitly. The ABI returns status codes or byte
counts; readable kernel log messages do not change those return values.

EApps can share functionality through bounded, versioned IPC instead of
embedding it in every executable. For example, HATi clients send scene requests
to `lvgl-service.eapp`; LVGL is not linked into each client or the privileged
kernel. See [HATi architecture](HATi.md) for the application/service split.

## Memory and limits

Current loader limits and default private reservations are:

| Resource | Limit or default |
| --- | --- |
| Complete package, including metadata | 512 KiB maximum |
| Loaded image, including its in-memory segments | 384 KiB maximum |
| Heap without memory metadata | 512 KiB |
| Main stack without memory metadata | 64 KiB |
| Configurable heap reservation | 32 through 8192 KiB |
| Configurable main-stack reservation | 16 through 256 KiB |

Heap and stack requests are not a complete physical-RAM budget. Executable
storage, kernel-owned window pixels, native image buffers, and shared system
allocations are separate categories. Available contiguous RAM can prevent
launch even when the package fits the file and image limits; the loader does
not silently shrink a requested reservation.

The optional `NativeGlobalHeap` profile uses shared native allocations instead
of the normal private heap quota. It is a separate firmware choice, not an
automatic consequence of installing an EApp.

Task Manager and `EAPP-MEM` diagnostics identify apps by package basename and
report memory categories and peaks. The process arena already includes private
thread stacks on firmware; do not count those stacks twice.

## Build and validate

Run these commands from the repository root in PowerShell:

```powershell
rustup target add riscv32imac-unknown-none-elf
.\esp32\apps\rust\build.ps1
```

For the shared LVGL service and demo, add `-Lvgl`. LVGL builds also require
the documented CMake, Ninja, and RISC-V C toolchain prerequisites.
Generated packages are written to `esp32\target\native-rust-apps`.
The build script does not install apps or flash firmware.

Validate a package on the host before installing it:

```powershell
cargo run --manifest-path esp32\kern\Cargo.toml --example check_app -- esp32\target\native-rust-apps\rust-counter.eapp
```

This checks the real ELF and relocates it into host buffers. It does not
execute RISC-V instructions, authenticate the package, or establish that the
app works correctly on hardware.

For a new Rust app, use the
[counter crate](../esp32/apps/rust/counter/) as a template and preserve the
application workspace's position-independent linker settings. A normal
bare-metal executable is not automatically a compatible EApp.

## Install, launch, and update

| Storage | File Manager path | FTP path |
| --- | --- | --- |
| Internal | `/sys/apps/example.eapp` | `/apps/example.eapp` |
| microSD | `/sd0/1/ESP32-OS/apps/example.eapp` | `/sdcard/ESP32-OS/apps/example.eapp` |

Create the apps directory if needed. Enable FTP explicitly, use a trusted
network, and disable it after deployment. A microSD card can also be prepared
on a computer. Do not remove it while an app is reading or saving.

Launch through **Start -> Storage apps**, a packaged desktop shortcut, or
File Manager. Storage apps scans the two directories above; File Manager can
also launch a compatible `.eapp` elsewhere on mounted storage. **Refresh**
rescans installed apps and their shortcuts.

Deploy the packaged `.eapp`, not the raw Cargo executable when the app has
metadata: the raw ELF may still launch, but loses the packaged title, icon,
and memory profile. Close an app before replacing its executable. A running
service still uses its loaded code; replacing its file does not upgrade that
resident process. Restart affected services or reboot when updating a shared
service and its clients.

## Saved data and compatibility

Each executable has an adjacent data directory, created on first write:
for example, `rust-counter.eapp.data/count.bin`. Internal and microSD copies
have separate state.

Replacing the executable preserves its saved data. Renaming or removing the
executable does not rename, move, or remove its data directory. Keep the
installed filename stable when preserving saves.

Fonts, media, configuration documents, and service dependencies are separate
from an EApp package unless the application explicitly embeds them. Firmware,
apps, and data therefore have independent deployment lifecycles. Compatible
capability and IPC versions must be installed together; there is no automatic
dependency installer.

## Further reading

- [Shared LVGL service](lvgl-service.md)
- [Complete native-app development guide](../esp32/apps/README.md)
- [Firmware prerequisites and deployment](../esp32/firmware/README.md)
- [Native ELF loader](../esp32/kern/src/native_image.rs)
- [Native host interface and runner](../esp32/kern/src/native.rs)
- [HATi architecture](HATi.md)
