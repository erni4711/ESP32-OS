
# LVGL direct LCD framebuffer implementation plan

## Goal and scope

Let `lvgl-service.eapp` render into an exclusively leased physical LCD
backbuffer, then submit that same buffer for scanout. Remove the intermediate
LVGL strip-to-window copy and OS window composition for the fullscreen service.

The opt-in physical framebuffer implementation is available for ESP32-OS on LCD-X.
Host tests cover physical framebuffer rendering in both landscape orientations,
ownership, and metadata-only windows. Revision 1.3 flag-off/on firmware and
revision 3.x flag-on firmware build successfully. Hardware acceptance of the
deployed FULL-mode implementation is user-confirmed. Matched performance
measurements remain required for general performance claims. The current
service uses incremental rendering with exactly two framebuffers, with FULL
mode as the fallback; score-entry responsiveness was confirmed on device `.73`.
The user separately approved retiring the legacy display experiments.
The separate MyESPhome implementation is unchanged.

Keep normal desktop composition and the default service strip renderer.
The new mode remains opt-in through `LVGL_NATIVE_DIRECT=1`. The former
`ESP32OS_NATIVE_LCD_X` and `ESP32OS_DIRECT_LCD_X` paths and their dependent
atomic, bufferless and single-framebuffer variants have been removed.
Tile formats and client IPC semantics remain unchanged.

## Current implementation and reusable mechanisms

- The [adapter](../../esp32/apps/lvgl/esp32os_lvgl.c) gives LVGL a partial
  RGB565 buffer. Its default flush copies strips into a kernel window.
  The comparison renderer calls the RGB565 v3 kernel blend API per primitive;
  it is not direct LCD framebuffer rendering.
- [RGB565 presentation](../../esp32/kern/src/native.rs) accepts a registered
  process-owned image. It does not expose a writable LCD buffer to an EApp.
- [DirectDisplay](../../esp32/firmware/src/display.rs) leases driver
  framebuffers, performs cache writeback, submits to the LCD, and waits for
  confirmed completion. FULL acquisition/presentation does not seed another
  framebuffer; the legacy seeding and cursor-copy path has been removed.
- [ScanoutFrames](../../esp32/game/src/present.rs) tracks rendering, queued,
  scanning, and snapshot-pinned buffers. It conservatively requires two
  refresh callbacks after submission before confirming the switch.
- Exclusive entry and exit allow a fullscreen service to start after desktop
  presentation and later restore normal composition.

## Implemented opt-in path

- Set `LVGL_NATIVE_DIRECT=1` for both firmware and shared service. Unset it
  for the existing desktop and strip renderer. Incompatible boards, slots
  and profiles are rejected. Retired display settings are rejected
  even when set to `0`; unset them before building.
- Capability 22, version 1, provides geometry, exclusive entry, PID/generation
  leases, presentation metrics, cancellation, exit, and physical touch.
- FULL acquisition does not seed the buffer. Presentation submits its exact
  address and returns cache writeback, driver submission, and conservative
  two-callback confirmation times separately.
- The installed JD9365 driver cannot swap axes. The local RGB565 blend backend
  maps destination addresses directly into portrait storage, reusing pinned
  LVGL blending for masks, fonts, images, and offscreen layers.
- The service retains a metadata-only window. Native touch and pinned
  screenshots use the same negotiated orientation. A killed writer is not
  reclaimed until the process reaper confirms task termination.
- Successful renders record up to 32 initial timing samples in the service's
  `native-timings.csv`, with bounded storage and at most five file writes.
  These rendering samples do not measure physical input latency.

See [the service guide](../lvgl-service.md#physical-full-mode-opt-in) for build
instructions and the flush contract. Following hardware acceptance, the user
approved the separate legacy-path cleanup, including dependent variants.
Fixed two-framebuffer allocation, normal desktop/strip rendering, screenshots,
and FULL-mode ownership remain. Capability 20 is reserved but no longer
advertised; scanout remains capability 22. Incremental coherence still requires
matched measurements and applicable board validation.

## First gate: orientation

The physical framebuffer is normally portrait RGB565: 800 x 1280 pixels,
1600 bytes per row, 2,048,000 bytes total. The landscape UI is 1280 x 800.
These layouts have equal byte counts but are not interchangeable.

The pinned [LVGL rotation documentation](../../esp32/apps/third_party/lvgl/docs/src/details/main-modules/display/rotation.rst)
states that `lv_display_set_rotation()` changes logical dimensions but does
not rotate pixel storage. DIRECT mode cannot rotate individual rendered areas
afterward; software rotation of a whole frame requires another destination.

Before implementing the production landscape path:

1. Verify whether the LCD controller, panel driver, and DPI timing can expose
   a genuinely landscape scanout layout without a rotation copy. Test an
   asymmetric corner/axis pattern and touch coordinates, not just a solid fill.
2. If that is unsupported, a portrait-only diagnostic can prove buffer
   ownership and rendering. Do not silently rotate or relayout existing apps.
3. Landscape then requires a rotation-aware LVGL draw backend writing directly
   into portrait storage, or an explicitly accepted copy-based alternative.
   A custom backend must support the actual masks, fonts, images, blending,
   arcs, and layers used by HATi; it is a separate substantial work item.

Do not claim landscape zero-copy by reinterpreting a pointer, setting a rotation
flag, or introducing a full-frame PPA/software rotation buffer.

## Ownership and native API

Add a dedicated, versioned optional scanout capability. Do not change the
meaning or layout of the existing RGB565 interfaces.

Proposed operations:

| Operation | Contract |
| --- | --- |
| Query | Return supported format, physical geometry, stride, byte length, alignment, orientation, and buffer count. |
| Enter fullscreen | Reserve exclusive presentation for the service PID; suspend OS composition only after pending OS output drains. |
| Acquire | Return one writable non-scanning, non-queued, unpinned buffer with a PID-bound lease ID and generation. |
| Present | Validate the lease, publish CPU writes, queue that exact framebuffer, and report confirmed presentation separately from submission. |
| Cancel | Return an unsubmitted lease after LVGL has stopped accessing it. |
| Leave fullscreen | Drain submitted work and live leases, then restore OS composition and input routing with a full redraw. |

The kernel/firmware, not the EApp, owns and frees these allocations. Check
arithmetic, bounds, alignment, owner PID, generation, and lifecycle on every
operation. Report unsupported, busy, stale, and driver-failure states explicitly.

Only one service owns scanout, and it may have only one writable lease.
Nested clients still share that service; only its active LVGL screen is visible.
Retain window/session metadata for lifecycle and focus, but do not allocate an
extra window pixel surface solely for this mode.

State progression:

```text
OS composition -> entering fullscreen -> exclusive LVGL -> leaving -> OS composition
                                      \-> failed/quarantined
free buffer -> rendering lease -> queued -> confirmed scanning -> retired/free
```

Never write a scanning/queued buffer or hand its pointer to LVGL as a writable
target. Snapshot readers must retain their existing ownership protection.
Do not keep the world mutex locked across `lv_timer_handler()`; reserve a lease
under a short lock and render outside it.

Native EApps share the address space. A lease token does not prevent misuse of
a retained raw pointer. On exit, crash, timeout, or revocation, do not reclaim a
live writer's buffer until task termination or render quiescence is verified.
Keep the last complete scanout frame; quarantine uncertain ownership and use
the established recovery path rather than presenting partial pixels.

## Implementation milestones

### 1. Shared scanout controller and lifecycle tests

Refactor the existing display ownership seam so normal OS presentation and
exclusive LVGL presentation use the same authoritative framebuffer state.
Support switching after desktop startup; preserve existing rendering behavior.
Keep mandatory ownership, cache synchronization and LCD submission independent
of normal desktop composition; legacy seeding and direct cursor drawing are removed.

Reuse `ScanoutFrames`, the refresh counter, and snapshot pins. Do not duplicate
them in the LVGL adapter. Keep the existing framebuffer count and PSRAM budget;
require at least two buffers and reject single-buffer scanout.

### 2. Capability and SDK lease wrappers

Implement the capability in the native API and expose a scoped lease wrapper
in the app SDK. Make startup failures fail closed before suspending the desktop.
Test wrong PID, stale/double presentation, malformed descriptors, queued-buffer
exclusion, process exit, cancellation, and transition back to OS composition.

### 3. Full-frame LVGL proof

Add an opt-in service/adapter mode, leaving `strip-renderer` as the default.
Initially use `LV_DISPLAY_RENDER_MODE_FULL` with one currently leased LCD
buffer. Render the entire frame when invalidated; do not seed/copy the old frame.
Bind the actual descriptor's geometry/stride/format, not desktop constants.

Acquire and bind only while LVGL is not rendering. On the final flush, submit
the lease exactly once. Acknowledge LVGL flush completion only when its buffer
access is safely complete under the ownership contract; record physical
presentation confirmation independently. Before another render, acquire and
bind a different safe buffer. An unchanged refresh releases its unused lease
without submission.

Replace the current no-op flush-wait behavior for this mode with a tested,
bounded completion path. Do not put a 250 ms scanout deadline around the entire
LVGL render: retain separate render, submission, and scanout deadlines.

Do not register the old per-primitive kernel blend handler or call strip drawing
in this mode. Screenshots must read a pinned confirmed frame. Route native panel
touch coordinates through the negotiated orientation, without losing precision
through the scaled desktop coordinate space.

### 4. Safe transitions and production orientation

Exercise nested Panel/Dart navigation, close, service restart, Home/system
actions, screenshots, and fullscreen exit. Suspend or drain LVGL before an OS
overlay resumes ownership; never draw an overlay concurrently into its lease.
Define and test recovery for a nonresponsive native writer.

Deliver landscape support only after the orientation gate passes. A portrait
diagnostic is not completion of the existing landscape HATi UX.

### 5. Incremental rendering, only after correctness

Consider `LV_DISPLAY_RENDER_MODE_DIRECT` and a bounded damage journal to
synchronize only stale regions of a newly retired backbuffer. Do not let LVGL
automatically synchronize into a buffer still scanning or queued.
Define which layer owns coherence; do not combine LVGL synchronization and
firmware seeding and accidentally copy twice.

Keep FULL mode as the correctness reference. Adopt incremental rendering only
if matched measurements improve latency/CPU without stale pixels.

## Validation and acceptance

Hardware acceptance is complete, as confirmed by the user on 2026-12-28.
This closes the functional hardware acceptance gate; it does not establish
measured latency, CPU, memory, or copy-count results. Matched benchmarking
remains open, first on `.26`, then on revision 3.x. Incremental DIRECT rendering
remains conditional on those results. Legacy-path cleanup was separately approved
after functional hardware acceptance; it is not evidence of faster rendering.

Extend existing ownership tests in `game/src/present.rs`, kernel native API
tests, [adapter tests](../../esp32/apps/lvgl/tests/), and shared-service tests.
Use the real pinned LVGL renderer for full/partial refresh and buffer-rebinding
tests, including flush errors and no-change refreshes.

Correctness gates:

- Asymmetric pixel patterns prove stride, orientation, and RGB565 byte order.
- Masks, transparency, fonts, images, and nested screens match the control.
- No writable access to scanning, queued, or snapshot-pinned buffers.
- No extra window-sized allocation or increase in framebuffer count/LVGL pool.
- FULL mode performs zero strip submissions, zero per-primitive kernel blend
  calls, and zero full-frame seeding/rotation/presentation copies.
- Failures never present incomplete work or recycle a live writer's buffer.
- Exit/restart restores the unchanged desktop profile and correct touch input.

Build the firmware and packaged RV32 service, validate the EApp, and run focused
host tests before any separately authorized device installation. Measure on
`.26` first and revision 3.x second; host tests cannot establish hardware speed.

Use the scenarios and timing definitions in
[the existing performance plan](LVGL-Renderoptimized.md). Record the exact
firmware/service hashes, board revision, mode, orientation, and memory use.
Compare identical native-size scenes; a scaled desktop is not a matched control.
Measure input-to-confirmed-visible median/p95/worst latency, LVGL time, acquire
wait, cache writeback, submission, confirmed scanout, and bytes copied.
Set numerical performance targets after this matched baseline, not from earlier
measurements with different resolution or rendering profiles.
