# LVGL rendering performance plan

## Scope and priorities

This plan covers the ESP32-OS LCD-X firmware path and the HATi Dart LVGL UI.
It does not cover the separate MyESPhome ESPHome HATi panel.

Optimize, in order:

1. Local input-to-visible latency.
2. CPU time per update.
3. Refresh throughput.
4. Memory use.

Do not increase PSRAM, reduce visual fidelity, or skip tile/UI updates to claim
a performance improvement. The LCD-X is the primary target (10.1-inch,
800 x 1280); record the exact board revision and firmware configuration before
measuring.

## Baseline

Measure two repeatable HATi Dart scenarios:

- A full or large UI update.
- A small live score update affecting only a few widgets.

Record latency distributions (median, p95, and worst case), CPU/render time,
flush count and pixel area, presentation time, refresh behavior, and available
memory. Include local Dart-to-service IPC in the end-to-end UI latency, but
measure it separately from LVGL/rendering. Exclude external network, entity, or
media waits from the local rendering metric.

The LVGL adapter already reports timer, flush, draw, redraw-begin, and
presentation timings. Correlate an update sequence through the HATi Dart app,
LVGL service, flushes, and completed display presentation. Keep instrumentation
lightweight. The existing bridge test verifies timing-accounting plumbing with
simulated values; it is not a device performance baseline.

Relevant paths:

- [HATi Dart UI](../../esp32/apps/rust/hatidart/src/lvgl_ui.rs)
- [LVGL remote client](../../esp32/apps/rust/lvgl-remote/src/lib.rs)
- [LVGL service](../../esp32/apps/rust/lvgl-service/src/main.rs)
- [LVGL adapter and timing logs](../../esp32/apps/lvgl/esp32os_lvgl.c)
- [LVGL bridge test](../../esp32/apps/rust/hatidart/lvgl/tests/bridge_test.c)
- [LCD-X display handoff](../../esp32/firmware/src/display.rs)

## Diagnose before optimizing

For both scenarios, identify whether latency is dominated by Dart-to-service
delivery, widget updates, LVGL timer/render work, partial-buffer flushes, or
display presentation. Confirm which RGB565 path is active: the default path
draws each flushed area through the RGB565 API, while the direct path can avoid
that draw call. Treat any speed difference as a hypothesis until measured on
the LCD-X.

`lv_display_flush_ready()` releases LVGL's current partial draw buffer after
its flush area is handled; it is not proof that the panel has presented the
complete update. Keep flush completion and display presentation as separate
measurements.

## Optimization sequence

Make one change at a time, keeping the same scenarios and instrumentation:

1. Remove redundant widget updates, invalidations, or full-screen redraws when
   the visible state has not changed.
2. If flush work dominates, reduce duplicate drawing and flush overhead within
   the existing memory budget. Do not enlarge the partial draw buffer.
3. If presentation dominates, investigate the existing display handoff path
   independently of LVGL buffer release.
4. Compare supported RGB565 paths only when they preserve identical visual and
   update semantics.

After each change, compare latency first, then CPU time, throughput, and memory.
Keep an optimization only if it improves the measured bottleneck without
dropping updates or degrading visual correctness.

## Validation and target setting

Run the relevant LVGL bridge and HATi Dart host tests for correctness, then
repeat both scenarios on the LCD-X. Host tests do not establish device speed.
Set numeric improvement targets only after collecting the baseline; use the
same board, build, state, and measurement procedure for before/after results.

## Implementation status

The HATi Dart UI host test now asserts that reapplying an unchanged state
produces no display flush. The bridge host test advances its simulated LVGL
clock before checking a scheduled full redraw. The HATi Dart test target also
includes LVGL's source headers so the bridge test builds on the host.

The HATi Dart UI and bridge host tests pass, as do the LVGL adapter's legacy
and direct-path host tests. The strip-renderer comparison has now been tested
on LCD-X, as recorded below. Following the user's approval, new service builds
default to strip rendering; `--no-default-features` retains direct blending.
The original device service was restored after testing. The user subsequently
authorized uploading the validated default build; it is now installed and
byte-verified, pending a manual reboot to replace any resident service.

## Initial LCD-X measurements (2026-12-27)

The serial query identified an ESP32-P4 revision 1.3, a 40 MHz crystal, and
32 MB flash. The supplied logs show the HATi Dart client and shared LVGL
service running. The exact firmware revision/configuration was not captured;
these measurements are an initial diagnostic baseline, not a controlled
before/after benchmark.

Four full renders each flushed 1,024,000 pixels in 50 areas and made 15,726
direct blend calls:

| Log time (ms) | Timer (us) | Draw (us) | Flush (us) | Begin (us) | Submit (us) |
| --- | ---: | ---: | ---: | ---: | ---: |
| 29762 | 1413110 | 933556 | 168 | 46 | 62 |
| 31627 | 1392486 | 930316 | 176 | 22 | 60 |
| 40017 | 1414223 | 934254 | 164 | 28 | 64 |
| 41937 | 1391189 | 931612 | 175 | 20 | 72 |

The observed full-render timer range is 1.391-1.414 s. Draw time is
0.930-0.934 s (about two thirds of timer time), or about 59 us per direct blend
call on average. Draw time is included in timer time; do not add them.

Smaller updates were also recorded, but the logs do not identify which user
action produced each update:

| Log time (ms) | Timer (us) | Draw (us) | Draw calls | Flushes | Pixels |
| --- | ---: | ---: | ---: | ---: | ---: |
| 34738 | 33881 | 23416 | 235 | 3 | 55878 |
| 35753 | 8351 | 6790 | 23 | 1 | 19738 |
| 43293 | 18530 | 11556 | 214 | 2 | 22376 |
| 43914 | 9775 | 4567 | 115 | 1 | 5476 |
| 51437 | 32661 | 22160 | 257 | 3 | 40310 |
| 52530 | 8523 | 6994 | 23 | 1 | 19738 |

Another large update at log time 46485 took 1,312,952 us of timer time,
including 903,118 us across 15,688 draw calls, despite flushing only 627,388
pixels. Flush area alone therefore does not explain the cost.

### Interpretation and next comparison

The direct adapter calls RGB565 v3 `blend` for each LVGL software blend
operation. Each call enters the kernel window-drawing path, which acquires
the world mutex and resolves the drawing target. The logs establish that
these calls collectively dominate timer time, but do not separate pixel
blending from kernel-entry/locking cost or timing-instrumentation overhead.

The logged `present_us` measures the synchronous `redraw(0)` submission call,
not the completed panel presentation. These samples do not establish
input-to-visible latency, CPU utilization, or p95 latency.

The next comparison should use the existing strip renderer with the same
partial-buffer size: render locally into that buffer and submit once per
flush area instead of once per blend operation. Verify identical UI pixels,
including masks, arcs, transparency, and incremental updates, before keeping
any change. Compare both paths on the same LCD-X build and scenarios; leave
the production direct path unchanged until that comparison is available.

For the initial comparison, the shared service gained an opt-in
`strip-renderer` Cargo feature. At that stage, default builds retained direct
blending, while comparison builds used the existing strip path for every
session without changing buffer size. The feature is now enabled by default;
use `--no-default-features` when rebuilding the direct control.
Build/packaging commands are in the
[shared-service documentation](../../esp32/apps/README.md#shared-lvgl-service).
Use isolated `lvgl-render-comparison` and `lvgl-render-direct` output directories
for the strip build and its matched control. No deployment is authorized by
preparing these artifacts.

Local comparison preparation passed:

- Service host tests: 5/5 with default features and 5/5 with `strip-renderer`,
  including verification of the constructor selected for a Dart session.
- Adapter host tests: legacy and direct scene tests, 2/2.
- HATi Dart UI and bridge host test executables: both passed.
- RV32 release build and EApp packaging: passed for both renderers, using
  the same GCC 14.2 toolchain and native-app relocation/linker settings.
  Both ELF files are ELF32 RISC-V shared objects; packaged files have
  different hashes and are each 385,825 bytes.
- `git diff --check`: passed.

At the preparation stage, device visual equivalence, runtime memory, and
timing comparison were unverified. The subsequent device comparison is
recorded below.

Serial monitor attempts remained at `Connecting...`, and the user reported
that port access blocked device interaction. The monitors were stopped.
Do not keep COM14 open during the next interactive benchmark.

## Device comparison completed (2026-12-27)

The user authorized FTP installation of the comparison service only. The
installed original was backed up locally. The matched direct control and then
the strip build were uploaded as `/sys/apps/lvgl-service.eapp` and read back
to verify their SHA-256 hashes. The user rebooted between runs and collected
logs using their working viewer; no agent serial monitor was opened.
Firmware, the Dart client, and app data were not replaced.

The direct log paste included the earlier baseline followed by a new boot;
only samples after that new boot were used for this comparison. Both new
runs reported the same service image size and 512/64 KiB heap/stack requests.

### Render timing

The first two full-screen renders after service startup give the clearest
sequence-based comparison. Each flushed 1,024,000 pixels in 50 areas:

| Renderer | First timer (us) | Second timer (us) | Mean timer (ms) | Draw calls per render |
| --- | ---: | ---: | ---: | ---: |
| Direct control | 1420922 | 1451498 | 1436.210 | 15718 |
| Strip comparison | 454229 | 474572 | 464.401 | 50 |

The observed mean LVGL timer time decreased by 67.66%, a 3.09x ratio.
This includes software rendering and submission calls inside
`lv_timer_handler()`, not completed panel presentation or the full
Dart-input-to-visible path.

Additional samples grouped by identical flushed pixel counts:

| Pixels | Direct samples | Direct median timer (ms) | Strip samples | Strip median timer (ms) |
| ---: | ---: | ---: | ---: | ---: |
| 638118 | 2 | 1245.837 | 1 | 363.656 |
| 624088 | 2 | 1265.791 | 4 | 408.034 |
| 19738 | 2 | 8.531 | 9 | 2.320 |
| 5476 | 9 | 17.973 | 7 | 3.713 |

These are descriptive groups, not paired user-action trials. The user supplied
no per-action labels, and equal pixel counts do not guarantee identical
content. Do not interpret these medians as controlled live-score latency or
derive a reliable p95 from this pilot.

All 49 nonempty strip renders had `draws == flushes`, versus none of the
43 nonempty direct renders. This confirms the intended reduction in kernel
drawing submissions. One strip render also recorded `begin_us=179808` with
no flush, and another recorded `begin_us=41237`. Redraw-begin waits therefore
remain an end-to-end latency consideration despite faster LVGL timer work.

### Memory, visuals, and restoration

While Dart was open, both runs reported the same service values:

- Used bytes: 2,800,752.
- Arena: 369,136 / 594,000 bytes; peak 451,488.
- Window pixels: 2,048,000 bytes; no image buffers or spill.
- Sampled PSRAM free: 7,690 KiB; pool free: 3,861 / 6,144 KiB.

The sampled service stack peak was 15,536 bytes for direct and 14,176 for
strip. These snapshots show no increase in reported allocations; they are
not exhaustive memory/CPU profiling.

The user confirmed both renderers looked correct, with no visible differences
or missed updates. This is a manual visual check, not a bitwise framebuffer
comparison.

At the user's request, the original service was uploaded back and read back
with its original SHA-256:
`2A0AA52C80A9C2D80CDF6A823AA8A7CC9CB0E74600BD966EE097DB908F2D9547`.
The user confirmed a final reboot and normal HATi Dart operation. At the end
of the device comparison, the strip feature remained opt-in. No firmware was
flashed and no test service remained installed.

## Default adoption

The user subsequently approved enabling `strip-renderer` by default for the
shared service, including all clients and nested sessions. This reuses the
tested renderer without changing buffer size, LVGL pool, redraw timeouts, or
update semantics. Standard service builds, including `build.ps1 -Lvgl`, now
select strips. Build the service with `--no-default-features` to retain the
direct path as a rollback or comparison control.

Dart has device timing and manual visual evidence. Panel, Gallery, and Camera
have not had equivalent on-device checks, and no performance improvement is
claimed for them. At adoption time, the original device service remained
installed; adopting the build default did not itself authorize another upload
or serial connection.

Adoption validation passed:

- Service host tests: 5/5 with the new defaults and 5/5 with
  `--no-default-features`, including constructor-selection assertions.
- RV32 release builds: default strips and direct rollback both passed.
- Default EApp packaging and kernel `check_app` validation passed:
  385,825 file bytes, 383,552 loaded bytes, valid ABI-1 RV32 app.
- `git diff --check`: passed.

The new default package is in
`esp32/target/lvgl-render-default/lvgl-service.eapp`, separate from the earlier
comparison and control artifacts. Its binary hash differs from the earlier
comparison build; it uses the same strip-renderer path, but is not claimed
to be byte-identical. No new device test, upload, or serial access was performed
during local default-adoption validation.

## Default service deployment

The user explicitly authorized FTP upload and confirmed shared-LVGL clients
were closed and FTP was enabled. Only `/apps/lvgl-service.eapp` (device path
`/sys/apps/lvgl-service.eapp`) was replaced with the validated default package.
The installed file was downloaded back and its SHA-256 matched:
`C54C89620B2FA4C235E172586B6B2AF5E0BB7E62397DD56FAD3A2C2FBFFA6D70`.

The original backup is retained and its hash was checked before uploading.
No firmware or app data was replaced, and no serial monitor was opened.
At that point, a reboot was still required to replace any resident service.
The subsequent firmware OTA below triggered a reboot; application-level
verification of the new deployment has not yet been reported. Disable FTP
afterwards if it was enabled only for deployment.

## Program-pool follow-up

Following a Gallery `-30` (allocation failure) report, the user requested a
10 MiB program pool. The LCD-X pool size in
[kern_board.rs](../../esp32/firmware/src/kern_board.rs) was changed from
6 to 10 MiB, retaining the existing system reserves and other-board sizing.
This reallocates 4 MiB of existing PSRAM; the separate 256 KiB LVGL pool is
unchanged. The earlier device measurements above used the 6 MiB program pool.

The existing three pure pool-module tests passed through an isolated host
harness. Full kernel tests were blocked by unrelated window-test compile
errors. The firmware build script was blocked because O: points to another
checkout; that mapping was not changed. A subsequent isolated build and TCP
OTA deployment succeeded as recorded below.
Verify a `Programm-Pool: 10240 KB reserviert` startup log; if
the existing reserves leave insufficient contiguous PSRAM, the current policy
logs a warning and runs without a pool. This change alone is not proof that
the Gallery allocation failure is resolved.

### Program-pool firmware OTA

The user authorized TCP OTA with the existing LCD-X rev1.3 profile: experimental
12 MiB data layout, native HATi EApps, two fixed scanout framebuffers, disabled
Panel boot autostart, and HTTPS/WebSocket/streaming HTTP support.

The fresh release build used `C:\p10lcdx`, private framebuffer overrides, and
a private NetSurf source cache. The shared NetSurf list referenced another
checkout through O:, so a matching list was regenerated privately and the
isolated ESP-IDF build cache was cleared before rebuilding. Neither O: nor the
shared source cache was modified. Eight dangling upstream resource links were
excluded from the private copy; all resources used by firmware embedding were
verified present.

Validation and deployment:

- The release build passed.
- `python -m esptool --chip esp32p4 image-info C:\p10lcdx\esp32os.bin`
  passed: correct `esp32os-lcd-x-hati-12m` identity, valid checksum and digest,
  32 MiB flash, and compatibility with the device's rev1.3 chip.
- The OS image is 6,530,768 bytes, below the 8,323,072-byte OS slot limit.
- SHA-256:
  `4AEC1DEAB8BB74A5316C44C7819A6027A8685BA12CA22768DE3700391CFD8889`.
- `python -m esphome upload esp32\firmware\esphome-ota.yaml --device 192.168.10.26 --file C:\p10lcdx\esp32os.bin`
  passed: authenticated protocol-v2 OTA, 94.16 seconds total, reported
  `OTA successful`.
- The device's HTTP service responded after the automatic reboot. A request
  to the unregistered root path returned the expected HTTP 404.
- `git diff --check` passed.

Only the OS application image was uploaded; no partition table, bootloader,
or app data was replaced. No serial monitor was opened. Startup-log confirmation
of the actual 10,240 KiB pool reservation and desktop/Dart/Gallery checks remain
pending; a successful upload alone does not establish those results.

### Native-resolution firmware build

Historical result: this desktop/strip profile has since been removed. The flags
below document that measurement, not a supported current build command.
Use `LVGL_NATIVE_DIRECT=1` for the separate physical native-mode service.

At the user's subsequent request, the same firmware profile was rebuilt with
`ESP32OS_NATIVE_LCD_X=1` and `ESP32OS_DIRECT_LCD_X=1`, enabling the documented
native-resolution 1280 x 800 landscape strip compositor. The 10 MiB program-pool
configuration and other features were retained; atomic-framebuffer mode was
not additionally enabled.

The release build passed, and compiler dependency metadata confirmed both
display variables were set to `1`. The separate output is
`C:\p10lcdx\esp32os-native-resolution.bin`; the earlier deployed image was
preserved. The new image is 6,561,072 bytes, within the 8,323,072-byte OS slot.
`python -m esptool --chip esp32p4 image-info C:\p10lcdx\esp32os-native-resolution.bin`
passed with the expected layout identity, valid checksum and validation digest.
Its SHA-256 is
`A587D0A01AFBA633A2C9A0E3569A1B6E05AA67A3588132CD0937AFFE6E2E6E04`.

At that point, this image was built only, not uploaded or tested on the device.

### Native-resolution OTA and native-font FTP deployment

The user subsequently authorized deploying the native-resolution image to
`192.168.10.26` via TCP OTA and uploading native fonts via FTP.

`python -m esphome upload esp32\firmware\esphome-ota.yaml --device 192.168.10.26 --file C:\p10lcdx\esp32os-native-resolution.bin`
passed: authenticated protocol-v2 OTA reported `OTA successful`, with
85.24 seconds total. The device's HTTP service responded after reboot.
Only the OS application image was uploaded; no bootloader, partition table,
settings, or HATi configuration was replaced.

All 16 native fonts and three license notices were backed up locally before
replacement. Roboto Mono and the 24-glyph Material Symbols font were regenerated
from the existing licensed MyESPhome source fonts using the current icon map.
The 14 Inter sizes were regenerated from the official Inter 4.1 font source.
The full source exceeded the native loader's 1 MiB per-font limit at larger
sizes, so fontTools subsetting preserved exactly the 395 characters already
installed across the Inter sizes. All resulting fonts fit the limit; no
existing Inter character coverage was removed.

The generated font binary layouts and size limits passed validation. All
16 `.hbf` files and the Roboto, Material Symbols, and Inter license notices
were uploaded to FTP `/fonts` (ESP32-OS `/sys/fonts`), and every file passed
SHA-256 readback verification. No unrelated FTP files were changed.

Reopen HATi Panel to load the uploaded fonts. On-device visual checks, actual
10,240 KiB pool reservation, and resolution of earlier Gallery or missing-glyph
errors remain unverified; successful deployment is not proof of those results.

### HATi Panel autostart enabled

At the user's request, the firmware was rebuilt without
`experimental-hati-eapps-no-autostart`, retaining `experimental-hati-eapps`,
both native-resolution display variables, fixed two-framebuffer rendering,
the 10 MiB pool configuration, and the existing transport/layout features.

The release build passed. The separate image
`C:\p10lcdx\esp32os-native-autostart.bin` is 6,561,664 bytes and passed
`python -m esptool --chip esp32p4 image-info C:\p10lcdx\esp32os-native-autostart.bin`
with the expected layout identity and valid checksum/digest. SHA-256:
`089415AB3B5B763985E3F97341F39C444395FDA26CBABC0E62943072CDD55933`.

`python -m esphome upload esp32\firmware\esphome-ota.yaml --device 192.168.10.26 --file C:\p10lcdx\esp32os-native-autostart.bin`
passed, reporting `OTA successful` in 86.53 seconds. The HTTP service responded
after the OTA reboot. Installed HATi Services and Desktop apps were confirmed
through the FTP app listing.

FTP denied access to the protected settings directory; no attempt was made
to bypass that protection or replace the settings file. The user enabled
Autostart through HATi Panel Settings, rebooted, and confirmed that Panel
opened automatically. This verifies the requested saved setting and boot
behavior on the device.
