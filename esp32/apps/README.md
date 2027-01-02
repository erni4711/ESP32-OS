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
the stable `riscv32imac-unknown-none-elf` target. Most Rust apps need no
ESP-IDF or C compiler; the optional LVGL Rust app builds the C LVGL core and
requires CMake, Ninja, and the RISC-V C compiler on `PATH`. From the repository
root in PowerShell:

```powershell
rustup target add riscv32imac-unknown-none-elf
.\esp32\apps\rust\build.ps1
cargo run --manifest-path esp32\kern\Cargo.toml --example check_app -- esp32\target\native-rust-apps\rust-counter.eapp
cargo run --manifest-path esp32\kern\Cargo.toml --example check_app -- esp32\target\native-rust-apps\HATi-Dart.eapp
cargo run --manifest-path esp32\kern\Cargo.toml --example check_app -- esp32\target\native-rust-apps\hati-desktop.eapp
cargo run --manifest-path esp32\kern\Cargo.toml --example check_app -- esp32\target\native-rust-apps\hati-camera.eapp
cargo run --manifest-path esp32\kern\Cargo.toml --example check_app -- esp32\target\native-rust-apps\fb-timings.eapp
```

The generated apps are `esp32\target\native-rust-apps\rust-counter.eapp`,
`esp32\target\native-rust-apps\HATi-Dart.eapp`,
`esp32\target\native-rust-apps\hati-desktop.eapp`, and
`esp32\target\native-rust-apps\hati-camera.eapp`. HATi Panel remains an
experimental live preview and is not installed by the script. Its optional
autostart requires the experimental firmware mode described below.
The script uses Cargo and the Rust toolchain's bundled linker, then copies
the executable to its `.eapp` filename. It does not rebuild or flash the OS.
The last five commands check and relocate the actual ELFs in host buffers;
they do not execute RISC-V code.

The old built-in HATi dashboard and admin server have been removed.
HATi now uses the separately installed native apps; firmware retains shared
configuration, certificates and explicitly enabled transports.
The experimental Services, Admin and Panel targets described below are
incomplete development images; Panel currently provides a live preview with
device Settings rather than the full HATi panel.
Their shared `no_std` crate contains portable document and layout logic, admin
authentication, energy statistics, tile and folder validation, and Home
Assistant message and settings logic. It does not provide networking or the
complete app lifecycle.

The [Rust counter](rust/counter/src/main.rs) creates a window with Increment
and Save buttons, restores its saved count, and shows storage failures.

### Framebuffer timing EApp

The [framebuffer timings app](rust/fb-timings/src/main.rs) is built as
`esp32\target\native-rust-apps\fb-timings.eapp`. Open it from the file manager
and press **Measure again / start**. It runs fresh CPU `memcpy`, PPA SRM,
AXI-GDMA and DMA2D measurements, displaying minimum/median/maximum copy,
post-copy cache and combined times in milliseconds. There is no automatic
measurement, installation, flashing, or desktop shortcut metadata.

It requires **LCD-X desktop firmware** exposing optional
capability 21, version 1 (`App::frame_copy_benchmark()`). This is independent of
the renderer; no retired native/direct/atomic display option is needed.
Firmware predating this
capability still needs an update; the app does not substitute stored boot-time
results. Older or unsupported firmware displays an explicit unavailable
message. Each synchronous `measure`
call selects method 0–3 in the order above and returns a 56-byte timing record:
physical width/height, RGB565 byte count, measured/verified full-copy counts,
and three `[min, median, max]` microsecond arrays for copy/cache/combined time.
Invalid requests return `-33`, unavailable platforms `-34`, concurrent
measurements `-35`, insufficient PSRAM `-30`, and driver/verification errors `-9`.

Two private, 128-byte-aligned full-frame PSRAM buffers are allocated and freed
per method: 4,096,000 pixel bytes on LCD-X, with an additional 2 MiB free-memory
reserve checked before allocation. No scanout pixels are modified. A nonuniform
RGB565/tail check and all 34 full copies (2 warmups + 32 samples) must verify.
The kernel framebuffer exclusion serializes driver setup, measurement and
cleanup against drawing and the renderer's DMA2D handoff; LCD scanout continues.
Drawing pauses for several
seconds per method; progress is shown between methods. Close is checked between
methods. A stalled DMA operation has a two-second deadline and restarts the
device before freeing memory that DMA might still access.

DMA copy time includes driver cache preparation and 1-ms completion polling.
The separate cache column is only final destination invalidation for DMA,
or destination writeback for CPU copies. Setup, buffer preparation,
verification, lock waiting and VSync are excluded. Results are scratch-buffer
measurements, not the physical-scanout startup baseline or complete atomic-swap
latency; see the [firmware timing documentation](../firmware/README.md#measured-copycache-timings).

### HATi Camera

`hati-camera.eapp` is a separate Rust snapshot app for persisted Camera tiles
(type **18**). Desktop accepts both `entity_id` and the legacy `camera_entity`,
requiring a valid `camera.*` entity. It starts the Camera preview worker only
when a visible folder needs it; Gallery continues using its own worker.
Tapping a camera opens a separate Camera fullscreen process. Closing it restores
Desktop and resumes previews; leaving Desktop also ends its preview workers.
Missing apps, invalid configuration, HTTP failures and unsupported images are
shown rather than silently ignored.

When launched without arguments, Camera lists the Home Assistant camera entities
visible to the configured account. Select one to view it; close the image to
return to the list. An empty list is shown explicitly. Services discovers entities
using `get_states` on its existing authenticated WebSocket, and sends only
camera IDs to Camera. Discovery is limited to 128 cameras and a 1 MiB HA response;
larger installations report an error rather than showing a partial list. A
direct launch with `--entity camera.example` remains available.
An experimental standalone LVGL view can be launched with `--lvgl` (picker) or
`--lvgl --entity camera.example`. It requires the shared LVGL service and uses
the same snapshot source and refresh interval. The default Panel-launched and
standalone views still use the native renderer; the LVGL view has not
been verified on hardware and does not yet support timed control hiding.

Build the apps and a compatible Services image from the repository root:

```powershell
.\esp32\apps\rust\build.ps1 -HatiCamera
cargo run --manifest-path esp32\kern\Cargo.toml --example check_app -- esp32\target\native-rust-apps\hati-camera.eapp
```

Install the matching `hati-camera.eapp`, `hati-desktop.eapp` and
`hati-services.eapp` from `esp32\target\native-rust-apps` into `/sys/apps`.
The build script enables Services' existing `experimental-gallery` media transport
and copies its image alongside the apps. `-HatiCamera` remains accepted for
compatibility.
The installed OS needs native apps, HATi Eapp storage, asynchronous WebSocket
and streaming HTTP (`-NativeApps -HatiEapps -HatiEappWebSocket -HatiEappStreamHttp`,
with the existing HATi firmware prerequisites). The Camera-enabled Desktop also
requires an OS loader with at least a 320 KiB loaded-image limit; older
256 KiB loaders reject it. No new app ABI operation is needed.
Building does not upload apps, change configuration or flash the device.

Snapshots are authenticated HTTP GETs to Home Assistant's
`/api/camera_proxy/<entity>`, mediated by Services using its existing HA
configuration and certificate validation. Tokens and private image URLs never
go to Desktop or Camera. The app reuses Gallery's bounded decoder, frame IPC
and fullscreen handoff implementation as a library; it does not need a Gallery
process for camera-only folders or create another HA WebSocket session.

Successful snapshots refresh after **two seconds**, both in tiles and fullscreen.
Transfers are serialized and bounded by existing Services timeouts; slow cameras,
multiple tiles and contention can lengthen the effective interval. Failures use
the existing five-second preview retry backoff. Camera and Gallery share the
Services media lease, so an active fullscreen/browse session can temporarily
make another preview busy. Camera and Gallery fullscreen retain the displayed
image while loading its replacement rather than blanking between successful images.

Only baseline JPEG snapshots are supported, up to 512 KiB compressed and
1920 x 1088 total source pixels. The shared decoder's progressive/CMYK/multiscan JPEG
restrictions still apply. Camera and Gallery request tile-resolution previews,
preserving image aspect ratio. Each worker permits up to 1,024,000 output
pixels across its tiles. The Panel stages preview frames in process-owned PSRAM;
large decoder canvases also use PSRAM. Insufficient memory or an unsupported
image-buffer capability is shown as a preview error instead of reducing resolution.
Full-resolution previews require the updated Panel, Gallery/Camera workers and
firmware image-buffer limits.
On frame replacement, only previously covered areas outside the new preview are
cleared. Fullscreen image updates clear only the margins outside the new image.
This is not MJPEG, RTSP, audio or continuous video. Direct launch with
`--entity camera.example` is also supported. Host tests and native ELF validation
do not replace a physical camera/device memory and playback check.

### HATi Dart

[HATi Dart](rust/hatidart/src/main.rs) is a standalone Rust port of
MyESPhome's `hatidart.cpp`, using the shared LVGL service without ESPHome.
It requires a `-NativeApps` OS with IPC v4 and the matching `lvgl-service.eapp`.
The original component is not modified.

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

The service opens a fullscreen LVGL screen using the display's actual dimensions.
On wide landscape displays, the board is flanked by the score and controls;
other displays use a compact centered layout. The 640×400 logical desktop uses
a compact three-column layout; smaller displays are not supported. **Close**
returns to the desktop.
**THIS VISIT** shows three numbered dart slots, each marked **Empty** until a
dart is entered. Entered slots show the score and a **D** for a double. The
slots clear when the visit ends; ordinary scoring updates do not clear the screen.
The last entered number is highlighted in gold on the board: both single
areas for x1, the double ring for x2, or the triple ring for x3. Bull is
highlighted for an entered bull. The highlight retains the throw's multiplier
until another dart is entered, the visit ends, or that dart is corrected.
Double and triple rings alternate red and green, with red under 20; normal
single-score fields retain their cream/dark colors.
Click/win audio is not ported.

The [game rules](rust/hatidart/src/game.rs) preserve the intended 501 behavior,
with two corrections to the original implementation: leaving one is a bust
only in double-out mode, and autosaving happens **after** a visit is cleared
and the next player is selected, including single-player busts and checkouts.

Install `HATi-Dart.eapp` using the paths below, substituting it for
`rust-counter.eapp`. Its versioned binary save is
`HATi-Dart.eapp.data/game.bin`; it does not import or overwrite the original
SPIFFS JSON state. To launch from a HATi Dart tile, install it specifically at
`/sys/apps/HATi-Dart.eapp` and build firmware with `-NativeApps`. HATi resumes
the same folder after Dart closes, keeping its Home Assistant connection running
in the background. The tile handoff has not yet been verified on hardware.
The native `hati-desktop.eapp` also launches this app from Darts tiles. It
backgrounds its own window while Dart runs and keeps processing Home Assistant
updates without repainting over the game. Closing Dart restores the same folder
with fresh touch targets. Launch failures and abnormal exits are logged and
shown in the panel's status overlay.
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

## Shared LVGL service

LVGL v9.3.0 is hosted by one user-space `/sys/apps/lvgl-service.eapp`, not
linked into each client or the privileged kernel. The service owns the LVGL
runtime, display, touch input, and HATi Dart renderer. Rust clients use the
bounded `esp32os.lvgl` IPC endpoint; opening a client launches the service if
it is not already running. Up to four clients can have sessions open, subject
to available LVGL memory and IPC endpoints. Each session has a separate screen;
the most recently opened screen receives touch input. Closing it restores the
previous screen. Background sessions can update their own UI but do not receive
touch input. Opening a session raises the service window above native windows;
after the last session closes or its client exits, the service removes its
window and releases its display and LVGL heap. It stays running without covering
the OS desktop; the next client creates a fresh window. Window-control failures
are reported. Shared LVGL Service and HATi Admin do not appear as desktop
shortcuts; their installed apps remain available through storage and their
normal launch paths.

`LVGL_NATIVE_DIRECT=1` opts the shared service and compatible LCD-X firmware
into physical native rendering. LVGL writes into a PID/generation-bound
kernel framebuffer lease, with landscape destination mapping and no strip,
window composition, seeding, or full-frame rotation copy. The final native
flush waits for conservative scanout confirmation before acknowledgment.
The default remains unchanged. Build and install the matching firmware/service
together; see [the physical native-mode guide](../../docs/lvgl-service.md#physical-native-mode-opt-in)
for constraints, diagnostics, and pending hardware acceptance.

Panel queries the shared service's scene dimensions before laying out its
loading screen and tiles. Install matching Panel/service builds with `SceneSize`
support; the scaled OS splash window must not determine a native LVGL layout.

All enabled LVGL controls receive local touch-down feedback through a noninteractive
LVGL top-layer highlight, so decorative tile drawing cannot hide it. Releasing,
losing the press, deleting the control or switching screens removes the highlight;
commands and click events still occur only on release. Native button captions
are explicitly styled with light text, including Settings controls.

The service has no window-sized backbuffer. By default, LVGL renders into its
small partial buffer and flushes bounded RGB565 strips to the kernel-owned
window framebuffer. Builds with `--no-default-features` instead blend directly
into that framebuffer when RGB565 v3 is available, falling back to strips on
older firmware. Both paths
complete each nonempty refresh with one `lv_display_flush_ready` call, inside
one redraw transaction. The compositor normally holds the update until it
finishes, but can present an incomplete frame when the redraw timeout expires.
Small label updates keep their bounded damage; an idle refresh submits nothing.

The service's `strip-renderer` Cargo feature is enabled by default following
the LCD-X Dart comparison: the first two full-render mean timer times fell
from 1,436 ms to 464 ms, with matching sampled allocations and user-confirmed
visual correctness. This is render time, not input-to-visible latency.
Both paths use the same default partial-buffer size; this feature does not
add a framebuffer or increase the LVGL pool.
It selects the renderer for the whole service, including nested sessions.
Panel, Gallery, and Camera still need equivalent on-device checks; use
`--no-default-features` to build the direct-renderer rollback if needed.

From an ESP-IDF toolchain shell with `riscv32-esp-elf-gcc`, CMake, and Ninja
available, build and package an isolated comparison without uploading:

```powershell
Push-Location esp32\apps\rust
try {
    cargo build --manifest-path lvgl-service\Cargo.toml --features strip-renderer --release --bin lvgl-service --target riscv32imac-unknown-none-elf --target-dir ..\..\target\lvgl-render-comparison
    if ($LASTEXITCODE -ne 0) { throw 'Strip comparison build failed' }
    Copy-Item ..\..\target\lvgl-render-comparison\riscv32imac-unknown-none-elf\release\lvgl-service ..\..\target\lvgl-render-comparison\lvgl-service.eapp
} finally {
    Pop-Location
}
```

Run Cargo from this directory so the native-app relocation/linker settings
apply. For a matched direct control, replace `--features strip-renderer` with
`--no-default-features` and use
`lvgl-render-direct` instead of `lvgl-render-comparison` in all output paths.
Neither build overwrites the normal `native-rust-apps` deployment artifact.
Keep the same firmware, UI state, instrumentation, and buffer size for both
measurements. In strip mode, software blending is included in `timer_us` but
not `draw_us`; compare total timer time, not draw time alone. The logged
`present_us` is submission time, not panel-visible completion.

While HATi Panel is the active shared-LVGL screen, the service temporarily
requests a 500 ms redraw timeout; Dart requests 60 seconds. The service restores
the normal 400 ms limit after each render pass, including failures. A stalled
render can therefore delay display updates for up to the active screen's limit.
Other shared-LVGL scenes retain the default. Partial redraw capability v2 provides
this window-scoped timeout; it accepts 0 (restore default) or 100–60000 ms.
On older firmware the service logs the missing capability and keeps that
firmware's default. Both updated firmware and service are needed to request a custom hold.
The compositor also caps its wait from when it acquires the frame target, so
a redraw that starts later may have less than the full 500 ms. This limit is
separate from the firmware's 250 ms hardware framebuffer handoff deadline.

Panel allows up to 60 seconds for each shared-LVGL scene request because the
service cannot answer IPC while it is rendering synchronously. UI events and
peer failures remain serviced during the wait; cancellation and timeout are
still reported. Panel's document requests retain their 5-second deadline, and
other clients retain their existing deadlines.

This LVGL service requires firmware providing RGB565 v1 and Process v2 and fails explicitly
on older firmware; install matching firmware before updating the service.
Existing applications using RGB565 v1 keep their bounded strip-drawing behavior.
RGB565 v2 retains the v1 table prefix and adds
`present(width, height, pixels, length, x, y, dirty_width, dirty_height)`.
The source must be a complete, stable image-buffer allocation owned by the
calling process, matching its borderless window's dimensions. Invalid geometry,
foreign/released buffers and single-scanout mode are rejected rather than
silently falling back to visible strip updates.
RGB565 v3 retains the previous table prefix and adds synchronous, clipped
solid-color and RGB565/XRGB8888 image blending with optional 8-bit masks.
Each source or mask span is limited to 64 KiB. Direct blending supports normal
blend mode; unsupported source formats or blend modes fail explicitly.
The existing standalone C adapter keeps strip rendering by default; callers
that only need these direct-blend formats can opt in with
`esp32os_lvgl_create_direct`.

The current Rust client SDK publishes an endpoint for each process and watches
the service. An app that already publishes an IPC endpoint cannot use this SDK
without integrating and multiplexing its existing endpoint; the kernel permits
one published endpoint per process. `hati-ipc` provides `LvglScene` for apps
using `DocumentTransport`: the caller discovers and watches the service and
routes its events through the transport's existing event handler. Scenes
support labels, clipped text boxes (14, 20 and 28 pixels), buttons, rounded
rectangles and staged RGB565 images. Image writes must be ordered
and complete before commit; a failed transfer leaves the prior image visible.
Clients can also submit up to 128 solid rectangles as one non-interactive
LVGL object; each batch preserves its rectangles' drawing order.
Scenes can stage and atomically replace up to 36 bounded groups, including
their images. Group replacement returns busy while touch is held; abort discards
the staged group without removing the current one. During replacement, old and new
images coexist and require additional PSRAM.
Restoring a replacement group's stacking order does not invalidate the entire
screen; otherwise small live tile updates can block input and exceed IPC deadlines.
Deferred group coordinates are resolved while hidden, so revealing a replacement
does not also damage its stale position at the screen origin.
Each scene can retain up to 35 independently replaceable images, subject to
available memory; the original single-image request addresses slot zero.
An off-screen frame can contain its own images while the current scene remains
visible. Presenting the frame requires all its image transfers to be committed;
aborting it releases only the staged images. Both sets occupy memory until the
frame is presented or aborted.
Clients can rebuild scene controls without removing committed images and opt in
to touch notifications. A notification is sent on release, after any click
generated by that touch.
Scenes can separately opt in to coordinate events using
`LvglScene::pointer_events(transport, true)`; pass `false` to unsubscribe.
The new request is opcode 26 with one canonical boolean byte. Existing
five-byte click, close and touch messages are unchanged, and clients that
do not subscribe receive no new events. Older services reject this request
explicitly; clients must handle that error rather than assuming drag support.

Pointer messages have 14 bytes: event kind 4, a one-byte `PointerPhase`
(`Press` = 1, `Move` = 2, `Release` = 3), then little-endian `i32` x, `i32` y
and `u32` buttons. Coordinates are relative to the service window's content
area, not to an individual tile or group. Press/move have nonzero buttons;
release has zero. `hati_ipc::lvgl_event` maps them to SDK `EVENT_POINTER`
with the phase in `Event::value`, retaining coordinates and buttons.
Clients can use the re-exported `hati_ipc::PointerPhase` to interpret that value.
For numeric drag previews, `LvglScene::label_text` updates an existing label
without deleting any objects while touch is held. Opcode 27 contains a group
slot (0-35, or 255 for the screen root), little-endian `i16` x/y, a one-byte
UTF-8 length and that many text bytes (at most 255, without NUL). The label is
addressed by its configured position relative to that parent. Missing or
ambiguous labels and updates during a staged frame return an explicit error;
the operation does not create labels or modify pending groups.
`LvglScene::value_control` (opcode 28) creates a retained arc or slider with
an initial normalized value (0-1000, or -1 when unavailable).
`LvglScene::control_preview` (opcode 29) updates that existing control and
its numeric label in one service request, using parent-relative positions.
Missing/ambiguous objects, invalid values and staged frames are rejected
before any visual mutation. No control or touch target is replaced during
a preview, and the update itself does not send a Home Assistant command.
`LvglScene::feedback` (opcode 31) registers a parent-relative action rectangle,
passive rectangle, slider or arc in the current group. The service highlights
the smallest registered target immediately on press; a dragged knob's highlight
follows in-place previews. These markers do not receive clicks or send commands.
Only the active subscribed scene receives the stream; stationary samples
and hover are omitted. Subscribing during a held touch waits for the next
press. A held gesture is not transferred across focus changes or subscription
changes; clients must discard unfinished drags when leaving a scene and
start fresh on every press. Pointer release precedes a click generated in
the same service iteration; legacy touch notification still follows it.
Event delivery uses the existing bounded IPC queue; delivery failure is logged
and closes the affected session rather than silently dropping a release.
Scene exchanges use IPC readiness wakeups rather than a fixed delay per chunk;
the endpoint handler must process LVGL events and peer-exit notifications.
Experimental standalone Gallery modes use it with `--lvgl --sd-browse`,
`--lvgl --sd <folder>`, `--lvgl --browse` (HA media folders),
`--lvgl --media <root>`, or `--lvgl --entity <entity>`. They support JPEG,
PNG and GIF playback, but have not been verified on hardware. They do not yet
match every native-view feature. Playback navigation controls hide after five
seconds and reappear on touch; the title and close button remain visible.
Install the matching service build with these clients; older
service builds do not support their scene-control requests.
Panel uses the shared LVGL service for its tiles, previews, Settings and Energy.
Tile updates replace bounded groups atomically; Camera and Gallery fullscreen
workers also use LVGL by default. Panel requires the matching service and firmware
with the version 2 font-metrics interface. If the service cannot start, an
explicit native error screen remains available. Default standalone Gallery still
uses the native renderer. The service's window uses the first session's title
until all sessions close.

The demo client and the LVGL HATi Dart build use this service. The standalone C
example below remains a statically linked reference adapter. LVGL v9.3.0 is
pinned as a source submodule; initialize it before building:

```powershell
git submodule update --init esp32/apps/third_party/lvgl
```

The service's adapter uses the existing fullscreen window, pointer-event,
monotonic-clock and RGB565 interfaces. It reports unsupported capabilities
explicitly, handles LVGL timers and touch on its event loop, and chunks flushes
to the ABI's 64 KiB per-call limit. C apps can include
[`lvgl/esp32os_lvgl.h`](lvgl/esp32os_lvgl.h) and link `esp32os_lvgl`; after
creating the adapter, they can use LVGL's configured public API. The
`esp32os-lvgl-remote` Rust crate in `rust/lvgl-remote` wraps the versioned IPC
protocol for service clients.

The service keeps a 256 KiB LVGL heap and the display draw buffer in its PSRAM
heap. Its default draw buffer is 16 RGB565 rows (40 KiB at 1280 pixels wide);
a requested buffer is limited to 32 rows and 64 KiB per flush. Invalid buffer
sizes return an error. These allocations use the service's native heap; its
compiled code, fonts and other static data count against the native loader's
384 KiB image limit. Firmware with the earlier 320 KiB limit cannot load larger
images. New sessions are rejected when the LVGL pool lacks
headroom, rather than displacing an existing session.

The C example is built by the regular CMake build and checked with the native
ELF loader:

```powershell
$toolchain = (Resolve-Path esp32\apps\toolchain.cmake).Path
cmake -S esp32\apps -B esp32\target\native-apps -G Ninja "-DCMAKE_TOOLCHAIN_FILE=$toolchain"
cmake --build esp32\target\native-apps --target lvgl-demo
cargo run --manifest-path esp32\kern\Cargo.toml --example check_app -- esp32\target\native-apps\lvgl-demo.eapp
```

Build the service, its Rust demo client, and HATi Dart with
`.\esp32\apps\rust\build.ps1 -Lvgl`. It writes `lvgl-service.eapp`,
`lvgl-demo.eapp`, and `HATi-Dart.eapp` to
`esp32\target\native-rust-apps`. Install `lvgl-service.eapp` and the client EApp in
`/sys/apps`; the clients start the shared service as needed. Validate them with:

```powershell
cargo run --manifest-path esp32\kern\Cargo.toml --example check_app -- esp32\target\native-rust-apps\lvgl-demo.eapp
cargo run --manifest-path esp32\kern\Cargo.toml --example check_app -- esp32\target\native-rust-apps\lvgl-service.eapp
cargo run --manifest-path esp32\kern\Cargo.toml --example check_app -- esp32\target\native-rust-apps\HATi-Dart.eapp
```

The Rust EApp demo shows a counter with Increment and Close buttons. Rendering
and touch run in the shared service; the client sends count updates and receives
button events over IPC. Close tears down the LVGL session.

HATi Dart preserves the existing scoring and `game.bin` format. Saves are
associated with the installed EApp filename. To retain an existing save after
renaming the executable, copy its `game.bin` from the old adjacent data directory
to `HATi-Dart.eapp.data` on the same storage device. The old directory may be
`hatidart.eapp.data`, `hatidart-lvgl.eapp.data`, or `HATi-Dart-lvgl.eapp.data`,
depending on how the game was launched. Back up the old directory first and
do not overwrite a newer save. Its compact LVGL configuration uses
the RGB565 renderer, the simple theme, and Montserrat fonts. Normal scoring
updates are applied by the shared renderer; full redraws remain necessary when
the OS requests them or the new-game screen opens.

Every LVGL render with display flushes logs one `LVGL timing:` line. Times are
microseconds: `timer_us` is the complete LVGL timer handler (including
`flush_us`), `draw_us` is the RGB565 draw or blend calls, and
`begin_us` and `present_us` measure the redraw begin/end calls. The line also
reports the longest flush, flush and draw counts, and flushed pixels. Idle
iterations do not log; logging and clock reads add some measurement overhead.

The HATi Dart UI and bridge host checks use the bundled LVGL and a host C
compiler:

```powershell
cmake -S esp32\apps\rust\hatidart\lvgl\tests -B esp32\target\hatidart-lvgl-tests -G Ninja -DCMAKE_C_COMPILER=gcc
cmake --build esp32\target\hatidart-lvgl-tests --parallel 2
.\esp32\target\hatidart-lvgl-tests\hatidart_lvgl_test.exe
.\esp32\target\hatidart-lvgl-tests\hatidart_lvgl_bridge_test.exe
```

The UI test covers a full render, a no-change update with no display flush,
and bounded sector redraws for dart highlights. Host timings do not replace
measurements on the LCD-X.

Both build paths require `riscv32-esp-elf-gcc` on `PATH`; the Rust path also
requires CMake and Ninja. ELF validation checks loading and relocations, not
display operation. Physical-device touch, redraw and performance validation is
still required.

## Install and launch

Copy the file to either location (create the directories if absent).
Use `HATi-Dart.eapp` for Dart or `counter.eapp` for the C example instead
of `rust-counter.eapp`:

| Medium | File Manager path | FTP path |
| --- | --- | --- |
| Internal | `/sys/apps/rust-counter.eapp` | `/apps/rust-counter.eapp` |
| microSD | `/sd0/1/ESP32-OS/apps/rust-counter.eapp` | `/sdcard/ESP32-OS/apps/rust-counter.eapp` |

FTP must be enabled explicitly in Settings; use a trusted network and turn it
off afterwards. Alternatively copy onto the card with a computer.

Open **Start → Storage apps** (possibly under **More programs**) and tap the
app. Swipe or use the mouse wheel to scroll the installed-app list; its scrollbar
shows the current position. Previous and Next also move by one visible page.
Refresh rescans both folders and returns to the top; identical filenames on different media are
separate entries labeled Internal or microSD. Up to 64 apps are listed; an
excess is reported, not silently truncated. Only files directly in these two
directories are scanned. Each directory is limited to 256 entries (including
non-app files); larger scans fail explicitly and log the limit.
File Manager can also open a `.eapp` at another mounted path;
`kern::datei::starten(path, arguments)` supports the same files.
Task Manager identifies running eapps by their executable filename (up to
24 characters in the list), rather than their shared native runner name;
paths and launch arguments are not shown.
The combined absolute path, separator and arguments must fit 256 characters.
Do not remove the SD card while the app is reading or saving.

### Optional desktop shortcut

Apps can opt into a desktop shortcut by appending an optional title and custom
32×32 PNG icon to the ELF `.eapp`. Existing apps without metadata remain
unchanged and do not appear automatically; background services should not opt in.
The icon can include transparency, must be at most 16 KiB, and the UTF-8 title
must be 1–64 bytes without control characters. The complete file, including
metadata, must stay within the existing 512 KiB Eapp file limit.

For example, after building the counter, create a **new** file using Python:

```powershell
python esp32\apps\desktop_icon.py esp32\target\native-rust-apps\rust-counter.eapp --name "Counter" --icon C:\path\counter.png --output esp32\target\native-rust-apps\counter-desktop.eapp
cargo run --manifest-path esp32\kern\Cargo.toml --example check_app -- esp32\target\native-rust-apps\counter-desktop.eapp
```

The tool refuses to overwrite an existing output or add metadata twice. Copy
the new file into either apps directory above. Shortcuts are scanned when the
desktop starts; to refresh after installing, replacing or removing an app, open
**Start → Storage apps** and press **Refresh**. Each shortcut launches its exact
internal or SD path; the two copies are separate. HATi Dart, Panel, Gallery,
Camera and Admin are packaged with shortcuts by the Rust build script. They use
the shared HATi icon. Panel, Gallery, Camera and Admin ensure Services is ready
before starting. Panel retains its existing single-instance behavior, and Admin starts its background server
and reports readiness. ESP32-OS no longer provides a built-in HATi icon; install
the packaged Panel Eapp to display its shortcut. Its filename remains
`hati-desktop.eapp` for compatibility. If more shortcuts exist than fit on the
screen, the remainder are reported in the system log and remain
available in Storage apps. Invalid metadata or icon images are logged and do
not produce a shortcut.

When deploying by FTP, use the packaged files in
`esp32\target\native-rust-apps\*.eapp`, not the raw executables under
`riscv32imac-unknown-none-elf\release`. Uploading a raw executable removes its
desktop title and icon even though the app still launches from Storage apps.

This needs firmware with desktop-shortcut support. Older loaders still execute
the unchanged ELF and ignore the appended metadata, but do not show its icon.
Renaming an app also changes its associated `.eapp.data` storage directory.

For other build tools, the optional trailer is a little-endian `u16` title
length, the UTF-8 title, the PNG bytes, and a 16-byte footer: `EAPPDESK`,
little-endian `u32` version `1`, and little-endian `u32` payload length
(everything before the footer in the trailer). The ELF itself is unmodified;
the normal loader still validates it when the shortcut is launched.

Each executable has its own adjacent data directory, created on first write:
`rust-counter.eapp.data/count.bin` in the Rust example. Internal and SD copies keep
separate state. Replacing an executable preserves its data; removing or
renaming it does not remove or move that directory. The loader never formats
either storage device and does not change SD mount recovery behavior.

Invalid apps fail explicitly. Format details are written to the system log;
failures after task creation are reported through the existing program crash
dialog. File removal/replacement between launch and task startup is checked
again before execution.

### Per-EApp memory reservations

An optional package trailer selects the private heap and main stack in KiB
(1 KiB = 1024 bytes). For example, package a raw executable with 128 KiB heap
and the existing 64 KiB stack:

```powershell
python esp32\apps\desktop_icon.py esp32\target\native-rust-apps\riscv32imac-unknown-none-elf\release\rust-counter --heap-kb 128 --stack-kb 64 --output esp32\target\native-rust-apps\rust-counter.eapp
```

These flags also work with `--name` and `--icon`. A memory-only package needs
neither shortcut option. If only one memory flag is supplied, the other keeps
its default. Packages without either flag are unchanged: legacy apps retain
512 KiB heap and 64 KiB stack. Heap values must be 32 through 8192 KiB and
stack values 16 through 256 KiB. Invalid or unsupported recognized metadata
is rejected explicitly. Available contiguous RAM can still prevent launch;
the loader does not silently reduce a package's reservation.

The version-1 trailer is exactly `struct.pack('<8sIII', b'EAPPMEM\0', 1,
heap_kb, stack_kb)`: 20 bytes, directly after the ELF. With a shortcut,
the existing desktop payload and `EAPPDESK` footer follow the memory trailer.
The 512 KiB file limit includes both trailers. Older firmware ignores this
trailer and continues using its defaults. The runner rechecks the file and
reservation before execution, rejecting replacement with different metadata.

`rust\build.ps1` assigns these profiles to its EApps:

| EApp | Heap KiB | Main stack KiB | Reservation saved versus 512/64 |
| --- | ---: | ---: | ---: |
| Rust counter | 32 | 32 | 512 KiB |
| Framebuffer timings | 32 | 32 | 512 KiB |
| HATi Dart (`HATi-Dart.eapp`) | 32 | 32 | 512 KiB |
| HATi Admin | 256 | 32 | 288 KiB |
| HATi Services | 256 | 32 | 288 KiB |
| HATi Panel | 500 | 64 | 12 KiB |
| Other workspace EApps | 64 | 32 | 480 KiB |

The optional shared LVGL service retains the runner defaults unless packaged
separately. These reduced workspace profiles require device validation;
insufficient runtime heap or stack can still prevent an app from working.
Admin PIN entry has been exercised at 256/32 KiB, but this is not a guarantee
that all Admin workloads fit. Panel startup has been exercised at 256/64 KiB;
the 500/64 KiB Panel profile and other workloads still require device validation.
Launch validation buffers the package in kernel-owned memory, not the
launching app's heap. During loading, a separately allocated process-owned
buffer holds the package and is released after loading or process termination.
The executable has its own separate PSRAM allocation.

Task Manager retains used/reserved memory in each row. Select an app to see
arena peak, attributed RAM, stack peak/reservation, nominal heap/main-stack
request, executable bytes, window backing pixels, native image buffers and
emergency spill allocations. Firmware memory-watch logs include the same
categories with the EApp basename and PID; native start/exit logs use the
`EAPP-MEM` prefix.

The process arena includes bookkeeping and, on firmware, its private thread
stacks: **do not add stacks to arena-used a second time**. Stack peak is the
sum of individual thread high-water usage, not a simultaneous program-wide
maximum; `-`/`unavailable` means the platform cannot measure it. Ordinary
process listing does not scan stacks; explicit diagnostics do. Window
backing-store capacity is counted once per shared buffer. RAM attribution
adds arena-used, executable, image buffers, windows and emergency spill
bytes, but excludes allocator headers, TCBs and untracked/shared C, network
and kernel allocations. Categories are sampled independently, not atomically.
This is diagnostic attribution, not a hard total-RAM cap or exact physical
usage. With `NativeGlobalHeap` enabled, heap requests do not become private
reservations; shared native allocations remain included in usage.

The Task Manager and crash dialogs identify EApps by their package basename
(not their launch arguments). On memory exhaustion, `MEM failure` logs include
the process name and PID, allocation size and arena free/largest block when
available, memory attribution, and system free/largest-block estimates.
Failed native and image-buffer allocations are also logged; these failures
can be recoverable and do not necessarily terminate the app.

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

Kernel-generated native operation logs identify the EApp, failed operation,
human-readable reason and original negative error code. For example, an
oversized SD image or excessive folder entry count reports
`hati-gallery.eapp: SD media operation failed: media exceeds the supported
file size or folder entry limit (-44)`. IPC diagnostics include the operation
and relevant peer/request IDs; font glyph diagnostics include the font handle,
name and Unicode codepoint. The API still returns the original error code, so
this changes diagnostics, not application behavior.

`std` is not available. Apps may opt in to `alloc` collections with the
process-heap allocator:

```rust
extern crate alloc;
use esp32os_app::{App, AppAllocator, Result};

#[global_allocator]
static ALLOCATOR: AppAllocator = AppAllocator::new();

fn run(app: &App<'_>, _arguments: &str) -> Result<()> {
    // The host table remains valid for the duration of this app.
    unsafe { ALLOCATOR.initialize(app)? };
    let mut bytes = alloc::vec::Vec::<u8>::new();
    bytes.try_reserve(256).map_err(|_| esp32os_app::Error(-30))?;
    // Use bytes while the app is running.
    Ok(())
}
```

Initialize before any allocation and use the allocator only from the owning
app process. Its host table must outlive all allocations and allocator calls;
do not use it after the entry returns. It uses the existing bounded process
heap, including the OS reserve, and supports Rust layout alignment. Allocation
can fail; use fallible allocation for recoverable errors. Panics execute an
abort trap and may reset the entire device. Native Rust is not memory-isolated
from the firmware.

For diagnostics, enable the SDK feature `allocation-stats` and call
`ALLOCATOR.stats()` to read the current and peak ABI heap bytes requested by
this allocator, including its header and maximum alignment padding. These are
accounting counters, not a process heap limit: host allocation metadata,
other heap users, stack and executable memory are excluded, and concurrent
samples are not atomic snapshots. The feature is disabled by default.
Build the allocator example with `--features allocation-stats` to log a
sample; the formatting used to log it can itself affect subsequent counts.

The [allocator example](rust/esp32os-app/examples/allocator.rs) can be built
and checked without a device:

```powershell
Push-Location esp32\apps\rust
cargo build --release -p esp32os-app --example allocator
Pop-Location
cargo run --manifest-path esp32\kern\Cargo.toml --example check_app -- esp32\target\native-rust-apps\riscv32imac-unknown-none-elf\release\examples\allocator
```

The loader check validates the ELF but does not execute its RISC-V code.

To build your crate, run Cargo from `esp32\apps\rust` so its
`.cargo\config.toml` is loaded:

```powershell
Push-Location esp32\apps\rust
cargo build --release -p my-app
Pop-Location
Copy-Item esp32\target\native-rust-apps\riscv32imac-unknown-none-elf\release\my-app esp32\target\native-rust-apps\my-app.eapp
```

The Rust workspace release profile optimizes for size (`opt-level = "z"`) to
stay within the native loader's 384 KiB loaded-image limit. Check each resulting
app with `check_app`; runtime performance and memory still require device tests.

The shipped build script builds the workspace and copies the Rust counter,
HATi Dart, Services, Desktop, Gallery, Camera and Admin to their `.eapp` output
filenames. Services includes its experimental media transport; the five
user-facing HATi apps receive desktop shortcut metadata.
Add new output names to its copy list, or use the manual command above. The
firmware does not need rebuilding for new apps.

HATi Panel uses the normal compositor or the shared LVGL service's opt-in
physical native mode. Single-framebuffer drawing has been retired; capability
20 remains reserved for ABI compatibility but is unsupported by current firmware.

## Write a C app

Include [esp32os_app.h](include/esp32os_app.h), emit `ESP32OS_APP_NOTE` once,
and implement:

```c
int32_t esp32os_app_main(const esp32os_api *api,
                         const char *arguments, uint32_t arguments_len);
```

Check `abi_version == ESP32OS_APP_ABI` and
`struct_size >= ESP32OS_APP_BASE_API_SIZE` for the base callbacks.
Arguments are UTF-8 bytes with an explicit length; they need not be
NUL-terminated. Return zero on normal exit; other return codes are reported
as an app failure. Add `esp32os_app(my_app my_app.c)` to the SDK's CMake file.

ABI 1 has two `uint32_t` header fields followed by the function pointers in
the header's exact order. The base is 52 bytes on RV32; the existing optional
font extension ends at 64 bytes, and capability discovery ends at 68 bytes.
`esp32os_event` is 20 bytes. Check `struct_size` before accessing an
extension. Do not reorder fields or retain the interface after the program
exits.
Only the app's main thread is exposed in this version.

### Optional fonts and capabilities

The ABI-1 font extension preserves the offsets used by
`feature/native-resolution`. `font_load` loads a simple filename under
`/sys/fonts`, and `font_draw` draws UTF-8 text and returns its horizontal
advance; `font_free` releases the handle. The Rust equivalents are
`App::load_font` and `Font::draw`, with automatic release on drop. These
callbacks accept proportional `HATIFNT2` fonts and fixed-width `HATIFNT1`
fonts, and clip to the window. Proportional fonts use the `?` fallback;
missing fixed-width glyphs return `ESP32OS_NOT_FOUND` so the app can select
its own fallback. A missing, invalid or oversized font or insufficient cache
memory is reported as an error. Older firmware reports this extension as
unavailable.

Font bitmap data is shared by filename in a kernel-owned cache, not charged to
each app's heap. The existing ABI uses opaque, process-owned handles; apps must
not dereference them. The cache holds at most 2 MiB of bitmap data across 32
filenames and 128 open handles. The kernel cleanup loop evicts bitmap data after
10 seconds without font access, or earlier in least-recently-used order under
memory pressure while preserving the existing kernel reserve. An active draw
holds the cache lock so its bitmap cannot be evicted. Handles survive eviction;
the next draw, measurement or metrics request reloads the file and reports any
storage, format or memory error. Font files replaced during eviction are
revalidated on reload. `font_free` and process exit release handles; unreferenced
bitmap data can remain warm until expiry or pressure eviction. No ABI version
or app rebuild is required to use the cache on updated firmware.

On firmware advertising the full discovery extension, `get_interface` accepts
an interface ID and exact version and writes a pointer to a host-owned,
immutable table. Check `struct_size >= sizeof(esp32os_api)` first. On error
the output is null; unknown IDs and versions return `ESP32OS_UNSUPPORTED`.
Tables start with a version and size, must be checked before use and must not
be retained after the app exits. Version 1 of `ESP32OS_CAP_CLOCK` provides
monotonic nanoseconds since OS startup. Rust's `App::clock` checks the
extension and table and returns `Error::UNSUPPORTED` on older firmware.
`ESP32OS_CAP_WALL_CLOCK` version 1 provides UTC Unix seconds and conversion
to local wall seconds using the current OS timezone and daylight-saving
settings. `local_seconds` accepts UTC timestamps from year 1 through 9999
and returns an error for other values or an invalid output pointer. The
clock can be unset or adjusted; callers must validate time before using it
for time-sensitive work. Rust exposes this table through `App::wall_clock`.
`ESP32OS_CAP_FONT_METRICS` version 1 provides font size, height and format,
text measurement and drawing with a caller-supplied clip rectangle; Rust
exposes these as `Font::info`, `Font::measure` and `Font::draw_clipped`.
Version 2 additionally copies a glyph as an A8 alpha mask with caller-supplied
stride and returns its advance, dimensions and offsets. A null pixel buffer
queries only the glyph metrics. Handles remain process-owned, and errors such as
missing fonts or insufficient buffers are reported. The LVGL service uses this
version for HATi font and icon labels; older firmware does not provide it.
Discovery and handles do not isolate native apps from firmware.

`ESP32OS_CAP_PARTIAL_REDRAW` (17), version 1, begins a partial repaint without
clearing existing touch targets. Rust exposes this as `App::redraw_partial`;
finish with the existing `App::redraw(false)` / C `redraw(0)`, including after
a drawing error. Partial transactions do not satisfy a pending full-window
redraw request: apps must still reconstruct the entire window on that event.
Older firmware returns `ESP32OS_UNSUPPORTED`; use a full redraw there.

`ESP32OS_CAP_ATOMIC_STORAGE` version 1 provides recoverable replacement and
offset reads in the app's existing `.eapp.data` directory. Rust exposes it
through `App::atomic_storage`. Names are single local filenames (1–64 bytes);
`.tmp` and `.bak` suffixes are reserved, case-insensitively. Each replacement
and read buffer is limited to 64 KiB; reads may use offsets to retrieve a
larger existing file. Operations block and copy or access buffers only during
the call. Recovery uses sibling `.tmp` and `.bak` files and runs before every
operation. The OS serializes these operations with each other, not with ABI-1
file calls or other filesystem access: do not mix those on the same files.

Replacement syncs the temporary file before renaming, but filesystem and
directory durability on power loss depend on the platform. Errors can occur
after a change; `ESP32OS_STORAGE_COMMITTED_CLEANUP` explicitly means the new
file was installed but backup cleanup failed, and
`ESP32OS_STORAGE_RECOVERY_FAILED` means replacement and restoration both
failed. Inspect or retry recovery rather than assuming old data remains.
This interface does not expose the existing shared HATi data directory or
provide migration, listing, or streaming writes.

`ESP32OS_CAP_NAMED_STORAGE` version 1 provides exclusively claimed namespaces
registered by firmware. None are registered by default: discovering this
interface does not mean a particular namespace is available. Firmware must
register a root only after excluding every other writer to it; registration
alone does not coordinate built-in code, ABI-1 calls, filesystem aliases or
malicious native apps. The default firmware does not register the HATi root.
The experimental eapp-only firmware mode described below can register it.

`claim` takes a namespace name and returns a positive process-owned handle;
unknown namespaces return `ESP32OS_IPC_NO_PEER` and an already claimed
namespace returns `ESP32OS_IPC_BUSY`. Names use 1–32 ASCII letters, digits,
`.`, `_` or `-` and compare case-insensitively. A claim is released explicitly
or when the owner process is reaped, including after a crash or forced exit.
Rust exposes `App::claim_storage`; `NamedStorage::close` reports release
errors and drop also attempts release. Host logs report failed releases.
Handles cannot be reused after release. Namespace registration and claims
are bounded; registration lasts until reboot.

Named reads and replacements use single ASCII local filenames of 1–64 bytes
containing only letters, digits, `.`, `_` or `-`. `.` and `..`, trailing
periods, and `.tmp`/`.bak` suffixes (case-insensitive) are forbidden.
The same 64 KiB per-call, recovery, serialization, durability and
committed-cleanup rules as atomic app-local storage apply. Offset reads are
available, but listing, streaming writes and migration are not implemented.
Calls block; pointers are not retained.
Exclusivity is a coordination mechanism, not a security sandbox.

`ESP32OS_CAP_NAMED_SETTINGS` version 1 optionally adds bounded key/value
settings to a claimed storage namespace. The namespace owner supplies the
same handle; each value is at most 2,048 bytes and reads return `-5` for
missing values, distinct from an empty value. Reads and writes are
synchronous and serialized with namespace operations. A namespace must have
an explicitly registered settings adapter; discovery alone does not ensure
one exists. Settings adapters and callers must not log secrets or retain
buffers. Rust obtains a settings view from `NamedStorage::settings`, whose
lifetime is tied to the claim. The legacy HATi adapter is registered only in
the experimental eapp-only firmware mode.

`ESP32OS_CAP_DEVICE` version 1 provides synchronous device-state access once
the desktop has initialized. Properties are language (0 English, 1 German),
Wi-Fi connected (0/1), battery percentage (0–100; 255 unknown), brightness
(1–10), screen timeout in seconds and Wi-Fi IPv4 as a network-order 32-bit
value (0 when disconnected). Language, brightness and screen timeout are
writable; supported timeout values are 0, 30, 60, 120, 300 and 600.
Additional read-only properties expose Wi-Fi RSSI and channel while connected,
and internal RAM and PSRAM free and total sizes in KiB when available.
Writing `1` to the reboot property requests a restart; an unavailable platform
restart hook is reported as an error. This capability is available to native
apps generally, not just HATi Panel, and native apps are trusted code.
Writes use the existing desktop settings and persist to the same INI file.
In experimental HATi eapp mode, the writable HATi Autostart property accepts
0 or 1 and shares the existing `hati_autostart` setting; other firmware modes
report it as unsupported. Builds using `-HatiEappsNoAutostart` also report it
as unsupported and reject attempts to enable it.
The separate HATi Admin Autostart property also accepts 0 or 1 and defaults off.
It remains available under `-HatiEappsNoAutostart`. Panel owns this behavior: after it
discovers Services, it starts Admin if the property is enabled and no Admin
endpoint is already running. The Admin PIN property reads 0 or 1
for absence or presence; write 0 to disable or `(digit_count << 27) | value`
to set 4–8 decimal digits, preserving leading zeroes via the digit count.
These operations are available to trusted native apps and do not return the
PIN. The setting stores a versioned random-salt PBKDF2-HMAC-SHA256 verifier,
not the PIN, and legacy plaintext values migrate on settings load.
As with the built-in settings UI, a persistence failure is reported but the
live value may already have changed. This interface does not provide Wi-Fi
configuration or desktop-ready notifications.

`ESP32OS_CAP_SD_MEDIA` version 1 provides read-only image access under the
ESP-IDF FAT `/sdcard` mount. It is unavailable on host filesystems. Folder
paths are relative and cannot contain traversal, and handles belong to the
requesting process. A folder lists up to 128 JPEG, PNG or GIF files; individual
files are limited to 10 MiB and reads to 64 KiB. Close handles when finished;
there are at most four open folders, and process exit releases their handles.
Oversized files report `ESP32OS_MEDIA_TOO_LARGE`. Rust exposes this through
`App::open_sd_media`.
The interface requires firmware containing this capability and has not been
verified on a device.

`ESP32OS_CAP_RGB565` version 1 draws packed little-endian RGB565 pixels into
the current window with normal clipping. Positions are signed 16-bit values;
width and height must be between 1 and 32767, the byte length must equal
`width * height * 2`, and a call is limited to 64 KiB. Larger frames can be
drawn in bounded row groups. The caller owns the
buffer and may reuse it after the synchronous draw returns; image decoding and
scaling remain the app's responsibility.

### Experimental HATi document and settings service

The `hati-services` Rust target is an **incomplete development image**, not
the finished HATiServices app. The opt-in firmware feature
`experimental-hati-eapps` registers the `hati` namespace and legacy settings
adapter at boot. It maps `/sys/hati` to the existing `/daten/hati` directory,
without a built-in HATi fallback. When a HATi Panel, Admin, Gallery or Camera
app is installed, boot starts `/sys/apps/hati-services.eapp`. When Desktop's
Settings Autostart is enabled and system setup is complete, boot waits for
its endpoint, then starts `/sys/apps/hati-desktop.eapp`. Admin has a separate
autostart setting. Missing apps, startup failures, and readiness timeouts are
reported in the system log and a dialog. Disabling Autostart does not stop
running apps; it takes effect at the next boot. Return to OS exits Desktop,
leaving Services running. Older firmware
shows Autostart as unavailable. Registration failures are logged and leave the
namespace unavailable. This mode is for controlled experiments only: back up
HATi data first, and do not edit it concurrently through FTP, File Manager or
other code. The `-HatiEappsNoAutostart` build option keeps storage and manual
launch enabled but suppresses boot launch of Panel, Admin and Services regardless
of the persisted settings; it makes Autostart unavailable without changing those
settings. The native apps remain incomplete. Default firmware behavior is
unchanged. Home Assistant configuration, admin PIN verification and an
experimental WebSocket authentication/subscription handshake and bounded message delivery are
implemented. An experimental typed command queue is also present. Initial
state, energy and Camera snapshots are experimental; Camera requires the optional
media transport described above. Remaining settings, supervision, production
HTTPS, migration and a complete HATiDesktop are not implemented.

When `hati-admin.eapp` and its experimental HTTPS firmware support are
installed, Settings > System offers Start HATi Admin. It ensures
`/sys/apps/hati-services.eapp` is ready first, then launches `hati-admin.eapp`
from either supported apps folder.
The Admin page's WiFi Files link opens the existing file server. It shares the
SD card, or selected internal folders when no card is present. First start Files
over Wi-Fi on the device, then enter its displayed session key when prompted.
The file server uses unencrypted HTTP, so use it only on a trusted network;
closing its device window stops access.
The Services loop loads the existing
optional CA file and validates its size and PEM envelope before connecting.
An internal HTTPS request broker and experimental firmware adapter are under
development. It is not registered in the standard eapp build; a separate
experimental opt-in registers it for HATi Admin.

For the LCD-X revision 1.3 experimental layout, build only with:

```powershell
.\esp32\firmware\bauen_flashen.ps1 -Board waveshare-lcd-x -Nur esp32os -HatiPreview -HatiLayout12M -NativeApps -HatiEapps -NurBauen
```

This does not flash or activate the image.

To opt in to the unverified HATi Admin HTTPS adapter, add `-HatiEappHttps`
to that command. Its separate output directory is `C:\eh12neh` for revision
1.3. Registration still refuses ESP-IDF debug logging, and the listener starts
only when HATi Admin starts. Use only on a trusted network: stalled TLS I/O,
shutdown, request framing and actual device behavior remain unverified. A
stuck transport may prevent restarting the listener until it exits. This is
not production-ready; the separately installed HATi Admin app owns its listener.
The listener's lifecycle worker and HTTPS server task use PSRAM stacks to
conserve internal RAM; the WebSocket internal-memory safety reserve remains
unchanged. This server-task placement still requires device validation.

For LCD-X physical native-mode LVGL and the HTTPS opt-in together:

```powershell
$env:LVGL_NATIVE_DIRECT = '1'
.\esp32\firmware\bauen_flashen.ps1 -Board waveshare-lcd-x -Nur esp32os -HatiPreview -HatiLayout12M -NativeApps -HatiEapps -HatiEappHttps -FixedFramebuffers -NurBauen
```

These are build-time settings; installing the image requires a separate
firmware update. Build the shared LVGL service with the same environment setting;
the normal desktop remains 640 x 400 at 2x scaling.

For the HATi Services live Home Assistant connection, additionally opt in
with `-HatiEappWebSocket`. With both HTTPS and WebSocket options, revision 1.3
builds go to `C:\eh12nehw`. The asynchronous WebSocket transport is
experimental and not production-ready: cancellation, shutdown and transport
deadlines are not guaranteed, and a stuck worker can prevent reconnection.
Enabling it does not establish that the panel can connect to Home Assistant.

HA Gallery image playback also requires the experimental streaming HTTP client:
add `-HatiEappStreamHttp` to the firmware build command. It enables both
authenticated and public streaming GET when their backends are registered;
the option is build-only and does not install firmware. The transport remains
experimental and requires hardware validation.

Services enables `experimental-rest-snapshot` by default, preserving the
experimental operations 46–49. A separate smaller development build can omit
it with `cargo build --release -p hati-services --no-default-features` from
`esp32\apps\rust`; those operations then return `-34` (unsupported). In the
previously measured build, the default Services image loaded 128,208 bytes.
The loader now allows 262,144 loaded bytes, but this does not establish a safe
runtime memory budget or make either image production-ready. Older firmware
still enforces the previous 128 KiB limit.
The Services EApp package reserves 256 KiB for its private heap. The previous
123 KiB reservation could fragment near the 1/16 heap safety reserve during
large discovery/cache and media operations even while live allocator usage was
low. This reservation does not bound system-owned TLS/transport memory, and a
nonzero spill/reserve-use counter still invalidates a device measurement. The package reserves a 64 KiB
stack after a device run overflowed its previous 32 KiB native-app stack while
resolving a filesystem path; this reservation change still needs device
validation. Gallery reserves a 768 KiB heap and Camera a 512 KiB heap for
remote artwork decoding, with 64 KiB stacks each. Gallery's larger budget
covers a full 524,288-byte image buffer plus the firmware JPEG fallback arena;
the previous 512 KiB budget failed after progressive JPEG fallback on the
device.

The optional Services feature `experimental-gallery` provides an early
owner-scoped Gallery lease sharing Desktop's serialized Home Assistant socket.
An internal experimental catalog can scan Media folders and expose folder
titles and opaque indexes. It can resolve an indexed image and stream its bytes
through owner-scoped IPC, without exposing media URLs or credentials; consumers
must discard partial data if the transfer fails. Raw browse/resolve requests
remain disabled. The in-memory index can run out of memory before the
protocol's image limit. Services requires WebSocket version 5 and temporarily
grows its 32 KiB receive buffer for catalog requests. The feature is disabled
by default. The standalone Gallery's experimental HA local-media choice uses
this interface for PNG and baseline JPEG images.

The Admin EApp's Gallery tile browser can enumerate all Home Assistant Media
sources and choose a folder ID; it requires this feature and a connected Home
Assistant instance. Build the matching Services EApp with
`cargo build --release -p hati-services --features experimental-gallery` from
`esp32\apps\rust`. Admin only receives the selected folder ID, not resolved
image URLs or credentials. Browsing temporarily owns the Gallery lease;
abandoned Admin browser sessions expire after two minutes. SD browsing also
requires firmware SD Media capability version 2. These browser paths have not
been verified on hardware.

The `hati-gallery` workspace member is an unfinished experiment, not a
deployable Gallery. It currently opens an SD folder and displays GIFs, PNGs,
and baseline JPEGs up to 32 Mi pixels. EXIF orientation is applied; ICC
profiles are not. Progressive, CMYK, and multiscan JPEGs are unsupported.
JPEG files may contain trailing metadata, which is read within the byte limit.
Fullscreen decoding uses the display viewport rather than the preview pixel
budget. Firmware image-buffer capability 18 supplies process-owned PSRAM:
at most 72 buffers and 8 MiB total per process, reclaimed on exit. Older
firmware falls back to the app heap, so large images may fail to allocate.
Optional hardware JPEG capability 19 accepts baseline JPEGs up to 512 KiB
and 1920 × 1088 total source pixels. The native P4 decoder uses a separate
full-source-resolution RGB565 buffer (two bytes per pixel, plus MCU padding;
grayscale stays at one byte per pixel), then scales into the existing ARGB8888
app image buffer. This avoids software YUV-to-RGB conversion but does not yet
provide an end-to-end RGB565 path to the framebuffer. Hardware BT.601 color
conversion may differ from the legacy viewer's full-range YUV conversion;
color accuracy and actual speedup require device verification.
Unsupported orientations, sizes, decoder errors, or unavailable
hardware fall back to software decoding. The software decoder skips color and
inverse-transform calculations for pixels the output will not sample, but
large original photographs can still take significant time. Both capabilities
require matching firmware and remain experimental.
Desktop has an experimental preview worker and fullscreen handoff for SD folders,
HA media folders and HA image entities when `/sys/apps/hati-gallery.eapp` is
present. Gallery performs fetching and decoding; Desktop receives bounded,
generation-checked image frames over IPC and draws them inside the configured
tile. Each worker supports up to 1,024,000 preview pixels across its tiles;
allocation failures are displayed rather than silently reducing resolution.
Only touching a
Gallery tile opens its configured source fullscreen, starting at the preview's
selected image. Closing fullscreen resumes that tile at the final selected image.
Fullscreen can also open before a preview succeeds, using the first or last-known
image selection. Transient HA preview failures are retried automatically.
HA preview requests release their Services media lease and catalog after each
fetch so fullscreen playback can acquire the same service. Desktop and Gallery
must both be updated for HA preview messages; SD control messages remain
compatible. The handoff has host tests but has not
been verified on a device. Launching Gallery without arguments opens a source
chooser; SD browses folders from the card root and plays the selected folder.
During playback the selected folder is shown in the title. The image name is
shown before loading and remains visible on playback errors. Navigation controls
hide after five seconds of inactivity and reappear on touch; Close remains visible.
Browsing requires SD media interface version 2 in the firmware and reports an
error if a folder has more than 128 subfolders. HA media browses available
Home Assistant media sources from `media-source://` and requires Services built with
`experimental-gallery` and the matching on-demand browsing and image-title protocol. Browsing
loads one folder at a time, with up to 127 immediate subfolders and 1 MiB per
HA browse response. Playing the selected folder scans its subtree, limited to
128 directories and 4096 images; large scans may be slow or exhaust the app
heap before reaching those limits. A `--media media-source://...`
argument plays a different HA Media root directly. `--entity camera.example` opens
an HA image entity's PNG or JPEG artwork (512 KiB and 1920 × 1088 total pixels
maximum). Both HA paths are experimental and have not been verified on a device.
Admin discovery includes both `sensor` and `binary_sensor` entities.
Services queues `get_states` on the shared Home Assistant WebSocket session and
incrementally parses its response while continuing to route Panel events.
If an unsolicited event places a top-level `result` before its identity,
Services discards that unrelated value while preserving the event data.
Discovery requires WebSocket interface version 6; older firmware reports it
as unsupported while retaining the legacy connection for other features.
Irrelevant attributes are skipped without buffering whole state objects.
Services uses a dedicated cache capability to incrementally write one JSON
array and a page-offset index per entity category and generation under
`/sys/hati/ha.cache`. The indexes remain on storage rather than growing the
Services heap with the catalog. Services logs cache file resets, the first
write and one-byte readback of each file, manifest publication and readback,
and write failures with their status codes. These diagnostics do not log
entity data or credentials; successful readback verifies only the first byte,
not the complete file. It
publishes a manifest only after a complete response. The manifest binds the
cache to the configured Home Assistant URL and token without storing the token
in the manifest; older unbound caches are refreshed rather than exposed offline.
Admin validates a persisted cache incrementally and can stream it while offline,
marking the results as potentially stale. Refresh explicitly starts a new scan;
when no valid cache is available, a scan starts once Home Assistant connects.
New entries are streamed to the browser as the scan progresses, before the
replacement is published. A failed or incomplete scan retains the previous
manifest and marks partial browser results as incomplete. An oversized
required record or a full cache quota fails the refresh without publishing the
replacement.
Admin uses bounded IPC reads and an 8 KiB HTTPS response queue for this streaming
path. Entity-discovery status requests must request a stream; older non-streaming
clients receive an explicit error. The bounded Energy statistics picker is unchanged.
The firmware limits cache-capability and HATi named-storage writes under
`ha.cache` to 4 MiB total, including both generations and atomic sidecars;
atomic replacements require room for the new file alongside existing files.
A category file may exceed 1 MiB within that combined quota. Other filesystem
writers must not modify the cache directory concurrently. Cache reads and
writes are issued in chunks of at most 4 KiB.

Explicit refreshes and automatic scans both categorize `get_states` on the
existing authenticated WebSocket. They do not issue a REST states request.
The optional Services Cargo feature `HATI_DEBUG_STATES_SD` (or
`build.ps1 -HatiDebugStatesSd`) additionally writes the complete successful
WebSocket response, including its JSON envelope, to `/sdcard/api.states.json`
while the same response is categorized. This requires firmware with the HATi
export capability. Export errors are logged and do not stop categorization.
The export is limited to 32 MiB and uses transactional sidecars; an existing
snapshot is replaced only after a complete successful response. With the
feature disabled, existing snapshots and sidecars are left untouched.

**Privacy:** a snapshot is unencrypted and contains all Home Assistant states
and attributes, not just discovery categories. Anyone with SD card access or
access through Files over Wi-Fi may read it.

This requires matching firmware and Admin and Services EApps. The Energy picker lists configured
Home Assistant Energy statistics, including the synthetic household total when
electricity sources are configured.
Services can optionally be built with `memory-stats` to log current and
process-lifetime peak allocator-request bytes every five seconds. This feature
is disabled by default; enable it together with `experimental-gallery` when
building Services (the build script's `-HatiMemoryStats` switch). These figures
include allocator alignment overhead, but not
kernel heap metadata, the app stack, or firmware-owned network buffers, and do
not by themselves establish the 128 KiB acceptance limit. With firmware
supporting Process v3, the same log also reports the process heap's current
and lifetime-peak occupied bytes and the current stack reservation. The
process figures include heap block overhead and stack allocations; they are
accompanied by separate private-heap current and peak counters that include
block and fixed allocator overhead but exclude stack blocks. These private-heap counters cover
Services heap when `native-global-heap` is disabled; they do not include
global-heap allocations, emergency fallback allocations, executable images or
firmware-owned buffers. Build that firmware with `-HatiMemoryStats`; without
it, Process v3 is unavailable and heap instrumentation is disabled. A nonzero
`reserve_uses` or an exhausted arena invalidates the limit measurement. With `native-global-heap`, the
peak combines independently observed peaks and excludes platform allocator
metadata. The diagnostic also logs global free PSRAM and internal RAM snapshots
separately; these include unrelated system activity and do not measure
firmware-owned network allocations. The WebSocket broker receive-buffer
current and peak totals are measured separately across all broker sockets,
including simultaneous old and replacement buffers during a resize. They count
buffer capacity, not allocator metadata or ESP-IDF transport and TLS
allocations; snapshots are not atomic with allocation and release.
Older firmware logs that process memory accounting is unavailable. The build
script enables the `memory-limit` feature, which caps live Services allocator
requests at 128 KiB including alignment overhead and in-flight requests; it
excludes host heap metadata and allocations outside that allocator. The SDK
routes Rust allocation-failure panics to Process v4's out-of-memory exit when
the matching firmware supports it; unrelated panics still trap. This does not
bound emergency fallback or firmware-owned allocations, so those counters and
the measured private-heap peak remain required acceptance checks. When both
instrumentation features are enabled, the peak also includes in-flight
allocation requests.
Services validates WebSocket headers with a fallible selective JSON parser:
old state and optional attributes are validated but not materialized. Energy
reply filtering checks that header before decoding a matching result. This
avoids full forecast JSON allocations for unrelated traffic without increasing
the 128 KiB allocator limit; allocation failures still report explicit errors.
Admin and Services log sensor discovery phase changes, catalog counts, and
error codes without logging entity details or Home Assistant credentials.
WebSocket receives, snapshot reads, entity-metadata reads, Gallery fetch reads,
and discovery IPC reads use one shared 4 KiB service-loop buffer. The disabled
legacy REST states export does not allocate its separate 8 KiB buffer; when
enabled it also uses the 8 KiB HTTP broker interface. The optional WebSocket
SD capture uses the shared input buffer. A snapshot and a
discovery or Gallery transfer cannot overlap; conflicting starts return busy.
WebSocket discovery reuses that buffer for filtered records and cache metadata
after processing each input chunk, yielding between bounded cache operations so
IPC requests can be served while the catalog is being built. Normal WebSocket
messages still use a 32 KiB receive buffer to preserve compatibility; the
discovery streaming receive buffer is 4 KiB. Admin category responses retain
their 110-second overall deadline, so unusually slow discoveries may still
time out. Other storage and socket paths still need
review, so this is not yet a single service-wide transfer buffer. The 128 KiB
peak target has not been verified on hardware.
Gallery and Camera show readable image errors in both native and shared-LVGL
views. Their logs retain the numeric error and, for HA entities, the entity ID.
Services logs the fetch phase, available HTTP status and received byte count
for failed metadata and image transfers without logging URLs or credentials.
An I/O error can have multiple causes; use the service log for available details.
A folder argument without these options opens an SD folder directly. The chooser
cannot select entities yet. HA GIFs use bounded temporary media storage for
animation; previews use the same authenticated media-fetch path as fullscreen.
Gallery is not included in the eapp output list.
Static RV32 inspection found substantial nested stack use on JPEG paths. The
SD readers use heap buffers (8 KiB standalone and 1 KiB per preview decoder)
to reduce stack pressure, but the 64 KiB app stack and concurrent memory use
still require device verification before this experiment can be considered safe.

The `hati-desktop` target is a separate **experimental live preview**.
Its tile grid fills the screen without a title or close button. Status changes
appear as text over the bottom-left of the grid for 10 seconds; if the monotonic clock is
unavailable, timing falls back to idle waits and may take longer. Use a
Settings tile's Return to OS control to exit; a grid without one provides no
on-screen exit, including when the grid cannot be loaded.
Installing the packaged Eapp provides the HATi Panel shortcut on firmware with
desktop-shortcut support. With `experimental-hati-eapps`, the shortcut uses
the same Services readiness check as Autostart and reports startup failures
visibly. The compatible filename and IPC endpoint retain their original
`hati-desktop` and `hati.desktop.preview` identifiers.
It acquires the Services Desktop lease, subscribes to entities used by visible
tiles and displays each entity's current state alongside the tile title. It
processes and acknowledges the Services inbox in order, and changes the
subscription set when navigating folders. Tiles use configured or HATi-default
background colors, rounded corners, text values and sensor units. Navigation
tiles include a directional arrow; switches use capsule-shaped state indicators,
and Dart tiles show bullseye artwork and launch `/sys/apps/HATi-Dart.eapp` on touch.
The same packaged app can be launched directly. Older Dart executables can be
disabled after their data is backed up and, if needed, copied to the new app's
data directory as above.
Touching a tile plays a short click mixed independently of the music stream
and controlled by the system volume. Switch tiles use a distinct synthesized
mechanical switch sound immediately on touch, not as confirmation that Home
Assistant completed the command. No sound asset or additional app buffer is
needed. Folder navigation uses a short, lower-pitched synthesized knock.
Other tile clicks keep their existing tone.
Older firmware without the native audio capability remains silent and logs
that the sound is unavailable. `ESP32OS_CAP_AUDIO` version 3 extends version 2
with `switch_click` (`Audio::switch_click` in Rust); version 2 remains available.
On version-2-only firmware, Desktop logs that the switch effect is unavailable
and uses the generic tile click instead. The earlier experimental PCM
interface is not supported.
`ESP32OS_CAP_AUDIO` version 4 extends version 3 with `knock`
(`Audio::knock` in Rust); versions 2 and 3 remain available. On older
firmware, navigation logs the missing knock and falls back to the generic
click. Sound failures do not prevent navigation.
UI events queued during live IPC take precedence over further background work
and tile painting; deferred work resumes after that queue drains.
A redraw or IPC operation already in progress still delays input handling.
Desktop repaints only changed tiles for entity state, auxiliary battery or
forecast state, energy results, Gallery frames/errors, clock-minute and device
battery changes. It tracks bounded per-tile input versions rather than retaining
duplicate entity documents or rendered images. Partial paints preserve the
existing touch targets and do not clear the full-screen background. Status
changes/expiry restore the underlying intersecting tiles and uncovered
background; an unchanged overlay is redrawn only if a painted tile overlaps it.
Initial load, folder navigation, window redraw requests, return from Gallery
fullscreen and closing Settings still reconstruct the full folder. Firmware
without partial-redraw support logs the limitation and uses full redraws.

A folder navigation request immediately invalidates old button IDs and replaces
the old folder with the "HATi Panel / Loading..." screen before folder access
checks or document loading. Pending paints are discarded and all new visible tiles start dirty.
Old subscription messages are still acknowledged to preserve inbox ordering,
but cannot update the display. Subscriptions are retired asynchronously and
fresh subscriptions requested, including for entities shared by both folders;
retirement need not wait for an old subscription's initial state.
The new folder is staged without waiting for Home Assistant states and displayed
all at once. Tiles awaiting state show placeholders.
Fresh updates coalesce to the latest state, and a tile's dirty flag is cleared
only after its paint transaction succeeds. A rotating cursor prevents a busy
tile from starving the remaining tiles. Each turn checks input before further
background work or painting, and pending tiles do not introduce an idle wait.
An access denial or load error restores the previous folder incrementally with
fresh state and an explicit error message.

Completed, uninterrupted folder reconstructions emit bounded `HATi timing:`
diagnostics in microseconds: blanking, preparation until the first paint
transaction (including document loading and intervening background work),
first paint submission, cumulative tile drawing, paint-frame time and total
elapsed time. Additional lines give each tile's numeric type and first-draw
duration, grouped by seven tile slots. Updates coalesce as usual; there is no
per-event log, pixel cache or retained entity payload for profiling. Measurements
are recorded before summary logging and stop after all visible tiles have
their first successful paint. A superseding navigation or window invalidation
discards the incomplete sample. These are app-side wall timings, not measured
LCD presentation times; begin/end redraw does not guarantee an unlimited atomic
frame swap. Compare immediate navigation with navigation after the font cache's
idle timeout to distinguish warm and cold rendering.

Sensor values honor configured decimal precision and show a bounded gauge arc
when configured and space permits; switch tiles display their live on/off state.
Text tiles wrap, and clock tiles use local wall time, configured
time/date formats and optional battery percentage. The layouts follow HATi;
typography and mapped icon artwork are not pixel-identical to the LVGL renderer.
Weather uses the subscribed daily forecast when available. Forecasts show
temperature highs and lows and, when space permits, condition icons. Two-row
weather cards use a condition/temperature header and larger daily icons,
including on full-width cards shorter than 320 pixels. Large
weather tiles also show precipitation amounts, probabilities and bars;
missing precipitation data is shown as unavailable. Large weather tiles
subscribe to the hourly forecast and plot its temperature when a local clock
and forecast are available. Oversized forecasts or allocation failures can
still stop live updates. Climate shows
temperature, target, mode and a valid associated battery value. Large climate
tiles include a dial, a white target drag handle with an orange border
(gray when off), and a separate red current-temperature marker. Climate tiles now have
touch controls:

- Compact tiles open a full-screen editor. Large single-target tiles (at least
  220 by 180 pixels) also accept direct minus/plus, preset, icon and arc touches;
  touching their remaining area opens the editor.
- Minus/plus use the reported target step (0.5 degrees when absent), snap to
  the minimum-anchored grid and stay within the thermostat's bounds. Missing
  minimum/maximum bounds default to 5/35 degrees; invalid reported bounds or
  steps disable adjustment with an explanation.
- The 16/21 degree presets are sent only when valid for the bounds, step and
  selected range endpoint. The icon toggles heat/off only from those modes
  and only when both are advertised by the entity.
- Arc dragging previews the numeric target, filled arc and knob in place and
  sends one command on release. The LVGL arc and label are changed together
  without replacing objects under the active touch. A target/limits change during a drag cancels
  submission; a new press or redraw discards any unfinished gesture.
- Range thermostats open the editor with separate Low/High selection. Each
  adjustment preserves the other endpoint and never crosses it.
- Home Assistant remains authoritative for displayed target/mode state.
  At most one climate command is awaiting a result. Offline/unavailable,
  unsupported, queue/transport, HA rejection and 30-second timeout failures
  are surfaced; uncertain commands are never retried automatically.
- The LVGL editor skips unchanged live views. Thermostat changes use bounded
  groups, while command notices update only the status strip;
  neither replaces the full-screen frame. After a drag, the preview is restored
  from authoritative state, including when the command fails.

Install the updated Panel and LVGL service together; older services explicitly
reject pointer subscription or in-place preview requests. Restart the device
after replacing the service binaries: merely reopening Panel can reuse an old
LVGL service still held by another client, causing new control requests to return
`-33` even though the updated file is installed.

Actionable tiles and controls show held-touch feedback. Media and climate knobs,
their control areas and buttons take priority over the surrounding tile;
read-only tiles do not receive a highlight.

Media shows track metadata and volume, retaining its layout when
unavailable. Its volume slider follows held pointer moves, updating the fill,
knob and percentage together. Release sends one `media_player.volume_set`
command; unavailable or changed live volume cancels submission. Live state
restores the displayed volume after release. Previous, play/pause, next and the
speaker mute control send Home Assistant media-player commands on release.
Mute requires the live `is_volume_muted` state; unknown state is reported rather
than guessed. Tapping the rest of the tile opens a media controls screen with
the same controls. Command failures are shown and logged; displayed state
continues to follow Home Assistant. Both the tile and controls screen show
album art from the player's `entity_picture` using the bounded Gallery worker;
it refreshes every 10 seconds, and a failed fetch clears the old art. This
requires HATi Gallery and HATi Services with `experimental-gallery` enabled.
Complete baseline or progressive JPEG artwork is handed to the firmware image
decoder before the bounded EApp JPEG parser; firmware falls back to its
progressive decoder when the P4 JPEG unit rejects progressive input.
The controls screen does not yet include a seek control. Install and restart both HATi Panel and HATi Services
when updating these controls, because the new commands require the updated
Services command decoder. Unknown volume displays `--%`.

WLED tiles show live brightness, preset and RGB indicator. Tapping a WLED tile
opens a controls screen with power, release-to-send brightness, a paged preset
dropdown and eight quick RGB swatches. Preset names and order come from the
Home Assistant `select.*` entity's `options`; selecting one uses Home
Assistant's `select_option` service. Admin discovery matches WLED lights to
their preset and restart companions by friendly name (`<base>`,
`<base> Preset`, `<base> Restart`) and stores the selected entity IDs explicitly.
The conventional `select.<light>_preset` ID remains a fallback for older tiles.
Brightness and color commands target the light entity.

Cover
tiles subscribe to both current and legacy entity fields. Energy tiles request
today's statistics through the shared Services cycle, serialize visible targets,
and refresh every five minutes or on local-day rollover. They require a valid
wall clock and Home Assistant connection; failures are logged and shown as
unavailable until the next session or folder change. Energy values use larger
text with the configured unit at bottom-right, or `--` when no unit is configured;
Services does not yet supply Energy unit metadata. Camera tiles use the
separate [HATi Camera](#hati-camera) snapshot app.
Tapping an Energy tile plays the navigation knock and opens a full-screen
Recorder bar chart with `24H` (today by local hour) and `7D` (today and the
preceding six local days) selectors. Tap a bar for its interval and value;
the close button restores the folder. Missing intervals remain empty rather
than appearing as zero. The chart uses the tile's configured unit/precision,
shows loading/offline/error states, and preserves signed changes. The repeated
hour on a daylight-saving fall-back day is combined into its local-hour bar.
Chart requests reuse the existing bounded hourly Energy protocol, one local
day and one configured source at a time, through the shared HA command slot
and acknowledged inbox. Daily tile-total polling pauses while the chart is
open. Period changes and closing discard pending chart results; generation
IDs reject stale touches. No Services or firmware interface upgrade is needed.
Optional
`inter-14.hbf`, `inter-20.hbf`, `inter-28.hbf` and
`material-symbols-32.hbf` files in
`/sys/fonts` provide proportional text and mapped Material Symbols icons; font
load failures are logged and fall back to system text or no icon. Updated firmware
uses the shared kernel font cache described above; older firmware charges fonts
to the native runner's 512 KiB process heap. Executable storage is separate.
Grid reads validate serialized size without allocating a second serialized
copy. Desktop uses 28px text for the climate reading to remain compatible with
older firmware's font allocation. Icon names
use the built-in HATi mapping; `none` disables an icon. A Settings tile shows
the battery level and opens a device settings page with HA and Wi-Fi status,
memory, brightness, screen timeout, Autostart and Return to OS controls, and a
two-step reboot with a red confirmation button. On the standard 640x360 desktop,
the settings page uses a compact layout with brightness and timeout controls side
by side; all buttons remain visible.
At startup and during folder navigation, HATi Panel displays a loading splash
while it reads the grid and stages the panel. It then presents the completed
folder at once, without waiting for Home Assistant state. Navigation and other
controls work once the folder is visible. Live status and preview polling
resume after this initial painting.
Later live updates retain their existing incremental behavior. Missing or invalid root
grids still display their existing error status.
If the shared LVGL service cannot initialize the panel at startup, HATi Panel logs
the error and exits instead of waiting on an error screen.
Device
settings use the OS's discrete brightness and timeout values; missing
capabilities are shown as unavailable. SSID, BSSID and transmit power are not
currently exposed by the OS device interface. Other tile controls and the
full HATi renderers are not included. It reads grids through the experimental Services
endpoint and navigates to folders only when the tile and folder metadata
indicate no PIN. Missing, invalid or PIN-protected folder metadata blocks entry
(return to the root needs no folder metadata); PIN entry is not implemented.
This check is not atomic with the subsequent read and is not a security
boundary. Desktop is the native HATi panel; the old built-in panel is no longer available.
Initial entity events may include Home Assistant context and timestamp
metadata, which the preview accepts but does not display.
The workspace build produces the binary but does not install it.
The default firmware does not register the required Services storage namespace;
the opt-in mode above is required for controlled experiments.

The disconnected ordered entity-set prototype limits the combined serialized
raw entity states to 64 KiB. Exceeding that limit invalidates the entire set
and requires recreating its subscriptions. This is not a heap budget: parsed
states, JSON allocation overhead, incoming messages and temporary copies use
additional memory. The prototype also rejects matching messages and combined
retained states exceeding 4,096 structural characters (`{`, `[`, `:`, `,`
outside strings). This provisional compatibility limit may reject otherwise
valid HA data; exceeding it invalidates the cache and requires a session
reset. A synthetic 24,078-byte event with 12,000 numeric elements was rejected
before full parsing, requesting 16 additional peak heap bytes on the host.
An accepted 4,000-element event requested 344,792 peak additional bytes and
retained 229,741 bytes in a Windows 64-bit host test. These figures exclude the input and
existing allocations. These limits are not a proven device heap budget;
peak device memory remains unmeasured. Desktop uses this cache only in the
experimental preview; production use still requires device memory and live
transport verification.
Derived weather, forecast, climate and media state now uses fallible string
and vector allocations, returning `NoMemory` if one fails. Matching entity
messages use a bounded JSON representation with fallible string, array and
object allocations. The parser limits nesting depth and rejects malformed or
oversized messages before cache updates.
The entity cache stores the entity ID, state and attributes separately rather
than allocating a synthetic JSON object. Its serialized-size and structural
limits retain the same accounting as that object. Retained top-level attributes
use a fallibly grown sorted vector; allocation failure invalidates the set.
Nested values and non-minimal matching events use the same bounded parser.
Building the authentication handshake, filtered subscription, unsubscribe,
energy and control requests also reports allocation failure without sending
or queueing partial work.
Typed command validation does not allocate, and decoding a climate mode
reports allocation failure separately from malformed input.
Unrelated inbox messages are validated and forwarded without expanding their
bodies into JSON values. Envelope scanning decodes field names without
allocating them and grows its nesting stack fallibly. If allocation fails,
the cache is invalidated and the message is not acknowledged.
Flat subscription and unsubscribe results containing only `id`, `type`,
`success` and optional null `result` are processed without full JSON parsing;
other result shapes use the bounded parser.
Initial entity events with the exact `id`, `type`, `event`, `a`, entity ID and
string-state shape, and no attributes, also bypass DOM construction. Their
state and projection allocations are fallible; reordered, duplicate-key,
attribute-bearing or otherwise extended events use the bounded parser. All
matching message paths now report allocation failures without acknowledging
or publishing partial cache state.
In a separate host probe, a 24,051-byte unrelated
result with 12,000 numeric elements requested 16 additional peak heap bytes
for cache processing, excluding the message buffer and existing allocations.
The prototype can track a queued unsubscribe by its request ID and removes
the cached subscription only when the ordered success response arrives.
Rejected or malformed responses invalidate the set; a failure to register an
already queued request requires resetting the session. Its queue helpers
register subscriptions and unsubscriptions immediately after their Services
reply; an uncertain reply invalidates the set. The cache uses a fresh-subscribe
request that rejects an existing subscription rather than reusing its ID; an
older Services app that does not support this request also fails closed.
Ordinary subscribe requests remain idempotent. A definite Services busy
response leaves the cache intact and can be retried. Reconciliation queues at
most one subscription change per call, waits for ordered unsubscription
results before replacing entities and requires the caller to keep pumping the
entire inbox between calls. The separate experimental entity driver owns the
set and serializes changes, imposing a caller-configured monotonic deadline
from the first queue attempt through initial subscription or unsubscribe
completion, including explicit backpressure retries. If no change is needed,
the backpressure deadline is cleared. Timeout, a backwards clock or inbox
failure invalidates the set and requires a Services session reset; an already
acknowledged message that cannot be dispatched also requires a reset.
Desktop uses the driver with a 30-second monotonic deadline. Driver or inbox
failures release the lease and stop live updates; a later app launch starts
with a fresh Services session. This integration is experimental and does not
establish a device heap budget.

The experimental `ESP32OS_CAP_HTTPS_LISTENER` version 1 interface is exposed
only when firmware registers a legacy listener transport; current firmware does not.
It reserves the OS HTTPS identity and listener, polls for requests, reads
request bytes, writes a bounded response, and stops the listener. It does not
expose the private key. The Rust SDK provides `App::https_listener`; the C
table is `esp32os_https_listener_v1`. This interface is not yet a compatibility
promise. HATi Admin uses the separately enabled streaming transport below.

The experimental `hati-admin` target serves the existing embedded admin page
and uses Services for status, PIN verification, settings and documents. It
reads only the exact request head, checks the PIN and write header, then
enforces route limits before accepting or allocating a request body. It
requires the experimental version 2 listener described below. Host tests exercise
the Admin request loop and SDK with simulated HTTPS and IPC callbacks; this is
not device or network validation. Only activate it with the explicit experimental
HTTPS firmware opt-in described above.

Listener version 2 uses the same table prefix as version 1, plus `accept_body`.
It is discoverable only with a streaming transport; version 1 is not advertised
for that transport. The request length includes the declared body, but the
transport queues only the head until the app explicitly accepts the body.
Body reads are sequential from the head offset and may return `EMPTY` while
waiting; the app must retry. The broker buffers at most 8 KiB per accepted
request and applies backpressure. An app may reply without accepting a body.
The opt-in ESP-IDF adapter uses this interface and attempts to stop HTTPD
from draining rejected bodies. It rejects unsupported transfer encoding and
requires the visible Content-Length to match HTTPD's parsed body length.
It remains unregistered unless explicitly enabled: stalled TLS reads, response writes, TLS shutdown,
complete parser framing and device behavior are not yet
proven to have hard deadlines. Listener startup waits at most five seconds
for readiness plus three for cleanup; stop waits at most three seconds. If
the transport thread remains stuck, its slot stays reserved until it exits,
and starting another eapp listener fails rather than overlapping it.

The listener-start argument is a header block naming the request headers to
forward, with every value empty. Requests are framed as `EH`, version byte
`1`, method length `u8`, URI length `u16`, two reserved zero bytes, body
length `u32`, method, URI, a header block, then body. Integers are
little-endian. A header block is a `u16` count followed by entries containing
name length `u8`, value length `u16`, and the ASCII name and value bytes.
Methods and header names are HTTP tokens; URIs are ASCII origin-form without
fragments. Header values contain printable ASCII or tab only. Request headers
must be unique ignoring case; response headers must also be unique except
`Set-Cookie`. Response headers cannot control HTTP framing or connection
management.

The method, URI, header count, header names, header values, header block and
body limits are respectively 16, 2,048, 16, 64, 1,024, 4,096 and 65,536
bytes. The encoded frame is at most 72 KiB; the maximum request head is 6,172
bytes. Response bodies are at most 64 KiB, and read/write calls at most 8 KiB.
Writes must be sequential and `finish_response` succeeds only after the
declared body has been written. Statuses 204, 205 and 304 cannot carry a
response body. Request IDs and listeners are process-owned;
timeouts, cancellation (`ESP32OS_HTTPS_CANCELLED` / `Error::CANCELLED`) and
process exit reject later replies. Closing a
listener invalidates its handle even if the transport reports an error.
The SDK's `http_wire` module validates this framing without allocation;
`decode_request_head` supports reading the body separately in chunks.
The inactive ESP-IDF adapter currently supports GET, POST, PUT, DELETE and
PATCH. While waiting for an app response it checks the underlying socket for
disconnects without consuming TLS data, but encrypted data already queued
or a TLS close notification can prevent prompt detection. Its socket and
server-stop operations do not yet guarantee a hard overall deadline. ESP-IDF
also drains unread request bodies after the handler returns, so oversized or
rejected uploads can keep the server busy. Registration also rejects an
ESP-IDF maximum log level above INFO because debug logging can expose request
headers; component log overrides must be reviewed before activation. It must
not be registered for production until
those limitations are addressed.

After claiming that namespace it publishes the explicitly experimental IPC
endpoint `hati.documents.experimental`, protocol version 1. This endpoint
requires IPC capability version 2 for peer watches and is not a compatibility
promise for the final HATi protocol. Requests are
little-endian bytes: version `1`, operation, followed by:

| Operation | Request fields after operation | Successful response body |
|---|---|---|
| 1 begin read | document kind, folder ID | token `u32`, length `u32` |
| 2 begin write | document kind, folder ID, length `u32` | token `u32` |
| 3 read chunk | token `u32`, offset `u32`, capacity `u16` | EOF `u8`, bytes |
| 4 write chunk | token `u32`, offset `u32`, bytes | empty |
| 5 commit write | token `u32` | empty |
| 6 finish read | token `u32` | empty |
| 7 cancel | token `u32` | empty |
| 32 get HA settings | empty | admin JSON with URL and token-configured flag |
| 33 update HA settings | admin JSON, at most 1,024 bytes | `{"success":true}` |
| 34 verify admin PIN | presence `u8`, authorization length `u16`, authorization bytes | `0` allowed, `1` unauthorized, `2` locked |
| 35 PIN required | empty | `0` disabled, `1` configured |
| 36 certificate fingerprint | empty | 64 ASCII hexadecimal characters |
| 40 acquire Desktop lease | empty | empty |
| 41 release Desktop lease | empty | empty |
| 42 HA status | empty | connection `u8`, epoch `u64`, message ID `u32`, length `u32` |
| 43 read HA message | ID `u32`, offset `u32`, capacity `u16` | total length `u32`, bytes |
| 44 acknowledge HA message | ID `u32` | empty |
| 45 queue HA command | kind `u8`, entity length `u8`, epoch `u64`, entity bytes, parameters | HA message ID `u64` |
| 52 queue HA energy request | epoch `u64`, kind `u8`, optional statistics fields | HA message ID `u64` |
| 53 start Energy cycle | same fields as operation 52 kind `1` | cycle token `u32` |
| 54 inspect Energy cycle | epoch `u64`, cycle token `u32` | phase `u8`, error `i32`, total `f64` |
| 55 release Energy cycle | epoch `u64`, cycle token `u32` | empty |

Kind `0` is a grid (folder ID 0–9); kind `1` is folders (ID must be zero).
Responses start with version, operation, and signed status `i32`, followed
by the response body. Status zero means success; invalid settings requests
may include a bounded, non-secret error message, while document errors have
no body. A
missing file returns `-5`, invalid input `-33`, a busy service `-35`,
oversized data `-37`, and allocation exhaustion `-30`; storage errors,
including committed-cleanup and recovery-failed, retain their host codes.
Requests and responses must also be matched by the generic IPC request ID.
The portable document client's `read_optional` returns no document only when
begin-read reports `-5`; a not-found response during a transfer is an error
and still triggers transfer cleanup. The Desktop preview visibly reports an
unconfigured root grid instead of treating transfer failures as empty data.
PIN verification reads the existing setting inside Services, fails closed if
it cannot be read or is invalid, and preserves the five-attempt, one-minute
lockout. A changed PIN resets the lockout. Neither the stored PIN nor the
authorization value appears in replies or logs. Admin must still enforce the
write-header policy after verification.

The experimental Desktop lease does not report HA readiness. One Desktop endpoint may
hold it; reacquiring and releasing an already vacant lease are idempotent.
Another endpoint cannot acquire or release an active lease. Services watches
the owner's endpoint and releases the lease if it exits; suspending the same
Desktop for Dart does not release it. A lost acquire reply has an uncertain
outcome, so the owner can safely retry. Services rolls back a newly acquired
lease if it cannot watch the owner or deliver its reply. The portable
`desktop_lease::Client` uses the existing bounded request/reply transport.

With the separately enabled experimental asynchronous WebSocket capability,
Services starts the HA handshake only while a Desktop lease is held, retries
failures, and closes on lease loss or settings changes. It does not start a
replacement until the previous worker has exited; a stuck worker blocks
reconnection. Services also uses the experimental version 3 named WebSocket
slot `hati.ha`, so a new Services process cannot reuse that slot until the old
worker and socket destructor exit. This coordination applies only to clients
using that slot; it does not prevent other trusted code from opening separate
connections. The lease owner may poll status and read one queued raw UTF-8
WebSocket message in chunks of at most 1,984 bytes, then acknowledge its ID.
Reads and repeated acknowledgements are idempotent. Non-owners cannot inspect
or acknowledge messages. The queue is bounded to one message of at most 32 KiB,
in addition to the OS socket's own one-message queue; a slow reader applies
backpressure and may delay WebSocket control frames. An epoch change invalidates
pending messages and requires resynchronization. Epochs and IDs are scoped to
one Services process, so clients must also resynchronize after its endpoint
changes. Status is `0` offline, `1` connecting, `2` authenticated and subscribed;
an absent message has ID and length zero. The portable `ha_events::Client`
validates replies. This does not yet provide a functional Desktop. Firmware
does not enable the capability; transport
cancellation and shutdown remain unproven on hardware.

The owner may queue up to eight typed commands using operation 45 and the epoch
obtained from status. The `ha_commands::Client` encodes and validates supported
light, switch, boolean helper (`input_boolean`), scene, script and climate actions.
Boolean helpers support on/off only, using their own Home Assistant domain.
Kinds `0`/`1` are on/off,
`2` brightness (`u8`), `3` color temperature (`u16`), `4` RGB (three bytes),
`5` scene/script run, `6` climate temperature (`f64`), `7` climate range (two
`f64` values), `8` climate mode (UTF-8), and `9` media volume (0-100 `u8`); integers and floats are
little-endian. Services serializes commands, waits up to 15 seconds for each
matching HA result, and forwards that result through the message inbox. A
successful IPC reply means queued, not executed. A lost reply, disconnect or
timeout leaves the outcome uncertain: do not automatically retry. Pair command
IDs with the epoch and resynchronize when it changes.

Operation 52 lets the Desktop lease owner queue `energy/get_prefs` (kind `0`)
or hourly `recorder/statistics_during_period` (kind `1`) via
`ha_energy::Client::send`. Kind `1` adds a statistic ID length `u8`, the
ASCII graphic ID (1–255 bytes), then UTC start and end as 20-byte
`YYYY-MM-DDTHH:MM:SSZ` timestamps. Dates must be valid and at least 2023;
the interval must be positive and no longer than 25 hours. Clients must
calculate the correct local-day interval, including daylight-saving changes.
Requests share the eight-entry queue, single in-flight request, timeout and
inbox with commands and subscriptions. The IPC reply means queued, not
accepted. Read the matching successful HA result from the inbox and validate
preferences with `energy::sources` or statistics with `energy::total`.
Lost replies and disconnects leave the outcome uncertain; epoch or endpoint
changes require resynchronization.

Operations 53–55 run one owner-scoped Energy cycle for one configured
statistic ID or `consumption_total`. Services obtains preferences and requests
matching hourly statistics serially on the shared socket, retrying when the
command queue is full. For `consumption_total` it adds signed electricity
sources; missing or failed data produces a failed result rather than a partial
total. The client supplies the local-day UTC interval in the same format as
operation 52 and must drain and acknowledge **all** HA inbox messages while
the cycle runs. Status phase is `1` running, `2` ready, or `3` failed; the
signed error is nonzero only on failure and the finite total is valid only
when ready. One cycle may exist at a time. Repeating an identical start returns
the same token; release is idempotent until another cycle starts. Release
discards the cycle but cannot cancel an already queued HA request. Lease loss,
session reset or endpoint change invalidates the cycle. `ha_energy::Client`
validates the wire replies. Automatic refresh, multiple simultaneous targets
and Desktop integration are not implemented. The cycle is experimental;
runtime memory usage and live HA behavior remain unverified. The 384 KiB
loaded-image cap is not a runtime heap budget; both executable allocation and
the system's PSRAM reserve still apply.

For ordered initial state and updates, the lease owner may use operations 50
and 51 to subscribe to or unsubscribe from one validated entity using the
existing WebSocket. A subscribe request contains the current little-endian
`u64` epoch, `u8` entity length and UTF-8 entity; unsubscribe contains the
epoch and a `u64` subscription ID. Replies contain the assigned `u64` HA
request ID. The IPC reply means queued, not accepted; HA results and compact
entity events arrive in the ordinary inbox. At most 70 subscriptions are
retained, sharing the eight-entry command queue. Repeating a subscribe for an
already pending or active entity returns its existing ID, not a new initial
event. A repeated pending unsubscribe returns the same request ID; the most
recent successful unsubscribe can also be repeated. Subscription rejection
and failed unsubscription are visible in HA result messages. Disconnects,
timeouts and endpoint changes require resubscription.

`hati_core::tile::visible_entities` supplies visible-tile selection, legacy
entity fields and derived climate, WLED and weather entities to the native
renderers. Desktop subscribes to this list and reports a limit or
queue failure instead of silently omitting entities.

With IPC v3, Desktop enables event wake and negotiates the owner-only HA inbox
watch (operation 100). Services sends a coalesced readiness hint when the
connection, epoch or inbox head changes; Desktop still reads and acknowledges
the inbox in order. A busy IPC queue is retried. Older firmware or Services
fall back to timed Desktop polling, with a log message. While a subscription
is pending, Desktop retains a timed retry and deadline check so backpressure
or a missing HA reply cannot stall indefinitely. With IPC v4, Services uses a
headless readiness wait, interruptible by IPC and WebSocket worker changes.
It retains a 30 ms maintenance timer for deadlines and other asynchronous work;
older firmware uses timed polling instead.

`ha_entities::EntitySubscription` processes the HA result followed by the
initial `subscribe_entities` event and compact diffs for one entity. It bounds
each cached state to 32 KiB and invalidates on malformed data, gaps, reordering
or epoch changes. Feed **every** inbox message to every active cache in inbox
ID order, including unrelated messages; apply state only after the initial
event. Repeated reads of the same inbox ID are ignored. Do not separately
apply broad `state_changed` messages to those same caches; discard a cache
after a successful unsubscribe. Entity filtering
must be supported by the HA server; rejection is explicit. The first snapshot
and subsequent changes use the same subscription as described by the
[Home Assistant WebSocket documentation](https://contributors.home-assistant.io/core/internals/websocket-api/#subscribe-to-entities).
This remains experimental and its peak memory, live transport and Desktop
integration have not been verified.

`ha_entity_set::EntitySet` applies each inbox message to all registered
subscriptions after parsing it once. Gaps, epoch changes and invalid
messages invalidate the entire set; remove a subscription only after its
successful unsubscribe result has been ingested. `ha_entity_pump::poll`
reads and rechecks one complete inbox message before applying and
acknowledging it, then returns that message for command, Energy and
unsubscribe tracking. A failure to dispatch a returned message also requires
resetting the session, since it is already acknowledged. It invalidates the set on errors, disconnect with live
state, or uncertain acknowledgement. The caller must release or reset the
session after a failure, because an unacknowledged message may remain.
Desktop now uses these helpers for its visible-entity subscriptions and live
state preview. Although subscription count, message size and aggregate
serialized cache size are bounded, aggregate runtime allocations and peak
device memory are not yet budgeted, so the integration is not ready for
production use.

With the separately enabled experimental streaming GET capability, the lease
owner can start one initial-state request with operation 46, inspect it with
47, read a completed response in chunks with 48, and release it with 49.
`ha_snapshot::Client` validates the replies. Requests require the current
ready-session epoch. Start only after releasing any previous snapshot; if the
start reply is lost, inspect status rather than starting another request. A
successful response is at most 32 KiB, must
be HTTP 200 and must contain a valid state for the requested entity. Partial
or failed responses are never readable. Reads are idempotent; a successful
release may be repeated until a new snapshot starts or the epoch changes.
Lease loss, settings changes and session resets discard the
snapshot; IDs and epochs are process-scoped. The 30-second logical deadline
does not guarantee interruption of blocked backend calls.
Start carries a little-endian `u64` epoch, `u8` entity length and UTF-8 entity;
its reply contains a nonzero `u32` transfer ID. Status returns phase (`0` idle,
`1` pending, `2` ready, `3` failed), `u64` epoch, `u32` ID, `u32` ready length,
`u16` HTTP status (zero if unavailable) and `i32` error. Read takes a `u32`
ID, `u32` offset and `u16` capacity (at most 1,984), and returns the total
length followed by bytes. Release takes the `u32` ID. Integers are
little-endian.

These snapshots are an experimental transport, not yet a safe state-seeding
protocol: REST and queued WebSocket events can race. A future Desktop must
reconcile event ordering and entity revisions, including events still queued
in the socket, before applying a snapshot. No such ordering barrier exists
yet, so snapshot results must not be used as authoritative state.

Only one transfer may be active at a time; other clients receive busy.
Chunks are at most 1,984 bytes, write offsets must be sequential, and
commits validate the entire document before atomic replacement. Read chunks
come from a stable snapshot and may be requested again by offset. A transfer
expires after 15 seconds without a successful chunk; clients must finish or
cancel explicitly. The service watches the active client's endpoint and
cancels its transfer on exit; the idle deadline also bounds abandoned
transfers. Grid writes are limited to 64 KiB and folder writes to 8,191
bytes. Memory use and behavior on hardware have not been measured.
If a commit reply is lost, the write may already have succeeded; read the
document before deciding whether to retry. The portable `document_client`
module implements the chunk protocol over a caller-provided bounded
request/reply transport. It reports failed cancellation separately and marks
commit errors as potentially committed. The experimental `hati-ipc` adapter
connects it to the native IPC capability, correlates replies, enforces a
deadline and forwards unrelated IPC and UI events to its caller. The caller
must publish an endpoint, reserve request IDs and dispatch those events without
reentrant IPC receives. `RemoteDocuments` adapts this client to the existing
admin document-route logic; it does not supply an HTTPS server or authentication.
The portable `settings_client` reuses that transport. Settings reads never
return the HA token; a token omitted from an update preserves the existing
one. A failed update reply or storage error has an uncertain commit outcome.
`admin_settings` maps this client to the existing settings route shapes and
returns service failures explicitly. Its caller must authenticate requests and
enforce the admin-header policy before dispatch; it is not an HTTPS server.
The portable `admin_api` combines settings and document routes over one
transport; it has the same authentication prerequisite.

`ESP32OS_CAP_AUTHENTICATED_GET` version 2 is an experimental asynchronous
GET interface. Firmware does not enable it, and the version 1 interface remains available.
It copies URL, token and CA into OS-owned memory and starts a bounded worker;
no worker retains eapp pointers. The C table is
`esp32os_authenticated_get_v2`, and Rust uses `App::async_authenticated_get`.
The maximum body is 256 KiB and reads are limited to 8 KiB. Up to two
operations are retained, including completed handles awaiting release and
released requests whose workers have not exited. Poll reports HTTP status
and body length separately from transport errors, and reports whether the
worker is still running. Deadlines are 1–120,000 ms; timeout or cancellation
discard any later response but do **not** forcibly interrupt the backend.
Before starting a worker, the broker checks free internal RAM against the
network reserve plus the worker stack and input overhead. This is a
best-effort check, not a reservation or a guarantee against concurrent
allocations. The Rust SDK retries a failed explicit release once on drop;
the original release error is still returned.
The experimental firmware connector checks whether the request is still
active before opening, between connection and headers, and between response
reads, limiting each read to 8 KiB. Controlled body reads use a one-second
transport timeout and retry ordinary read timeouts while the operation remains
active; a slow trickle inside one IDF read can still delay cancellation. The
controlled connector resolves names
through two bounded lwIP callback slots, retaining an abandoned slot until
its callback finishes. It connects to the resulting IP while retaining the
original hostname for TLS validation and SNI and the original HTTP Host
header. Cancellation, deadline expiry and process exit stop it at the next
check; subsequent numeric-address lookup, TLS, socket or cleanup operations
may still block. The resolver and hostname preservation have host tests but
have not been verified against a live server or on hardware.
The worker and its slot remain allocated until it really exits, even after
release or process death. Current responses are buffered once in OS memory
before chunked reads; this is not streaming while the response arrives.
The connector does not guarantee prompt cancellation or a hard overall
deadline across DNS, TLS and socket operations. Do not enable this prototype
for production until that backend support and device memory tests exist.

`ESP32OS_CAP_AUTHENTICATED_GET` version 3 is a separate streaming-GET
prototype, disabled by default and not for production. It uses an 8 KiB
bounded queue and backpressure, with a caller-selected limit up to 32 MiB.
The streaming HTTP and asynchronous WebSocket worker stacks use the registered
external-stack starter when available; otherwise they use ordinary threads.
Their internal-memory checks still preserve the network reserve and count the
stack when no external starter is registered. An external stack also requires
enough PSRAM to preserve the graphics reserve. These checks are best-effort,
not reservations against concurrent allocations.
The non-streaming interfaces retain their 256 KiB limit. Rust uses `App::streaming_authenticated_get`;
C uses `esp32os_authenticated_get_v3`. Poll reports response status when
headers arrive, queued bytes, operation state and whether the worker still
runs. Reads consume 1–8,192 bytes sequentially, return `BUSY` when waiting
and return zero only after successful EOF. A failed, cancelled or timed-out
transfer can have delivered partial bytes; discard them unless completion
succeeds. Release and owner exit retain a slot until its worker exits. The
connector shares the authenticated-GET concurrency limit and version 2's
unresolved transport and live TLS-verification caveats; none of these calls
guarantees a hard deadline.

Version 4 adds `App::streaming_public_get` and the C
`esp32os_authenticated_get_v4` interface for requests without an
Authorization header. It is available only with the experimental streaming
transport and a registered public backend. It does not follow redirects;
callers must check the HTTP status and discard partial data on failure. HTTPS
uses the trust bundle or the supplied CA. Signed URLs must be kept out of
logs and IPC. This transport has host tests and a build-only firmware check,
but no live-server or device verification.

Version 5 retains the version 4 layout and provides a 32 KiB queue and
32 KiB maximum read for authenticated streams started through its `start`.
Public streams continue to use an 8 KiB queue. Rust uses
`App::streaming_authenticated_get_large`; C uses `esp32os_authenticated_get_v5`.
Versions 3 and 4 retain their existing 8 KiB limits.

Clock capability version 2 adds cooperative `sleep_ms` for background apps
that have no window. It accepts 0 through 1,000 ms and rounds up to the
system's 10 ms scheduler unit. Version 1 remains available unchanged.
`App::clock_with_sleep` exposes version 2 in Rust. Sleep does not receive GUI
or IPC messages; the caller must poll and handle those explicitly.

`ESP32OS_CAP_TEXT_WEBSOCKET` version 1 provides process-owned text sockets:
connect, send, receive and close. URLs are at most 269 bytes; sends are at
most 8 KiB and receives at most 32 KiB. Receive returns zero when no message
is ready; empty text messages are indistinguishable from that condition.
At most four native sockets are reserved system-wide. Handles are invalidated
on normal exit, crash or forced termination. Operations on the same socket
serialize, but blocked sockets do not hold the global registry or block
unrelated sockets. Explicit close can block in the platform transport.
Process cleanup schedules an OS-owned worker per socket instead of waiting;
the socket's slot remains reserved until cleanup actually finishes. Worker
creation failures are logged once per socket and retried by the process reaper
at most once per second. Up to four
cleanup workers may each require a 16 KiB stack. This does not bound the
underlying transport or make the interface asynchronous or cancellable.
In particular, an app thread blocked in connect, send, receive or explicit
close can prevent the process from reaching cleanup in the first place.

The experimental `ESP32OS_CAP_TEXT_WEBSOCKET` version 2 worker is disabled by
default and must not be enabled for production. The opt-in firmware switch
above enables the controlled connector and prototype worker. The Rust SDK
exposes it as `App::async_text_websocket` when explicitly enabled.
It copies connection and send data into OS-owned memory, buffers one received
message and one pending send per socket, and invalidates handles on process
exit. Poll reports connection status, send status, available receive length
and whether the worker is still running. Consume a completed send result
before sending again. A too-small receive buffer leaves the message queued.
Connect and send deadlines accept 1 through 120,000 ms; expiration of either
retires the socket. Close cancels a pending send with `ESP32OS_WS_CANCELLED`.
Close and release return without waiting for a blocked connector, read,
write or destructor; the slot remains reserved until that worker finishes.
A timed-out send has an uncertain delivery outcome. Its reservations share
the existing four-socket limit. It cannot guarantee transport cancellation,
cleanup, or hard deadlines.
Version 3 adds `start_exclusive` with a 1–48 byte lowercase ASCII key using
letters, digits, `.`, `_` or `-`. Keys are shared across processes, and a
running worker retains its key through owner exit and socket destruction;
attempting the same key returns busy. Rust exposes
`App::exclusive_async_text_websocket`; C uses `esp32os_text_websocket_v3`.
This is coordination between cooperating trusted apps, not isolation or
enforcement against unkeyed v1/v2 sockets. The capability is experimental and
inherits all v2 transport and shutdown limitations.
Version 4 adds an exclusive connection with a host-owned receive buffer of
32 KiB through 1 MiB and bounded, non-consuming offset reads. Explicit
acknowledgement releases each message; readers must discard it on errors,
disconnect or epoch change. Rust exposes `App::bounded_async_text_websocket`;
C uses `esp32os_text_websocket_v4`. The buffer is reserved for the connection's
lifetime subject to the system-memory reserve. This version remains
experimental and inherits the same shutdown and backpressure limitations.
Version 5 adds `resize_receive`, which changes that buffer between 32 KiB and
1 MiB without reconnecting. Retry after `BUSY`, consume any held message, and
wait for success before sending a request that needs the new size. Allocation
can fail while retaining the old buffer. Rust exposes
`App::resizable_async_text_websocket`; C uses `esp32os_text_websocket_v5`.
Resizing temporarily requires both buffers and remains experimental.
Version 6 adds an exclusive, bounded streaming socket with a 4 KiB
firmware-owned receive buffer. Rust exposes
`App::streaming_async_text_websocket`; C uses `esp32os_text_websocket_v6`.
Each receive consumes one chunk and reports message start/end flags; UTF-8 is
validated incrementally and characters may span chunks. `EMPTY` means no
chunk is ready; zero-length messages are valid, so
callers must attempt a receive after a wake even when the reported length is
zero. `App::switchable_async_text_websocket` can switch between chunks and
complete messages on the same connection. Retry mode changes after `BUSY` and
drain pending messages; switching back restores a 32 KiB receive buffer.
This transport is not yet used by Services discovery.
The experimental firmware connector resolves hostnames through the shared
two-slot callback-based DNS resolver. A transport adapter connects to the
resolved address while passing the original hostname to the WebSocket
upgrade and TLS certificate/SNI configuration. Cancellation is checked during
DNS, around connection setup, between transport calls in the WebSocket
handshake and between WebSocket I/O calls. Controlled transport readiness
polls use at most 100 ms slices, but individual
numeric-address lookup, TCP, TLS, WebSocket read/write, handshake and
destruction calls can still block. Host tests and a
firmware build do not establish live TLS or device behavior.

The LCD-X HATi firmware registers the connector. `wss://` and `https://`
verify certificates using the device trust bundle or the supplied PEM CA
(at most 8 KiB). `ws://` and `http://` explicitly select plaintext and reject
a CA. The URL is the full WebSocket endpoint, including its path; userinfo
and fragments are rejected. The caller must not put credentials in the URL.
`App::text_websocket` provides a Rust handle, whose `close` reports errors.
This facility has host-adapter tests and a firmware build, but has not been
verified against a live server or on hardware.

`ESP32OS_CAP_AUTHENTICATED_GET` version 1 supplies a bounded synchronous
Bearer-authenticated GET for JSON or images. It reports the HTTP status
separately from transport errors, never follows redirects and requires one
extra byte in the caller's output buffer. Bodies are limited to 256 KiB;
at most two requests can run concurrently. HTTPS uses the device trust bundle
or the caller's PEM CA, while an explicit `http://` URL uses plaintext. URLs
are limited to 528 bytes; userinfo and fragments are rejected. Do not put
credentials in the URL.
Calls may block in the platform's network operations and cannot yet be
cancelled or streamed. The interface does not provide other methods or
arbitrary headers. Input and output buffers must not overlap. The connector
is registered when Wi-Fi initializes and is not yet hardware-verified.
Authenticated HTTP requests are refused when ESP-IDF's maximum log level is
above INFO, because its debug logs can include authorization headers.

`ESP32OS_CAP_PROCESS` version 1 launches an absolute `.eapp` path with up to
255 UTF-8 bytes each for path and arguments. The normalized path, separator
and arguments together must also fit 256 Unicode characters. It returns a
positive PID or an explicit error. It also reports whether a PID is running, exited normally,
was terminated, crashed, or exhausted its heap. `ESP32OS_IPC_NO_PEER` means
unknown: it can also occur briefly between process removal and recording its
exit, or after the bounded exit history has discarded an old record. Poll
with a deadline and report an unknown result rather than treating it as a
successful exit. The Rust equivalents are `App::process`, `Process::launch`
and `Process::status`.

`window_layer(false)` moves the caller's current window below the taskbar;
`window_layer(true)` restores it above the taskbar. Both report errors, and
neither launches, hides, or waits for another app. A caller implementing a
handoff must restore the layer on every launch/exit error path. This
interface does not provide child ownership, supervision, or isolation.

Process version 2 preserves the v1 prefix and adds `close_window()` (Rust:
`Process::close_window`). It removes only the calling process's window, releases
its input focus and invalidates the exposed area for repaint, without ending
the process or unpublishing its IPC endpoint. Closing an absent window succeeds.
Drawing a new window opens it again. The v1 interface remains unchanged.

`ESP32OS_CAP_IPC` version 1 provides nonblocking named process endpoints and
byte-copy messages. Each process publishes at most one unique ASCII name
(1–32 letters, digits, `.`, `_` or `-`) and a nonzero protocol version.
Discovery requires an exact version match. Requests use a nonzero
client-chosen ID unique among that client's outstanding requests, plus a
nonzero timeout in milliseconds. A server may reply after receiving the
request; clients may cancel queued or delivered requests, including a queued
reply. Events carry no request ID or delivery acknowledgement. Neither
messages nor endpoints retain caller buffers or code pointers.

`receive` polls; `ESP32OS_IPC_EMPTY` means no message. The message kind is
request, reply, event or failure; failure's `status` reports timeout or peer
exit, and has no payload. Deadlines are checked during IPC operations and
must be consumed with `receive` or cancelled. An undersized receive buffer
returns `ESP32OS_IPC_TOO_SMALL` without removing the message; use a
`ESP32OS_IPC_MAX_PAYLOAD` buffer when the size is unknown. A peer can exit
after discovery, so requests and replies can still fail. Unpublishing or
process cleanup removes the endpoint and outstanding messages and notifies
clients with pending requests. A reply already queued remains deliverable
after its sender exits.

IPC version 2 extends version 1 with one-shot peer watches. After both
processes publish, `watch` registers an endpoint by PID or returns an error
if it is already gone. Unpublishing or process exit produces an
`ESP32OS_IPC_PEER_EXIT` message with that PID, status `ESP32OS_IPC_PEER_GONE`,
and no payload, even when the ordinary message queue is full. A delivered watch
is removed; `unwatch` removes an active or pending watch. Duplicate watches
return busy, and watcher exit reclaims its watches. At most 56 watches exist
system-wide, with at most seven per watcher including pending exit messages.
`App::ipc_with_peer_watch` exposes this in Rust; version 1
remains available unchanged. A watch tracks the endpoint, not an isolated
process or a durable identity, and must be re-established after reconnection.

IPC version 3 extends v2 with `enable_event_wake`. In Rust, obtain it with
`App::ipc_with_event_wake()`, publish the endpoint, then call
`Ipc::enable_event_wake()`. In C, request `ESP32OS_CAP_IPC` version 3 as
`esp32os_ipc_v3` and call `enable_event_wake` after `base.base.publish`.
Requesting v3 alone does not enable wakeups. Enabling is idempotent and
requires the caller's published endpoint; unpublish or process cleanup
removes the opt-in. The v3 table also includes the v2 peer-watch operations.

An opted-in process's `app.event()` / `api->event` reports
`EVENT_IPC_READY` / `ESP32OS_EVENT_IPC_READY` (9) when a message,
request failure or watched peer exit is available. Readiness is coalesced and
level-triggered: drain `receive` until `IPC_EMPTY` before waiting again.
Existing UI events take priority. Other threads of the same process can
consume or cancel readiness, and kernel workers may signal a coalesced
readiness hint, so a subsequent receive may be empty. As with
v1/v2, deadline expiry is checked lazily; an event wait checks it at least
every 50 ms. The wake does not increase IPC queue capacity or grant access to
another process's endpoint. Existing v1/v2 callers are not opted in.

IPC version 4 adds a headless-only wait without changing UI event handling.
In Rust use `App::ipc_with_headless_wait()`, `publish`, then
`enable_event_wake()`. `Ipc::wait_ready(timeout_ms)` returns `Ok(true)` for
IPC readiness or a kernel-worker hint, `Ok(false)` on timeout, and an error
if the endpoint is absent (`NO_PEER`) or wake is not enabled (`INVALID`).
`0` checks immediately and `WAIT_FOREVER` waits indefinitely. In C, request
`esp32os_ipc_v4`; `wait_ready` returns 1 for ready, 0 for timeout, or a
negative error. The v4 table includes v3's operations. Versions 1–3 remain
unchanged and do not provide this wait.

The wait never consumes or prioritizes UI events, including a persistent
redraw; it is intended for headless processes, not as a UI event loop. IPC
messages remain level-triggered until received, while worker hints are
coalesced and consumed by either this wait or `app.event()`. Poll the relevant
worker state and drain IPC after a wake; an empty receive is possible. Request
deadlines are checked at least every 50 ms, as with the v3 event path.
Publish before starting asynchronous WebSocket work so early worker hints have
an endpoint. WebSocket connect, receive, send completion, failure, resize
completion and worker exit signal hints. WebSocket timeouts remain lazy: a
backend blocked without a controlled callback cannot report its timeout until
it returns or a caller polls. Use a finite wait and poll when that matters.

Current conservative limits are eight endpoints, eight queued messages per
endpoint, eight outstanding requests per client, 32 outstanding requests
system-wide, and 2,048 bytes per message. Split larger documents into chunks.
Full queues or request slots return `ESP32OS_IPC_BUSY`; allocation failures
and OS memory reserves are reported explicitly. These preliminary limits are
not yet validated against the HATi workload on hardware and may need revision.
Rust exposes the same interface through `App::ipc`. Native code remains
trusted and shares the firmware address space; IPC is not an isolation
mechanism.

The [IPC example](rust/esp32os-app/examples/ipc.rs) accepts `server` or
`client` as its launch argument. Build and validate its ELF without executing
it on a device:

```powershell
Push-Location esp32\apps\rust
cargo build --release -p esp32os-app --example ipc
Pop-Location
cargo run --manifest-path esp32\kern\Cargo.toml --example check_app -- esp32\target\native-rust-apps\riscv32imac-unknown-none-elf\release\examples\ipc
```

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
  reveals it again. The ABI-1 base prefix is unchanged. Earlier firmware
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

Without memory metadata, the app gets a 512 KiB heap and 64 KiB main stack in PSRAM, plus a separate
PSRAM executable allocation. Images are limited to 512 KiB on disk and
384 KiB loaded, including data, BSS and gaps. The cap is not a fixed allocation:
the loader reserves only the actual aligned image size. Older OS images limit
loaded apps to 320 KiB or 256 KiB and need updating for larger apps. The executable allocator requires
512 KiB of PSRAM to remain free after 128-byte alignment. The file is buffered
in the launching process, so the file limit does not guarantee enough heap;
an app may fail to start if memory is insufficient. Task Manager displays the
executable basename for native apps.

The Rust ELF parser and firmware C executable allocator enforce the same
loaded-image cap. Validate both when changing it:

```powershell
cargo test --manifest-path esp32\kern\Cargo.toml native_image::tests --quiet
node --test esp32\firmware\tests\native_app.test.cjs
```

### Optional shared native heap

Build firmware with `-NativeApps -NativeGlobalHeap` to let **all native apps**
allocate directly from the shared PSRAM heap instead of reserving a fixed
512 KiB heap per app. This option is off by default and does not change
built-in programs, the native ABI, or the executable-size limit. Existing
`.eapp` files do not need rebuilding.

The switch enables the firmware/kernel Cargo feature `native-global-heap`.
For example, add `-NativeGlobalHeap` to the existing LCD-X build command:

```powershell
.\esp32\firmware\bauen_flashen.ps1 -Board waveshare-lcd-x -Nur esp32os -HatiPreview -HatiLayout12M -NativeApps -NativeGlobalHeap -HatiEapps -HatiEappHttps -HatiEappWebSocket -NurBauen
```

The build directory gains a final `g` suffix (for that example,
`C:\eh12nehwg`), keeping the default firmware output separate.

There is no fixed per-app quota. Each allocation must fit a contiguous block
while leaving at least 512 KiB of total free PSRAM, including allocation
headers/alignment. This is an admission check, not an absolute guarantee
against concurrent kernel allocations or PSRAM fragmentation. Small native
allocations also stay in PSRAM rather than consuming internal RAM.

ABI and Rust process allocations, plus main/child task stacks, remain
process-owned and are reclaimed after all tasks stop, even without stack
unwinding. The main stack remains 64 KiB; only a small private bookkeeping
arena remains. Task Manager includes shared allocation/header bytes in
current and peak usage. Its process-size column is the memory currently
backed by PSRAM (bookkeeping arena plus live shared blocks), **not a quota**.
The free-memory calls report currently available shared PSRAM less the
reserve, rather than a private heap's remaining capacity.
Existing kernel and built-in program-pool reservations still reduce the
shared PSRAM available to native apps; this option does not resize them.

The shared-heap option does not itself change rendering. The legacy LCD-X
bufferless/atomic/single-framebuffer variants are no longer available.
Normal window composition and the shared service's
[physical native mode](../../docs/lvgl-service.md#physical-native-mode-opt-in)
are independent of shared-heap allocation.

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
The native LVGL adapter can also be tested with CMake, Ninja and a host C
compiler (use `-DCMAKE_C_COMPILER=gcc` when GCC is not CMake's default):

```powershell
cmake -S esp32\apps\lvgl\tests -B esp32\target\lvgl-native-tests -G Ninja -DCMAKE_BUILD_TYPE=Release
cmake --build esp32\target\lvgl-native-tests --parallel 2
ctest --test-dir esp32\target\lvgl-native-tests --output-on-failure
```

This runs the real bundled LVGL and C adapter with simulated legacy and v3
display interfaces. It checks native masked-fill pixel parity in both
orientations, click delivery, overlapping group order, a
20,000-pixel flush limit when replacing a 100x100 group on a 1280x800 screen,
and one flush-ready notification per nonempty refresh, including multi-strip
and error cases.
Before relying on this on hardware, verify launch from each medium,
Increment/Save/Close/reopen, both copies running concurrently, forced
termination with memory recovery, and a missing/removed card. No device
flashing, formatting or file upload is performed by these host checks.
