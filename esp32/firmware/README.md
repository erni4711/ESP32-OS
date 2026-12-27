# firmware

ESP-IDF firmware for the boards below: display (MIPI-DSI, tiles through the 2D-DMA), touch, audio, Wi-Fi through the ESP32-C6 (`esp_hosted`), microSD, flash file systems, OTA slots and the hardware JPEG decoder. It hosts the ESP32-OS kernel (`../kern`) and desktop (`../desktop`); Doom and Quake are built as separate images (`doomapp`, `quakeapp`). This is its own Cargo workspace with a pinned toolchain (`rust-toolchain.toml`).

When Wi-Fi is connected, `http://<device-ip>/screenshot` (also
`/screenshot.png`) returns the current ESP32-OS screen as a PNG. **This
endpoint is always enabled, unencrypted, and unauthenticated**: anyone who can
reach the device can view sensitive screen contents. Use only on a trusted
network; it is independent of the FTP and HATi admin access settings.
If a full RGB565 snapshot does not fit, capture falls back to a bounded
512 KiB lossless run buffer in 32 KiB blocks and one 16-row strip. Screen updates pause while
that consistent frame is captured; PNG encoding and network transfer happen
afterward. The fallback retains the normal system and encoder reserves and
returns HTTP 503 if memory is insufficient or the image exceeds the run buffer.
It is not a guarantee that every complex image can be captured in low memory.

### LCD-X framebuffer copy measurement

For a measurement-only build, set `ESP32OS_FRAME_COPY_BENCH=1` alongside the
existing build flags and use `-Board waveshare-lcd-x -Nur esp32os -NurBauen`.
Keep the normal renderer, native/direct settings and flash layout unchanged.
This option rejects release and single-framebuffer builds.

Before any framebuffer is acquired, it benchmarks copies from the initial
scanout buffer into the inactive DMA buffer. LCD scanout continues; no other
CPU framebuffer users have been given access yet. Every destination is first
filled with a different sentinel, then copied and compared byte-for-byte.
It compares CPU `memcpy`, PPA SRM (no rotation/scaling), public AXI-GDMA
async memcpy with 128-byte bursts, and the pinned IDF framebuffer-copy DMA2D
implementation. The latter is isolated behind a C adapter because its IDF
header is private. Each method first passes an untimed,
nonuniform 16-by-16 RGB565 tile test, including untouched-tail checks.
Two warmups precede 32 timed full-frame samples per method.
The read-only, unauthenticated
`http://<device-ip>/framebuffer-copy-benchmark` endpoint returns JSON with
copy, cache synchronization and combined min/median/max microseconds, raw samples,
frame size and MMU page offsets. HTTP 503 means pending; HTTP 500 means failed.
Schema v2 stores results in `methods`. CPU synchronization writes back the
destination; DMA synchronization invalidates it. DMA copy timings include
driver submission, driver-managed cache preparation and completion waiting
(1-ms sleep polling), not just bus transfer time. Driver installation/removal,
sentinel preparation and byte verification are excluded. DMA completion has
a two-second deadline; expiry restarts before any rendering buffer is published.

These are startup measurements with LCD DMA active, not a loaded-application
latency guarantee. Combined timings exclude VSync waiting and lock contention.
No renderer, page mappings or swap logic are changed. Remove the environment
variable and rebuild to disable both the measurement and its endpoint.

#### Measured copy/cache timings

LCD-X startup measurement on 2026-12-24, device `.26`: physical 800-by-1280
RGB565, **2,048,000 bytes per copy**, 200-MHz HEX PSRAM, 256-KiB L2 cache
with 128-byte cache lines, SMP. LCD DMA continued scanning throughout.
Each method passed two warmups, 32 measured copies and a nonuniform
RGB565 tile/untouched-tail test: 136 full-frame copies verified byte-for-byte.

All entries below are **minimum / median / maximum in milliseconds**:

| Method | Copy/completion | Post-copy cache synchronization | Copy + cache, ready for CPU |
| --- | --- | --- | --- |
| CPU `memcpy` | 33.131 / 33.474 / 34.365 | 0.281 / 0.438 / 0.526 | 33.572 / 33.917 / 34.802 |
| PPA SRM | 53.092 / 54.210 / 54.488 | 0.009 / 0.010 / 0.011 | 53.102 / 54.220 / 54.497 |
| AXI-GDMA | 18.153 / 19.874 / 20.415 | 0.009 / 0.010 / 0.011 | 18.163 / 19.885 / 20.424 |
| DMA2D framebuffer copy | 17.048 / 18.199 / 18.732 | 0.009 / 0.010 / 0.010 | 17.058 / 18.209 / 18.742 |

- **CPU `memcpy`:** the CPU copies through its cache, then writes dirty
  destination lines back to PSRAM so LCD DMA can see the new pixels (C2M).
- **PPA SRM:** the scale/rotate/mirror engine performs an unscaled, unrotated
  RGB565 transfer. Its general image-processing path was slower than CPU copy.
- **AXI-GDMA:** the public asynchronous memory-copy driver transfers the
  bytes using linked DMA descriptors and 128-byte bursts, leaving the CPU free.
- **DMA2D framebuffer copy:** a framebuffer-specific, two-dimensional DMA
  transfer without PPA processing. It uses the pinned IDF LCD copy implementation
  behind the C adapter and is selected for backbuffer seeding.

For DMA methods, the copy column includes source writeback, destination
pre-invalidation, submission and completion waiting. The cache column is only
the final destination invalidation for CPU reads (M2C); **it is not the total
DMA cache-maintenance cost**. These measurements used 1-ms completion polling.
The renderer instead uses a completion semaphore; its complete swap latency
has not been measured. Combined statistics are calculated per sample, so
independently reported medians need not add exactly.

DMA2D reduced median copy-plus-cache time by **46.3% (1.86x throughput)**.
These numbers exclude VSync, lock contention, driver installation/removal,
sentinel preparation and verification. They are a startup baseline, not a
worst-case loaded-application or complete atomic-handoff latency guarantee.

#### On-demand timing EApp

Matching native/direct LCD-X builds expose the optional framebuffer benchmark
capability without `ESP32OS_FRAME_COPY_BENCH`, independently of the renderer.
The normal strip-based profile supports it; do not enable
`ESP32OS_ATOMIC_FRAMEBUFFERS` just to run measurements. The
[`fb-timings.eapp`](../apps/README.md#framebuffer-timing-eapp) app calculates fresh
measurements using the same four engines, warmup/sample counts, verification
and polling-based timing method, but uses two private full-frame-sized PSRAM
scratch buffers, not the displayed buffers. Results therefore need not match
the startup baseline above. Driver setup and buffer allocation are excluded.
The framebuffer exclusion covers driver setup, measurement and cleanup,
pauses drawing and prevents simultaneous renderer DMA2D submission for each
method; LCD scanout stays active. Allocation/copy
failures are shown explicitly. About 6 MiB free PSRAM is needed on LCD-X.
The app and this firmware must be built and installed separately; building
does not deploy either. Hardware timeout handling remains fail-safe restart.

Fresh measurements were verified on `.26` on 2026-12-24 with the strip-based
renderer and the timing EApp. Each method verified 34 full copies (2 warmups
and 32 measured samples), using two private 2,048,000-byte buffers:

| Method | Median copy/completion (ms) | Median post-copy cache (ms) | Median copy + cache (ms) |
| --- | ---: | ---: | ---: |
| CPU memcpy | 33.596 | 0.434 | 34.015 |
| PPA SRM | 54.487 | 0.009 | 54.498 |
| AXI-GDMA | 19.199 | 0.010 | 19.209 |
| DMA2D | 17.706 | 0.009 | 17.716 |

On the LCD-X ESP32-P4 **rev3.2** board `.73`, the timing EApp reported the
following runtime scratch-buffer measurements on 2026-12-24. Each successful
method verified 34 full 2,048,000-byte copies, including two warmups and
32 measured samples. Values are **minimum / median / maximum in milliseconds**:

| Method | Copy/completion | Post-copy cache | Copy + cache |
| --- | --- | --- | --- |
| CPU memcpy | 26.488 / 26.862 / 27.516 | 0.326 / 0.337 / 0.401 | 26.820 / 27.192 / 27.879 |
| PPA SRM | 22.165 / 22.386 / 23.468 | 0.007 / 0.008 / 0.009 | 22.172 / 22.394 / 23.476 |
| AXI-GDMA | 14.718 / 16.473 / 16.796 | 0.007 / 0.008 / 0.009 | 14.726 / 16.482 / 16.804 |
| DMA2D | 13.336 / 14.276 / 14.546 | 0.007 / 0.008 / 0.010 | 13.344 / 14.284 / 14.554 |

These are runtime scratch-buffer measurements, not the startup baseline.
Combined medians are calculated from combined samples, not by adding medians.
PPA was unscaled and unrotated; these results do not measure landscape-to-portrait
rotation, VSync or complete presentation latency.

The serial memory monitor also logs `PSRAM-MAP` in bytes every 30 seconds.
For LCD-X diagnostic builds, `ESP32OS_PSRAM_ADDRESSES=1` additionally logs
framebuffer virtual addresses, registered PSRAM heap ranges and their MMU
physical offsets. These independently sampled ranges may change while running.
It reports physical and heap sizes, the shared pool, display and PSRAM window
pixel payloads, native executable image payloads, and an estimated remaining
heap allocation. Samples are taken independently, so the estimate can be
unavailable or change during concurrent allocations. It includes allocator
overhead and unclassified allocations; when the pool is absent it also includes
program allocations made directly from the heap. `nonheap` is physical PSRAM
outside registered PSRAM heaps, not a measurement of firmware code alone.
Mapped XIP segment sizes and external BSS are reported separately and may
overlap the heap or `nonheap` due to alignment and mapping; do not add them to
the other figures. No per-task heap tracking is enabled by this report.

### Experimental fixed LCD-X framebuffers

`-FixedFramebuffers` is a build-only experiment for LCD-X rev1.3 and rev3.x with
32 MiB PSRAM. It reserves physical offsets `0x01C00000–0x02000000` before
heap registration and maps them to `0x4BC00000–0x4C000000`. Two 2 MiB slots
each hold a 2,048,000-byte framebuffer; the remaining 48 KiB per slot is
reserved padding. XIP remains at the beginning of PSRAM.
On the rev1.3 LCD-X, the MMU mappings, heap boundary, screenshot and physical
display have been checked with this experimental layout.
The rev3.x build uses the same PSRAM address window and retains the runtime
layout checks; its fixed-framebuffer display operation still needs hardware
verification.
This is a static boot-time mapping, not a runtime swap of fixed scanout/drawing
addresses. Such a swap would also need synchronized cache/MMU updates on both
cores and coordinated LCD DMA ownership. Ordinary heap framebuffer pages must
not be remapped: they are not isolated, page-aligned slots.

The option prepares isolated ESP-IDF 5.5.5 component overrides in
the profile's `C:\e<hash>\fixed` directory, refusing to overwrite differing
existing files. It aborts on an
unexpected PSRAM layout and does not automatically flash a device. For the
HATi configuration used on the test device:

```powershell
$env:ESP32OS_NATIVE_LCD_X = '1'
$env:ESP32OS_DIRECT_LCD_X = '1'
.\esp32\firmware\bauen_flashen.ps1 -Board waveshare-lcd-x -ChipRevision rev1_3 -Nur esp32os -HatiPreview -HatiLayout12M -NativeApps -HatiEapps -HatiEappHttps -HatiEappWebSocket -HatiEappStreamHttp -FixedFramebuffers -NurBauen
```

Use `-ChipRevision rev3_x` for LCD-X rev3.2. Both profiles remain build-only.
LCD-X builds use the current checkout directly, leaving `O:` untouched.
A short, checkout/profile-keyed `C:\e<hash>` directory isolates firmware output,
the IDF project and overrides,
and generated NetSurf metadata. Prepared upstream NetSurf sources are copied
from `NETSURF_QUELLEN` (default `C:\ns\3.11`); the shared originals are not modified.
Initialize missing upstream sources with
`python esp32\netsurf\werkzeuge\quellen_holen.py` before building.
Checkout paths containing `%` or apostrophes still require `O:` to map to that
checkout, as with the other boards.

In this build, `display_pixels` is outside the registered heap and is not
subtracted from `heap_other_est`; `nonheap` includes the 4 MiB reservation.

### Experimental HATi single-framebuffer drawing

Add `-HatiSingleFramebuffer` to the build command above and install a matching
HATi Panel app. This profile allocates only one framebuffer, reserving physical
offsets `0x01E00000–0x02000000` and mapping them to `0x4BC00000–0x4BE00000`.
It returns the other 2 MiB slot to the contiguous PSRAM heap, whose upper
boundary becomes `0x49E00000`. The remaining slot holds 2,048,000 pixel bytes
plus 48 KiB padding. Overrides are isolated in `C:\p4fx1c`, and build output
uses the `1f` suffix to avoid reusing the earlier two-allocation experiment.
Only the displayed framebuffer is used for scanout updates. HATi Panel draws into that
framebuffer when unobscured, while retaining its normal window backing store.
Overlapping windows and the touchpad cursor use the compositor instead. Other
applications always use the compositor. The experiment may tear and is not
enabled in normal builds; rebuild without this option to revert.

## Boards

| | Waveshare ESP32-P4-WIFI6-Touch-LCD-5 (default) | Guition JC4880P443C_I_W (`--features guition`) |
|---|---|---|
| Panel | HX8394, 720×1280, 66.1 Hz; drawn natively (scale 2) | ST7701, 480×800, 60.5 Hz; drawn natively (scale 1.25) |
| Console | UART (“USB TO UART”) | USB Serial/JTAG |
| Flash | 32 MB, `partitions.csv` | 16 MB, `partitions_guition.csv`: two OS slots of 5.8 MB, 768 KB `daten` |
| Updates over Wi-Fi | from GitHub releases | from GitHub releases (files starting with `guition-`); `ESP32OS_UPDATE_REPO` selects your own repository for either board |

Board differences live in `src/board/` and `src/serial/`. The Guition build also needs `sdkconfig.defaults.guition`; a mismatch with the Cargo feature is a compile error.

**Waveshare ESP32-P4-WIFI6-Touch-LCD-10.1** (experimental, contributed by erni4711): JD9365 panel, 800×1280, 32 MB flash. erni4711 runs it on boards with chip revision 1.3 and 3.2 and reports that picture, touch, sound, battery level and the SHT3x sensor work; the maintainer has no such board. Chips with revision v3.x need their own build (`-ChipRevision rev3_x`). The desktop is drawn natively at scale 2 and fills all 1280×800 pixels (not checked on a board yet). It builds only with `bauen_flashen.ps1 -Board waveshare-lcd-x` (Cargo feature `waveshare-lcd-x`, `sdkconfig.defaults.lcd-x`, `extra_components_lcd_x.toml`) into its own folder and uses Waveshare's board package for the display. The battery level is estimated from the voltage at GPIO 20 (divider 200 kΩ / 100 kΩ); a plausible value does not prove that a battery is connected. There are no release files, and updates over Wi-Fi are off. Never flash the images of another board. A printable stand is in [`../gehaeuse/lcd-x-stand`](../gehaeuse/lcd-x-stand).

**Room sensor (optional, all boards):** an SHT3x (SHT30/31/35 module) on the I²C pins (GPIO 7 SDA, GPIO 8 SCL, 3.3 V, address 0x44) shows the temperature and humidity of the room in Weather. It is looked for once at start-up; without it nothing runs. Contributed by erni4711.

Build and flash on macOS or Linux (the first two boards; needs rustup, `cargo install ldproxy espflash --locked`, LLVM, perl and Python 3 with Pillow):

```sh
./build_flash.sh --board guition                                # build all images
./build_flash.sh --board guition --port /dev/cu.usbmodem101     # build and flash
```

Release files for the web flasher (`docs/flasher/`, which lets users pick their board):

* **Both boards (Windows):** `release_paket.ps1 -Version <version>` writes `manifest.json`, the images and `SHA256SUMS` for the Waveshare and the same set with a `guition-` prefix for the Guition to `release\v<version>\`.
* **Guition only (macOS or Linux):** `./build_flash.sh --board guition --release <version>` writes the `guition-` set to `release/guition/v<version>/`.

`<version>` must match `VERSION` in `../desktop/src/shell.rs`. Both scripts stop if an image does not fit its slot, and publish nothing.

Upload either or both sets to the same GitHub release, then run `gh workflow run flasher.yml --ref main`. The page disables a board whose manifest is missing.

Build and flash on Windows (PowerShell; without `-Board` for the Waveshare 5-inch board). The requirements are in the [main README](../../README.md#windows-both-boards); the first build fetches the browser sources by itself:

```powershell
powershell -File esp32\firmware\bauen_flashen.ps1 -NurBauen              # build all images
powershell -File esp32\firmware\bauen_flashen.ps1 -Nur esp32os -Port COM3 # build and flash the OS only
powershell -File esp32\firmware\bauen_flashen.ps1 -Board waveshare-lcd-x -Nur esp32os -NurBauen # experimental 10.1-inch OS
powershell -File esp32\firmware\bauen_flashen.ps1 -Board waveshare-lcd-x -ChipRevision rev3_x -Nur esp32os -NurBauen # LCD-X with chip revision v3.x
powershell -File esp32\firmware\release_paket.ps1 -Version <version>     # release package into release\
```

The experimental LCD-X 10.1-inch build uses the Waveshare BSP and JD9365
800×1280 panel, with its own build directory. Desktop display and touch have
been checked on one board; other functionality remains unverified. Default
OTA and app-store downloads are disabled. The normal release images and
previously installed images for other boards must not be used on it.
The default chip profile is v1.x. Select `-ChipRevision rev3_x` for an
LCD-X with a v3.x chip; this uses a separate build directory and does not
change the default profile.
LCD-X uses two RGB565 scanout framebuffers (4,096,000 bytes at 800 by 1280),
saving 2,048,000 bytes compared with three buffers. Other boards retain three.
LCD-X reserves a fixed 10 MiB program pool when the existing system-memory
reserve permits it. Further program allocations use the existing system-heap
fallback, retaining its 2 MiB safety reserve. Other boards keep their existing
pool sizing. Compared with the previous 6 MiB pool, this moves 4 MiB of PSRAM
from the system heap into the program pool. If the largest free PSRAM block
cannot accommodate the 10 MiB pool plus the existing reserves, startup logs
a warning and continues without a pool. Native EApps using NativeGlobalHeap, when
enabled, still allocate outside it.
Native EApps can select private heap/main-stack reservations through optional
package metadata; legacy packages keep 512/64 KiB. See the
[EApp memory format and profiles](../apps/README.md#per-eapp-memory-reservations).
Task Manager shows selected-app details; memory-watch logs report arena
used/reserved/peak, nominal requests, summed thread stack high-water usage,
executable storage, native image buffers, window backing stores and emergency
spill bytes by app name/PID. Only diagnostic listings scan thread stacks.
Attributed RAM excludes shared/untracked kernel, C and networking allocations
and allocator overhead; stacks are already included in arena usage.
Its onboard 200 kΩ / 100 kΩ divider connects the battery to GPIO20. Battery
level is estimated from voltage, not measured by a fuel gauge; verify the
reading against a multimeter. A plausible voltage alone does not prove that a
battery is connected.

For the native-resolution LCD-X desktop with the working strip-based renderer,
set both build-time variables before the LCD-X build:

```powershell
$env:ESP32OS_NATIVE_LCD_X = '1'
$env:ESP32OS_DIRECT_LCD_X = '1'
.\esp32\firmware\bauen_flashen.ps1 -Board waveshare-lcd-x -Nur esp32os -NurBauen
```

For experimental atomic two-framebuffer drawing, additionally set
`ESP32OS_ATOMIC_FRAMEBUFFERS=1`. This is not needed for the timing EApp.

The retained-window strip profile first composes a complete landscape image
in 8-row strips, rotating them into the inactive portrait LCD buffer.
Presentation selects that registered buffer, waits for two frame-complete
callbacks to confirm scanout, then uses DMA2D to copy the new front into the
retired front buffer. The world mutex excludes rendering and benchmark
submission across submission, confirmation and seeding; interrupts stay enabled.
Only after DMA completion and destination-cache invalidation can the seeded
backbuffer be acquired again.

Fern remote control reads the confirmed scanout in 16-row landscape strips.
At 1280 × 800 its reusable RGB565 strip and worst-case encoded fragment
reserve about 100 KiB together, rather than full-screen snapshot, encoding
and previous-image buffers. Per-strip revisions send only regions redrawn
since the client's last update. A capture holds scanout access only while
copying a strip, never while writing to the network. The existing browser
receives one fragmented WebSocket message per update and acknowledges it
before the next one. If the screen changes during an update, its strips can
come from different displayed frames; subsequent updates reconcile them.
Other display modes use bounded strip composition or their existing direct
snapshot source.

Subsequent frames compose and rotate only strips intersecting dirty rectangles.
Before checking for dirty regions, the strip compositor advances window
appearance, closing and highlight animations, just like the standard renderer.
Without this tick, a completed Glass window can remain invisible until another
interaction changes the animation state. The host regression is
`cargo test --manifest-path esp32\kern\Cargo.toml --test native_strip_redraw`.
Unchanged areas survive through the DMA2D seed; moving the cursor invalidates
both its old and new areas. Initial frames and full invalidations still compose
the whole image. Retained window pixels remain allocated: this does not enable
the separate direct-drawing experiment below. A submission, VSync-confirmation
or DMA-copy failure restarts before any potentially active buffer is reused.

Both physical LCD buffers are 800 x 1280 portrait RGB565; the logical UI is
1280 x 800 landscape. The strip rotation still runs on the CPU because the
pinned DMA2D copy interface cannot rotate. Full-frame seeding uses the same
DMA2D engine measured by the timing EApp, but semaphore completion rather than
its 1-ms polling; VSync waiting is additional handoff latency.

**Atomic renderer deployment blocked:** the 2026-12-24 test on `.26` reached
live frame submission and DMA2D copies, but its captured output remained a
uniform dark background. Do not deploy this experimental renderer until that
regression is resolved; passing builds and ownership tests alone do not
validate its output.

The atomic profile draws kernel/window operations directly into the inactive
portrait framebuffer using landscape coordinates. It has exactly two physical
RGB565 framebuffers (4,096,000 pixel bytes total), without per-window backing
stores, a strip compositor or a shared full-screen kernel application buffer.
Application-owned buffers, such as LVGL's completed-frame storage, are separate
and unchanged.

Before presentation, the scoped draw target is withdrawn and existing
screenshot pins must drain. The world and display-metadata mutexes then
exclude CPU framebuffer users across cache writeback, driver submission,
confirmed VSync handoff and DMA2D copying of the new scanout into the old front
buffer. Cursor-underlay restoration removes the copied cursor from the next
draw buffer. Only the initialized buffer can be borrowed for drawing again.
Interrupts remain enabled while waiting/copying. Copy or scanout-completion
failure blocks further framebuffer access and is reported; there is no silent
CPU-copy fallback. Buffer roles use ownership/indices, not runtime MMU remapping.
The separate single-framebuffer experiment and other board profiles are unchanged.

`-BufferlessLcdX` retains the older shared-application-buffer variant on top
of the same atomic two-framebuffer handoff. This build-only switch enables
`ESP32OS_NATIVE_LCD_X`, `ESP32OS_DIRECT_LCD_X` and `ESP32OS_BUFFERLOS_LCD_X`,
and adds a `b` suffix to the output directory so buffered and bufferless
images remain separate. The legacy `ESP32OS_BUFFERLOS_LCD_X` environment
flag is also recognized by the script. Requires the LCD-X OS target,
`-NurBauen`, and no `-Release`.
When feature suffixes would make the build directory name longer than ten
characters, the script shortens only the board/revision prefix to satisfy
ESP-IDF's Windows path limit; the feature suffixes remain intact.

```powershell
.\esp32\firmware\bauen_flashen.ps1 -Board waveshare-lcd-x -Nur esp32os -BufferlessLcdX -NurBauen
```

It replaces per-window pixel allocations with one shared application drawing
buffer and retains two LCD scanout framebuffers. There is no separate
display backbuffer and no 100-ms copy limit. The next drawing framebuffer is
seeded during handoff from the confirmed scanout image, preserving inactive windows and dialogs.
Application drawing is serialized through the shared, row-major pixel buffer;
only changed, visible parts of the drawing window are blitted into the reserved
framebuffer. A window taking ownership seeds its visible pixels from that
framebuffer so inversion and alpha blending keep the existing image. Newly
exposed background windows may use the same application buffer for redraw.
Kernel decorations and the cursor compose into the reserved framebuffer.
Neither scanning, queued nor screenshot-pinned framebuffers are modified.
At 800 by 1280 RGB565, scanout storage is 4,096,000 bytes and the one application
pixel buffer is 2,048,000 bytes, totaling 6,144,000 bytes. The latter is reported
in `window_pixels`, counted once regardless of window count. Other renderer
configurations are unchanged. This remains an experimental renderer.
Apps need to redraw their complete visible contents on a redraw event; older
apps are best-effort and may leave artifacts. Without this flag, the
native/direct profile draws straight into the inactive framebuffer instead.

For temporary bufferless display diagnostics, set
`$env:ESP32OS_BUFFERLOS_TRACE = '1'` before the same `-BufferlessLcdX` build.
Every ten seconds, `[DEBUG-cyan]` reports frame counts and maximum acquire,
redraw, present, scanout-seeding copy (`seed_copy_max_us`), cache-flush, driver-submission and
frame-completion-gap times in microseconds. `handoff_gaps` and
`handoff_gap_min_us/avg_us/max_us` measure intervals between successful software
framebuffer handoffs, including idle time between submissions. These are not
physical LCD scanout-switch timestamps. The previous handoff timestamp survives
each ten-second reporting boundary; zero gaps means no interval was sampled.
It adds no pixel buffers and does not change buffer ownership.
Remove the environment variable and rebuild to disable this instrumentation.

HATi now runs only as separately installed native apps. The old built-in
**HATi panel preview**, its launcher/autostart, dedicated HA workers and
firmware-owned admin server have been removed. The historical `-HatiPreview`
switch still enables shared HATi configuration and HTTPS support; it does not
provide an application by itself. Use `-HatiEapps` for native-app storage,
launching and autostart, and the explicit transport switches as needed.
Add `-HatiEappsNoAutostart` to keep EApps manually launchable while disabling
boot autostart regardless of the stored setting; the Autostart setting is
unavailable in that build and its persisted value is left unchanged.

```powershell
$env:ESP32OS_NATIVE_LCD_X = '1'
$env:ESP32OS_DIRECT_LCD_X = '1'
.\esp32\firmware\bauen_flashen.ps1 -Board waveshare-lcd-x -Nur esp32os -HatiPreview -HatiLayout12M -NativeApps -HatiEapps -HatiEappsNoAutostart -HatiEappHttps -HatiEappWebSocket -HatiEappStreamHttp -NurBauen
```

Install HATi Services and Desktop separately; Web Admin also requires the
HATi Admin app. Missing apps and startup failures are reported rather than
falling back to the removed built-in application. Existing grids, folders,
HA settings, admin PIN, certificates and autostart settings are retained.
See the [native HATi app documentation](../apps/README.md#experimental-hati-document-and-settings-service)
for supported tiles, installation and remaining limitations.

The kernel drawing/font interfaces, shared document and authentication logic,
HTTPS identity management and native HTTPS/WebSocket transports remain.
HATi Admin serves `https://<device-ip>/admin` on port 443 while its app is
running with the HTTPS transport enabled. The clean-room
browser page provides settings for the Home Assistant HTTP or HTTPS
base URL and long-lived token through `GET`/`PUT /admin/settings`; the saved
token is never returned, blank leaves it unchanged, and an explicit action
clears the configuration. HTTPS is recommended. Entering an `http://` URL
explicitly enables unencrypted REST and WebSocket traffic: the token, states
and commands can be observed or modified by anyone with network access. The
panel and browser ask for confirmation; use HTTP only on a trusted network.
Authenticated requests do not follow redirects. HTTPS connections retain
certificate and hostname verification and never fall back to HTTP.

For a private Home Assistant CA, install its **public CA certificate** in PEM
format as `/sys/hati/ha-ca.pem` (FTP: `/hati/ha-ca.pem`, at most 8192 bytes).
HTTPS WebSocket and authenticated state requests then trust that CA instead
of the built-in public CA bundle. Without the file HTTPS uses the public bundle.
Certificate chain and hostname verification remain enabled; the configured
HTTPS host must match the server certificate. An unreadable or invalid file
causes an error, not a fallback. The Home Assistant server must actually provide
HTTPS when using the CA. Never copy the CA private
key to the panel. Anonymous FTP can replace the CA file while enabled, allowing
an attacker to impersonate Home Assistant and steal its token; enable FTP
only on a trusted network and disable it after provisioning.

The admin page separates Tiles, Folders and Home Assistant into tabs. Selecting
a named folder loads its grid automatically; unsaved tile edits require
confirmation before switching. Select an existing or empty cell in the 7-by-5
grid to edit it, or drag an existing tile to an unoccupied position. Position
and size can also be edited with the form, including by keyboard. Save buttons
are enabled when their settings change and apply the current form before saving.
The background color picker updates the grid preview immediately; the change
is persisted only when the tile grid is saved.
The grid is schematic: colors follow the stored values and common icons use
local approximations; other icon names are shown as text. Imported HATi colors
with the explicit-color flag appear in the editor but are not yet rendered by
ESP32-OS. Saving unrelated fields preserves those colors.
The tile editor can add and edit empty, sensor, scene, switch/light, climate, folder,
settings, home, clock and text tiles, including their position and size.
Column, row, width and height use compact number fields together in one row.
Selecting an unused grid cell opens fresh Empty-tile settings, including when
an older saved Empty entry occupied that cell. Applying a nonempty type creates
the tile; saving omits all Empty entries while preserving other tiles' positions,
unknown fields and document wrappers.
Select
**Save tiles**; reopen HATi Panel or navigate away and
back to reload a saved grid. Folder tiles select their destination by folder
name and ID, including unnamed folder slots. Clock controls cover time/date formats,
alignment, font sizes, weekday, shadow and battery; text tiles include a size
selector. The preview approximates font sizes, and its automatic clock format uses
24-hour time and DD.MM.YYYY. Weather, media and WLED tiles also expose
their Home Assistant entity ID. Switch tiles offer a **Home Assistant
switch, light or boolean helper** dropdown containing `switch.*`, `light.*`
and `input_boolean.*` entities, with
**Refresh entities** to reload it. This requires updated Gallery-enabled HATi
Services alongside the updated Admin EApp. Discovery uses Services' existing
Home Assistant WebSocket and temporarily holds the Gallery lease; it returns
up to 512 switch/light/boolean-helper entity IDs and their display-only `friendly_name`, without
exposing states or other attributes. Switch/light, climate and camera dropdowns display
friendly names alphabetically, fall back to IDs when names are unavailable, and
disambiguate duplicate names with IDs. Only the entity ID is stored in the tile.
The Home Assistant discovery response remains limited to 1 MiB. Larger lists,
connection failures and unavailable Services are reported explicitly. The
configured entity remains selectable if missing from Home Assistant. Loading
or refreshing the list does not change the tile; select an entity, apply the
tile and save the grid to persist the choice.
Boolean helpers use the existing Switch tile type and live on/off display.
Panel sends `input_boolean.turn_on` or `input_boolean.turn_off`; brightness
and color commands remain restricted to lights. Update Admin, Services and
Panel together to enable helper discovery, selection and control.
Climate tiles likewise offer a **Home Assistant climate entity** dropdown with
**Refresh entities**, limited to 512 `climate.*` entities and using the same
connection, display-name and ID-storage behavior.
Camera tiles offer a **Home Assistant camera**
dropdown populated through the same discovery API as HATi Camera, plus
**Refresh cameras** to reload it. Discovery requires matching HATi Services
built with `experimental-gallery` and configured Home Assistant access; it
temporarily holds the Gallery lease and lists up to 128 camera entity IDs.
Existing configured cameras remain selectable even if Home Assistant does not
return them. Loading or refreshing the list does not change the tile; select a
camera and save the tile grid to persist the choice. Other type-specific
settings remain in advanced JSON. Gallery tiles expose the slideshow interval and three sources: an SD
folder relative to the card root (blank uses `gallery`), a Home Assistant image
entity, or a Home Assistant Media folder ID such as
`media-source://media_source/local/photos`. Select **Home Assistant Media Browser
folder** under **Image Source** to show **Media Browser Folder (includes
subfolders)** and its **Browse…** button. In the HATi Admin EApp, **Browse SD
folders** and **Browse…** navigate from the card root or available
Home Assistant media sources. Select a non-root folder with **Use this folder**,
use **Back** or **Sources** to navigate, or **Close** to cancel. Then apply and
save the tile; manual entry remains available. SD browsing
requires firmware SD Media capability version 2. Media browsing requires an
active Home Assistant connection and HATi Services built with
`experimental-gallery`; this feature is disabled by default. It temporarily
holds the Gallery lease, so another Gallery session can prevent browsing. Close
the browser when finished; abandoned sessions expire after two minutes.
When the lease starts a Home Assistant connection, browsing displays
**Connecting to Home Assistant…** and waits before requesting media sources.
If the connection or folder listing does not finish within the browser's
polling limit (120 attempts, 500 ms between pending responses), it reports a
timeout and releases the lease.
HATi Panel's experimental Gallery tile
preview and fullscreen handoff currently support SD only and require
`/sys/apps/hati-gallery.eapp`; Home Assistant Gallery tile sources cannot yet
be opened from Desktop. Gallery and Services support is experimental and has
not been verified on hardware. Folder metadata can be added or renamed in the
browser, then saved with **Save folders**. A new folder receives the
first unused ID; adding its metadata does not create or erase its tile grid.
Reopen the preview to reload folder names and icons. Other tile types support
common layout, title, icon and background fields; their type-specific fields
and advanced folder fields remain editable as JSON. The device validates bounded JSON and preserves unknown
fields; the editor requests `GET /admin/tiles?folder=<0-9>&document=1` to
preserve legacy grid wrappers (`GET` without `document=1` still returns the
tile array). This is not yet HATi's full visual, tile-specific editor, and
live Home Assistant behavior remains incomplete and unverified.
Each device generates a self-signed certificate and displays its SHA-256
fingerprint in the preview's Web Admin action. Admin access is **unprotected
by default**, including on upgrade from the old admin-token scheme. Use
Settings → Admin PIN on the physical panel to enable a 4–8 digit PIN, or
enter a blank PIN and confirm to disable it. When enabled the PIN protects
the admin API, with a one-minute lockout after five incorrect attempts; the
login page and certificate fingerprint remain public. A PIN is weak protection:
restrict access to a trusted network. The admin PIN and Home Assistant token
are stored unencrypted in system settings, and the certificate private key
is stored unencrypted in NVS. Verify the displayed fingerprint before trusting the
certificate in a browser. Firmware never starts a built-in admin server;
the HATi Admin app owns the listener. The current source revision
has not been verified on hardware. A prior preview image was flashed to the
LCD-X app slot and matched on read-back; visual tile rendering and interaction
remain unverified on hardware. Keep `-NurBauen` for build-only checks: the script's
OS flashing path also writes the partition table and erases `otadata`.

#### Admin editor screenshots

These screenshots use illustrative data, not a live device configuration.

**Tiles:** select and edit tiles in the visual grid.

![HATi Admin Tiles tab](../../docs/images/hati-admin-tiles.png)

**Folders:** add or rename folders.

![HATi Admin Folders tab](../../docs/images/hati-admin-folders.png)

**Home Assistant:** configure the connection and token.

![HATi Admin Home Assistant tab](../../docs/images/hati-admin-home-assistant.png)

### Optional HATi bitmap fonts

HATi Panel opens `/sys/fonts/roboto-mono-16.hbf` and
`/sys/fonts/material-symbols-32.hbf` through the native font interface. When available, native
anti-aliased Inter fonts (`/daten/fonts/inter-SIZE.hbf`) are loaded on demand
for tile text; clock and text sizes follow the HATi settings. Font data is
shared by the kernel cache within a 2 MiB budget. Missing or invalid Inter files are logged and
fall back to the existing scaled Roboto Mono or system font. Settings dialogs
retain the system font. Tile icons use a 32-pixel Material Symbols glyph,
downsampled to 16 pixels on smaller tiles. Configured
icons work on any tile type; known tile types also have defaults. The icon
field accepts MDI names (with an optional `mdi:` prefix), and `none` disables
the icon. Folder navigation uses the target folder's icon when configured,
otherwise its folder default. The mapping is
limited to the names in [`hati-icons.txt`](../desktop/daten/hati-icons.txt);
unmapped names display a question mark. Material Symbols are approximations,
not the original MDI artwork. Missing or invalid font files are logged; text
falls back to the system font and icons are omitted.

Generate the files on a PC with Python, Pillow and fontTools installed:

```powershell
python esp32\desktop\werkzeuge\hati_fonts.py `
  --roboto C:\path\to\RobotoMono-Regular.ttf `
  --symbols C:\path\to\MaterialSymbolsSharp-SemiBold.ttf `
  --inter C:\path\to\Inter-Regular.ttf `
  --output C:\temp\hati-fonts
```

The optional `--inter` argument generates sizes 12, 14, 16, 20, 24, 28, 32,
40, 48, 56, 64, 72, 80 and 96 pixels. Supply a licensed Inter Regular TTF;
its supported characters determine the generated glyph set. Missing glyphs
use `?`.

Copy the generated `.hbf` files to `fonts` on the data partition (visible
as `/sys/fonts` in ESP32-OS), then reopen HATi Panel. They are not bundled in
the firmware or automatically installed. Retain the Inter and other font license notices when
distributing the generated files; the Material Symbols Apache-2.0/GPL-2.0-only
distribution question remains open as described in the
[licensing review](../../docs/development/hati-panel-comparison.md).
Before flashing, verify that the generated OS image fits the selected OTA slot;
the standard build-only script does not check the slot size.
For example, the LCD-X HATi Eapp firmware can be built with Rust size
optimization instead of the default speed optimization:

```powershell
$env:ESP32OS_NATIVE_LCD_X = '1'
$env:ESP32OS_DIRECT_LCD_X = '1'
$env:CARGO_PROFILE_RELEASE_OPT_LEVEL = 's'
.\esp32\firmware\bauen_flashen.ps1 -Board waveshare-lcd-x -HatiPreview -HatiLayout12M -NativeApps -HatiEapps -Nur esp32os -NurBauen
Remove-Item Env:CARGO_PROFILE_RELEASE_OPT_LEVEL
```

One such build produced 5,653,488 bytes, within the standard 6,225,920-byte
OTA slot. This does not verify its performance or rendering on hardware;
recheck the size for every build.

### Experimental LCD-X 12 MiB data layout

The separate [`partitions_lcd_x_hati_12m.csv`](partitions_lcd_x_hati_12m.csv)
keeps NVS and `otadata` in place, provides two `0x7F0000`-byte OS slots,
places Doom and Quake at `0x1000000` and `0x1200000`, and moves the 12 MiB
`daten` partition to `0x1400000`. The existing table remains unchanged.
To build all three images and the table without accessing a device:

```powershell
$env:ESP32OS_NATIVE_LCD_X = '1'
$env:ESP32OS_DIRECT_LCD_X = '1'
.\esp32\firmware\bauen_flashen.ps1 -Board waveshare-lcd-x -HatiPreview -HatiLayout12M -NurBauen
```

Outputs are isolated in `C:\eh12` (`C:\eh12_v3` with `-ChipRevision rev3_x`).
The script checks image sizes
against the experimental table and checks that the 32-bit cache mapping
configuration is enabled. It refuses to flash, upload data, or monitor when
`-HatiLayout12M` is selected. This layout is **not ready to install**.
The experimental bootloader logs warnings and errors, rather than normal
informational messages, to fit before the existing partition-table offset.
ESP-IDF calls execution above 16 MiB on Quad flash experimental; the exact
flash chip and the behavior of this configuration on the target board remain
unverified. Game startup, OS updates, rollback, and data access require device
validation before it can be used.

The old FAT filesystem cannot simply be copied or truncated to the new
partition: its offset, size, and wear-levelling metadata change. Before any
future migration, back up and verify the data and NVS, confirm that the files
fit in 12 MiB including filesystem overhead, and prepare and verify a new
wear-levelled image. The existing `werkzeuge/daten_abbild.py` creates a
16 MiB image and is not suitable unchanged. Migration also needs a
coordinated wired installation of the bootloader, table, OS, games and
restored data; the old OTA rollback image will not be preserved. Experimental
builds disable automatic formatting if the data volume cannot be mounted,
but a verified backup and a tested recovery procedure are still required.
No migration or restoration procedure has yet been validated.

#### Experimental ESPHome-compatible push OTA

The experimental LCD-X 12 MiB OS build includes a TCP listener on port 3232.
It is disabled until a separate OTA password is configured under **Settings →
System → OTA password** on the panel. Use 16–64 ASCII letters or digits;
enter a blank password and confirm to disable it. Password changes also
invalidate an upload that has not yet committed. The password is stored
unencrypted in system settings, including possible backup copies.

Use an ESPHome client supporting protocol v2 and SHA-256 password
authentication. Upload only an uncompressed **OS** application image built
for this exact board and layout. The board/layout identity does not
distinguish OS images from game images built with the same configuration;
the user must select the correct image. Partition-table, bootloader and
compressed uploads are not supported. The inactive OS slot is written,
validated and selected before the panel reboots. Bootloader rollback is
configured but has not been validated on this layout.

**Security:** authentication does not encrypt or authenticate the firmware
stream. An active network attacker can tamper with an upload. Use only a
trusted, isolated network. The existing unauthenticated screenshot service
can expose the password if its entry dialog's **Show** button is used.
The listener temporarily blocks connections after five failed sessions.

For an ESPHome installation supporting prebuilt uploads, create the ignored
`esp32/firmware/secrets.yaml` locally with the same password configured on
the panel:

```yaml
esp32os_ota_password: "YOUR_PRIVATE_OTA_PASSWORD"
```

Keep this file private and never commit it. The example
[`esphome-ota.yaml`](esphome-ota.yaml) is only a client configuration;
do not use it to build ESPHome firmware for the panel. Upload an ESP32-OS
image built for this layout (replace the address):

```powershell
python -m esphome upload esp32\firmware\esphome-ota.yaml --device 192.0.2.1 --file C:\eh12\esp32os.bin
```

The client configuration and protocol have passed a host interoperability
test with the installed ESPHome client. An LCD-X device accepted an
authenticated upload, rejected an incorrect password, and rebooted into the
verified image in slot B. Rollback has not been tested.
The experimental OS image has a distinct board/layout identity; older
Waveshare-identity game images remain accepted in the game slots, but older
OS images are rejected by push OTA.

This skips the two full-screen compositor buffers, but windows still have
their own pixel buffers. The saved memory is shared between the system heap
and program pool. The back-buffer path is experimental; unset both variables
to build the standard desktop. On one board, touch worked and Settings and
Browser opened sequentially. Browser started with a reduced heap, so complex
pages may run out of memory. Longer-running and multi-window behavior remain
unverified. The optional board regression script
[`lcd_x_browser_lauf.ps1`](../werkzeuge/board/lcd_x_browser_lauf.ps1) requires
a separate autopilot build; it resets the board but does not flash it.

An optional SHT3x-D sensor at I²C address `0x44` can share the LCD-X bus
(SDA GPIO7, SCL GPIO8). Power it at the voltage required by the module and
ensure its I²C signals are 3.3 V compatible. Switch off power before wiring
unless the hardware explicitly supports hot-plugging. Weather shows indoor
temperature and humidity without Wi-Fi or a configured location; it detects
the sensor and retries after disconnection. Sensor operation is not yet
verified on hardware.

For anonymous FTP access, connect to Wi-Fi and enable FTP in Settings → Storage.
That choice is saved and FTP stays enabled across restarts until switched off;
it is off by default. Keep it enabled only on a trusted development network.
Connect to the displayed address on port 21 using username `anonymous` (any
password). The FTP root is internal storage (`/sys` in File Manager); the SD
card appears under `/sdcard` when mounted. This changes previous FTP paths:
prefix existing SD-card paths with `/sdcard`. The name `sdcard` is reserved at
the FTP root; an internal entry with that name is not accessible through FTP.
FTP works without an SD card. Active and passive modes are supported, and FTP
is off after every reboot. It supports one client at a time; files can be read,
uploaded, renamed and deleted. Disabling FTP interrupts active transfers.
FTP is unencrypted and anyone on the network can read, modify or delete
internal and SD-card files: use it only on a trusted network, and turn it off
afterwards.

Native `.eapp` programs can be opened from File Manager or **Start → Storage
apps**. The launcher scans internal `/sys/apps` and SD
`/sd0/1/ESP32-OS/apps`; see the [native app SDK](../apps/README.md) for building,
installation, the versioned window/event/file interface and current limits.
Only run trusted apps: native code is not sandboxed. The framework needs a new
firmware build with `-NativeApps -Nur esp32os`, but installing subsequent apps
does not require reflashing. This opt-in profile permits execution from PSRAM
heap while retaining internal-RAM PMP protection; normal builds retain PSRAM
protection and reject native app execution. Its build output uses the normal
directory with `n` appended, isolating the ESP-IDF configuration. No partition
change is required. See the SDK's firmware prerequisite before building.
The Rust counter has been verified from internal storage on an LCD-X 10.1-inch
with ESP32-P4 revision 3.2, including touch interaction and saved-count restore
after closing and reopening. SD-card execution remains unverified on hardware.
`-ChipRevision rev3_x` is for ESP32-P4 chips with revision v3.x on the two Waveshare boards (`espflash board-info` shows it; the default is v1.x). It builds into its own folder and marks the images, so that a v1.x chip refuses them. On the 5-inch board it has not been tested. Contributed by erni4711.

`-Release` refuses Wi-Fi test credentials and development switches and checks the finished images. Flash layout: `partitions.csv`. Serial tools: `seriell_log.py` (log), `bildschirmfoto.py` (framebuffer screenshots); further helpers are in `werkzeuge/`.
