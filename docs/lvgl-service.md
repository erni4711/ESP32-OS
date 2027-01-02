# Shared LVGL service

`lvgl-service.eapp` hosts LVGL v9.3.0 as a native ESP32-OS application.
Other EApps send it UI requests over local IPC instead of linking a separate
LVGL runtime into every client. LVGL is not part of the privileged kernel.

The service owns the LVGL objects, timers, input processing, and a kernel-owned
window. Clients retain their application logic and state. HATi Panel, HATi
Dart, the LVGL demo, and supported Gallery/Camera views use this arrangement.
It runs without an ESPHome runtime.

## Architecture

```mermaid
flowchart TD
    Panel[HATi Panel] <-->|Scenes and input events| IPC[Versioned local IPC]
    Dart[HATi Dart] <-->|Game state and clicks| IPC
    Media[Gallery and Camera LVGL views] <-->|Scenes and images| IPC
    Demo[Demo client] <-->|Labels and buttons| IPC
    IPC <--> Service[lvgl-service.eapp]
    Service --> LVGL[LVGL runtime and client screens]
    LVGL --> Adapter[ESP32-OS LVGL adapter]
    Adapter -->|RGB565 drawing and redraw transactions| Kernel[Kernel-owned window framebuffer]
    Kernel --> Compositor[OS composition and firmware display output]
    Compositor --> LCD[LCD scanout]
    Input[Local pointer input] --> Adapter
    Adapter --> LVGL
```

| Layer | Implementation |
| --- | --- |
| Service lifecycle, sessions, request handling | [lvgl-service](../esp32/apps/rust/lvgl-service/) |
| Rust wrapper around the C adapter | [lvgl-sdk](../esp32/apps/rust/lvgl-sdk/) |
| LVGL display, input, drawing, and scene adapter | [esp32os_lvgl.c](../esp32/apps/lvgl/esp32os_lvgl.c) |
| Wire requests and events | [lvgl-protocol](../esp32/apps/rust/lvgl-protocol/) |
| Standalone Rust client | [lvgl-remote](../esp32/apps/rust/lvgl-remote/) |
| Integration with an existing HATi IPC endpoint | [hati-ipc](../esp32/apps/rust/hati-ipc/) |

The service does not own Home Assistant connections, HATi document storage,
or game rules. Those remain in HATi Services and the client apps.

## Discovery and session lifecycle

The service publishes the version-1 endpoint `esp32os.lvgl`. A client first
discovers that endpoint; if it is absent, the client SDK launches
`/sys/apps/lvgl-service.eapp` and waits for readiness. Clients watch the peer
so a service exit is reported rather than mistaken for a successful request.

Up to four clients can hold sessions, subject to available memory and IPC
resources. A client cannot open a second session for the same peer. Each
session has its own LVGL screen:

- The newest screen is active and receives input.
- Background sessions can update their UI but do not receive touch input.
- Closing the active session restores the previous screen.
- Client exit releases its session through peer-exit handling.
- Opening a session raises the shared service window above native windows.
- The window retains the first session's title until all sessions close.

When the final session closes, the service removes its window and releases
the display and LVGL heap. The process stays alive, waiting for another client;
it does not leave an empty fullscreen window covering the OS desktop.
A later session creates a fresh display/window.

This supports nested navigation, such as opening Dart over Panel and returning
to Panel afterward, without launching another LVGL runtime.

## IPC and scene model

The protocol provides three UI entry points: a demo, the dedicated Dart view,
and general scenes. Panel uses the scene model and its HATi-specific redraw
policy.

After opening a scene, Panel queries its actual dimensions through `SceneSize`
(operation 30). Its four-byte reply contains positive `(width << 16) | height`,
or a negative error; only an open scene may query it. Existing requests and
replies are unchanged. Panel uses that size for its loading screen, tile grid,
popups, previews, and touch hit testing instead of retaining the native OS
splash window's dimensions. This matters when the OS remains 640 x 400 while
the native LVGL display is 1280 x 800.

Scene requests can create or update:

- Labels, clipped text boxes, buttons, and rounded rectangles.
- Batches of solid rectangles, preserving drawing order.
- RGB565 images, transferred in ordered chunks and committed explicitly.
- Retained arcs and sliders with in-place numeric previews.
- Replaceable groups and staged frames.

The scene limits are 36 groups, 35 image slots, and 128 rectangles per batch,
subject to memory availability. Images and frames must be completely staged
before they are presented. Aborting a staged update preserves the committed
content and releases only the staged resources.

Group replacement returns busy while touch is held, avoiding deletion of
controls underneath an active gesture. In-place label and value-control
updates can change an existing drag preview without rebuilding its controls.
Invalid, missing, or ambiguous targets are reported before visual mutation.

The kernel permits one published IPC endpoint per process. Standalone clients
can use `SharedLvgl`; apps already publishing an endpoint must multiplex LVGL
replies and events through that endpoint. HATi's `DocumentTransport` and
`LvglScene` implement this integration.

## Input and event delivery

The service receives pointer input from the OS and feeds it to LVGL on its
event loop. Enabled controls show a local press highlight; ordinary click
actions occur on release.

Clients receive click and close events. They can additionally subscribe to
touch-release notifications or coordinate events:

- Pointer phases are Press, Move, and Release.
- Coordinates are relative to the service window's content area.
- Only the active subscribed screen receives the pointer stream.
- Hover and unchanged stationary samples are omitted.
- A held gesture is not transferred to another screen or a new subscription.
- Pointer release precedes the click generated by that release; the legacy
  touch notification follows the click.

Requests and events use bounded queues. If client event delivery fails, the
service logs the failure and closes that session rather than silently losing
an event such as pointer release.

## Rendering and framebuffer handoff

The default `strip-renderer` feature uses a small partial LVGL draw buffer.
LVGL renders damaged regions locally and the adapter copies RGB565 strips
into the kernel-owned window framebuffer. The service does not allocate an
additional window-sized LVGL backbuffer.

Building with `--no-default-features` selects the direct-blend comparison
path. It blends supported operations directly into the window framebuffer
when RGB565 capability version 3 is available, falling back to strips on older
firmware. The renderer choice applies to the whole service, including nested
sessions; it does not enlarge the draw buffer or LVGL pool.

Each default/comparison render pass follows this sequence:

1. Begin the window redraw transaction with `redraw(1)`.
2. Run `lv_timer_handler()`, including any damaged-area rendering and flushes.
3. Call `lv_display_flush_ready()` on the last flush area of a nonempty refresh.
4. End the transaction with `redraw(0)`.
5. Let OS composition and firmware perform display submission and scanout.

`lv_display_flush_ready()` completes LVGL's flush work. It does **not** swap
the physical LCD framebuffers or mean the update is already visible on the
panel. Unchanged refreshes flush no pixels.

The window redraw transaction normally holds composition until rendering
finishes, but a timeout can expose an incomplete update. This is distinct from
the physical framebuffer handoff and its completion deadline.

The default strip renderer uses normal desktop composition. The separate legacy
LCD-X native-resolution strip compositor and its dependent experiments have
been removed; they are not required for either supported LVGL mode.

<a id="physical-full-mode-opt-in"></a>
### Physical native mode (opt-in)

Set `LVGL_NATIVE_DIRECT=1` when building both the firmware and service.
This selects capability 22, version 1, instead of a window pixel buffer.
The service fails explicitly before exclusive entry when the capability or
geometry is incompatible; it does not silently fall back to strips.

The kernel leases one non-scanning, non-queued, unpinned RGB565 framebuffer
to the service PID. LVGL renders the 1280 x 800 landscape scene directly into
the physical 800 x 1280 storage. With exactly two framebuffers, it redraws the
current damage and the previous frame's damage into the retired buffer; a
bounded damage journal marks the full screen for the next buffer on overflow. The
initial damage is full-screen, and other framebuffer counts use FULL mode.
It never writes the scanning buffer. A local rotation-aware blend backend
handles both landscape orientations without a full-frame rotation destination.
It reuses the pinned RGB565 software blending, including masks and
RGB565/XRGB8888 images. The framebuffer count, 256 KiB LVGL pool, and
512/64 KiB service heap/stack reservations are unchanged.
Masked color fills use LVGL's RGB565 mixing directly on the rotated
framebuffer, avoiding a separate blend-function call for every pixel.

Every native flush is acknowledged. The last flush synchronously publishes
CPU writes, submits the leased address, and waits for two subsequent display
callbacks before calling `lv_display_flush_ready()`. Thus this mode's final
acknowledgment follows conservative scanout confirmation, unlike the default
strip renderer. The 250 ms confirmation deadline starts after submission,
not around the entire LVGL render.

Before another render, LVGL is rebound while idle to a safe lease. Temporary
snapshot contention retries acquisition for up to two seconds without consuming
input events; a timeout is reported explicitly. A no-change refresh cancels
its unused lease. The adapter never frees kernel framebuffer storage.

The OS suspends pixel composition but retains a metadata-only service window.
Physical touch is mapped through the negotiated orientation, while nested
session behavior and client IPC remain unchanged. Leaving resumes a full OS
redraw. Home/overlays stop the writer before reclaiming storage; process cleanup
waits for verified task termination. Ambiguous driver failures quarantine
ownership and require restart rather than exposing partial pixels.

Native logs include `cache_us`, `submit_us`, and `confirmed_us`. The service
reports `draw_us=unmeasured` in native mode to avoid a clock read around every
blend operation; `timer_us` still measures the complete LVGL pass. The service
also saves its first 32 successful rendered-frame samples in
`native-timings.csv` in its application data directory, writing after samples
1, 8, 16, 24, and 32. Columns are timer time excluding flush callbacks,
acquisition, cache writeback, submission, confirmation, and total render time,
in microseconds. Diagnostic file I/O is outside the measured render interval.
These startup samples can mix full and partial frames and are not
input-to-visible latency or a matched baseline. Incremental score entry was
tested on device `.73` and the user confirmed its responsiveness was
acceptable. The legacy display experiments have been retired separately.

## Timing and responsiveness

With partial-redraw capability version 2, the active screen temporarily selects
a window redraw timeout:

| Screen | Requested redraw timeout |
| --- | --- |
| HATi Panel | 500 ms |
| HATi Dart | 60 seconds |
| Other scenes | Normal 400 ms default |

The service restores the normal timeout after each render pass. Older firmware
logs the unsupported extension and retains its default. The compositor's own
waiting limit can leave less time than the requested hold; the firmware's
250 ms framebuffer handoff deadline is another, separate limit.

Rendering is synchronous: a long LVGL pass delays IPC processing inside the
service. Panel therefore allows up to 60 seconds for a scene exchange while
continuing to dispatch UI events and peer failures in its client-side wait.
This request deadline is not a render-time target or a guarantee of atomic
presentation.

`LVGL timing:` diagnostics distinguish timer execution, flush/draw work,
pixel counts, redraw-begin time, and presentation submission. In strip mode,
software rendering is included in `timer_us` but not in `draw_us`; compare
total timer time rather than draw time alone. `present_us` measures submission,
not completed LCD presentation.

The LCD-X Dart comparison reduced the first two full-render mean timer times
from approximately 1,436 ms to 464 ms, with matching sampled allocations.
This motivated the strip default; it does not establish input-to-visible
latency or equivalent performance for every client. See the
[rendering plan and measurements](development/LVGL-Renderoptimized.md).

## Memory and fonts

| Resource | Current configuration or limit |
| --- | --- |
| LVGL allocation pool | 256 KiB, allocated from the service's native heap |
| Default RGB565 draw buffer | 16 rows; 40 KiB at 1280 pixels wide |
| Maximum requested buffer | 32 rows, also constrained by the 64 KiB flush limit |
| Native IPC payload | 2048 bytes; image requests reserve part for their headers |
| Default service heap/main stack | 512 KiB / 64 KiB without memory metadata overrides |
| Native loaded image limit | 384 KiB |

LVGL objects and client screens share the LVGL pool. The service rejects new
sessions without sufficient headroom rather than evicting an existing session.
Staged and displayed images can coexist, so atomic group/frame replacement
needs additional memory even though the partial draw buffer is small.

Window pixels are kernel-owned allocations, separate from the LVGL pool and
the service's executable. The LCD-X program pool is another firmware-level
allocation budget; increasing it does not increase `LV_MEM_SIZE`.

Built-in LVGL fonts are compiled into the service. HATi scene fonts can load
`inter-14.hbf`, `inter-20.hbf`, `inter-28.hbf`, and
`material-symbols-32.hbf` through the native font interface. They require
font-metrics capability version 2 and are installed separately in `/sys/fonts`.
The kernel shares bitmap payloads through its bounded font cache; missing
fonts or glyphs are reported explicitly.

## Build, install, and compatibility

The firmware must support native EApps, RGB565 capability version 1, and
Process capability version 2. HATi font scenes and extended redraw holds need
their additional versions described above. Clients and service must agree on
the supported scene protocol; older services reject newer requests.

From the repository root, initialize the pinned LVGL source and build:

```powershell
git submodule update --init -- esp32\apps\third_party\lvgl
.\esp32\apps\rust\build.ps1 -Lvgl
cargo run --manifest-path esp32\kern\Cargo.toml --example check_app -- esp32\target\native-rust-apps\lvgl-service.eapp
```

The build requires CMake, Ninja, and the RISC-V C compiler in addition to Rust.
It produces a packaged service and its demo/client outputs without deploying
anything. Host ELF validation does not execute the RISC-V service.
For isolated strip/direct comparison builds, use the
[shared-service build instructions](../esp32/apps/README.md#shared-lvgl-service).

For the physical FULL implementation:

```powershell
$env:LVGL_NATIVE_DIRECT = '1'
.\esp32\firmware\bauen_flashen.ps1 -Board waveshare-lcd-x -ChipRevision rev1_3 -Nur esp32os -NurBauen -HatiPreview -HatiLayout12M -NativeApps -HatiEapps -HatiEappHttps -HatiEappWebSocket -HatiEappStreamHttp -FixedFramebuffers
.\esp32\apps\rust\build.ps1 -Lvgl
cargo run --manifest-path esp32\kern\Cargo.toml --example check_app -- esp32\target\native-rust-apps\lvgl-service.eapp
```

Leave the old native/direct/bufferless flags and wrapper options unset.
Use `-ChipRevision rev3_x` for revision 3.x builds. Building does not deploy.
Install the paired, validated firmware and packaged service together, retaining
known-good recovery copies; replacing only the service on older firmware fails
capability discovery. Only `lvgl-service.eapp` may enter exclusive ownership;
ordinary clients continue to use IPC. The Rust SDK's scoped `Scanout` and
`ScanoutFrame` guards expose the same service-only lease contract, with
`present()` returning cache/submission/confirmation metrics.

Install the packaged service at `/sys/apps/lvgl-service.eapp`
(FTP `/apps/lvgl-service.eapp`) and install the matching clients. Fonts are
separate assets. The clients normally start the service on demand.

Replacing the file does not update a resident service. Close all clients and
restart the service, or reboot after replacing shared-service binaries.
Simply reopening Panel can otherwise reconnect to the old process.
Install the updated Panel and service together: Panel requires `SceneSize`
support and reports an error instead of guessing dimensions on an older service.
The standalone C LVGL example is a statically linked reference adapter, not
another client of this shared service.

## Further reading

- [HATi application architecture](HATi.md)
- [Native EApps and their lifecycle](EApps.md)
- [Complete LVGL service and protocol guide](../esp32/apps/README.md#shared-lvgl-service)
- [Firmware display profiles](../esp32/firmware/README.md)
- [Rendering optimization plan](development/LVGL-Renderoptimized.md)
- [Direct physical LCD framebuffer implementation plan](development/LVGL-Direct-Framebuffer.md)
