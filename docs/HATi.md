# HATi architecture

HATi is a tile-based Home Assistant dashboard for ESP32-OS, with a local
touch interface and a browser-based configuration editor. **HATi Panel**
is the user-facing name of `hati-desktop.eapp`; it displays folders, tiles,
live entity state, and device settings.

This document describes the current **experimental native-app implementation
in ESP32-OS**, not the ESPHome components in MyESPhome. It runs without an
ESPHome runtime. The former firmware-integrated HATi preview and admin server
have been removed; installing firmware alone does not install the HATi apps.

## Component overview

```mermaid
flowchart TD
    Browser[Browser editor] <-->|HTTPS| Admin[HATi Admin]
    Admin <-->|Document and settings IPC| Services[HATi Services]
    Panel[HATi Panel] <-->|Documents, subscriptions, commands| Services
    Services <-->|REST and WebSocket| HA[Home Assistant]
    Gallery[HATi Gallery] <-->|Media IPC| Services
    Camera[HATi Camera] <-->|Snapshot IPC| Services
    Panel <-->|Scene requests and input events| LVGL[Shared LVGL service]
    Gallery <-->|LVGL views| LVGL
    Camera <-->|LVGL views| LVGL
    Dart[HATi Dart] <-->|Dart state and clicks| LVGL
    Services -->|Named storage and network capabilities| OS[ESP32-OS kernel and firmware]
    Admin -->|HTTPS listener capability| OS
    LVGL -->|Window drawing and pointer input| OS
    OS -->|Composition and scanout| LCD[LCD]
```

Gallery and Camera also retain native-renderer modes; the diagram shows their
shared-LVGL paths. The arrows describe logical dependencies, not separate
network connections for every app.

| Component | Responsibility |
| --- | --- |
| [HATi Services](../esp32/apps/rust/hati-services/) | Owns the HATi storage namespace, serves documents and protected settings, coordinates Home Assistant subscriptions and commands, and supplies optional Energy/media operations. |
| [HATi Panel](../esp32/apps/rust/hati-desktop/) | Loads the visible folder, manages interaction and navigation, subscribes to visible entities, and sends scene updates to LVGL. Includes device Settings and launches specialized apps. |
| [HATi Admin](../esp32/apps/rust/hati-admin/) | Serves the browser editor and translates authenticated HTTP requests into Services IPC. It does not independently write HATi documents or own the live HA connection. |
| [Shared LVGL service](../esp32/apps/rust/lvgl-service/) | Owns LVGL, its display and input loop, and client screens. Renders Panel, Dart, and supported Gallery/Camera views in a kernel-owned window. |
| [Gallery](../esp32/apps/rust/hati-gallery/), [Camera](../esp32/apps/rust/hati-camera/), [Dart](../esp32/apps/rust/hatidart/) | Separate apps for media browsing/playback, camera snapshots, and the Dart game. |
| [ESP32-OS firmware](../esp32/firmware/) and [kernel](../esp32/kern/) | Load native executables and provide process management, IPC, storage, device properties, fonts, networking, windows, and hardware display output. |

## Shared logic and IPC boundaries

[hati-core](../esp32/hati-core/) contains portable Rust logic: tile/folder
models, layout, document validation, settings and admin security, Home Assistant
messages, subscriptions, commands, Energy, and media protocols. It does not
own a display or a hardware network connection.

[hati-ipc](../esp32/apps/rust/hati-ipc/) adapts that logic to native IPC.
Clients exchange versioned, bounded requests with Services at
`hati.documents.experimental`. The adapter tracks request IDs, deadlines,
replies, cancellation, and peer exits, while dispatching UI events during waits.

Rendering uses a separate protocol:
[lvgl-protocol](../esp32/apps/rust/lvgl-protocol/) and
[lvgl-remote](../esp32/apps/rust/lvgl-remote/) communicate with `esp32os.lvgl`.
Panel therefore owns application state and interactions, while the LVGL
service owns the actual LVGL objects. Compatible client, service, and firmware
versions must be installed together; unsupported operations are reported
rather than silently emulated.

Services uses owner-scoped leases to coordinate Desktop and optional media
consumers. These prevent competing consumers from independently taking over
shared work; they are separate from LVGL screen sessions.

## Documents and persistent state

In the experimental EApp firmware mode, `/sys/hati` maps to the existing
`/daten/hati` directory. Services claims the registered `hati` namespace and
performs bounded reads and atomic document replacements through the kernel.

- `t_folders.json` stores folder metadata.
- `t_f0.json` through `t_f9.json` store the tile grids.
- Tile type numbers are persisted compatibility identifiers, not disposable
  implementation details.
- Home Assistant configuration, admin PIN, and certificate identity are
  accessed through the namespace's settings adapter. System settings remain
  in `/sys/settings/esp32os.ini`.
- Native fonts are separate `.hbf` files in `/sys/fonts`.
- App-local state, such as Dart saves, belongs to the installed EApp filename;
  changing that filename can change which saved data the app opens.

Admin submits edits to Services, which validates and persists them. Panel
loads documents through the same service instead of becoming another writer.
Do not edit the HATi directory concurrently through FTP or File Manager:
namespace ownership coordinates cooperating code, but is not a security
sandbox against trusted native apps or filesystem aliases.

## Home Assistant data flow

Services owns the shared Home Assistant session. It authenticates and manages
the WebSocket connection, distributes bounded state messages to subscribing
clients, and uses REST for supported snapshot and command operations.
Optional Energy and media work reuses the shared service rather than creating
one HA session per tile.

The normal live-update path is:

1. Panel loads a folder and subscribes to the entities used by its visible tiles.
2. Services obtains initial state and forwards subsequent HA state updates.
3. Panel acknowledges messages, updates its model, and marks affected tiles dirty.
4. Panel submits the changed tile groups to the LVGL service.

Touch commands travel in the opposite direction: Panel submits a typed
command to Services, which sends it to HA. Home Assistant remains authoritative
for displayed entity state; a local click or sound is not confirmation that
the remote command succeeded. Transport, rejection, and timeout errors are
surfaced explicitly.

Folder navigation retires old subscriptions and invalidates old controls.
Fresh updates and generation identifiers prevent stale replies or touches
from updating the new folder. Panel paints incrementally without waiting for
every entity's state; unavailable values remain visible as placeholders.

## Rendering and framebuffer ownership

LVGL v9.3.0 runs in **one user-space service**, not in the privileged kernel
or separately inside every client. Up to four clients can hold sessions,
subject to memory availability. The newest screen receives input; closing it
restores the previous screen. The idle service can remain running after its
last screen closes.

By default, LVGL renders into a small partial RGB565 buffer and flushes strips
into the kernel-owned window framebuffer. The `strip-renderer` Cargo feature
is default-enabled; `--no-default-features` retains the direct-blend comparison
path. The service keeps a separate 256 KiB LVGL heap and does not allocate
another window-sized backbuffer.

A nonempty refresh runs inside a window redraw transaction and completes with
one `lv_display_flush_ready()` call. This releases LVGL's flush work; it does
**not** directly swap the physical LCD framebuffers. The OS compositor and
firmware control display submission and scanout. Redraw timeouts can expose
an incomplete update, so submission timing is not panel-visible completion.

LCD-X uses a normal 640 x 400 desktop at 2x scaling. The legacy native-resolution
desktop/strip, atomic, bufferless and single-framebuffer variants have been
removed; their old environment settings and build switches are rejected.
Fixed two-framebuffer allocation remains available. The configured 10 MiB LCD-X program pool,
per-app heaps/stacks, kernel window pixels, and LVGL's 256 KiB pool are distinct
memory budgets; actual program-pool reservation depends on available contiguous
PSRAM and the retained system reserves.

The opt-in `LVGL_NATIVE_DIRECT=1` mode retains the normal 640 x 400 LCD-X
desktop at 2x scaling while LVGL owns a 1280 x 800 scanout. HTTP screenshots and
Admin remote frames use the ESP32-P4 JPEG encoder directly on the pinned
confirmed RGB565 scanout buffer when available. The JPEG carries EXIF
orientation, so browser display remains 1280 x 800. The existing PNG/strip
capture and RGB565 delta remote remain bounded fallbacks when direct scanout or
the hardware encoder is unavailable.

Native bitmap fonts use the kernel's shared font cache, bounded to 2 MiB.
Roboto Mono, mapped Material Symbols, and optional native-size Inter files are
installed separately. Missing glyphs or fonts are reported; supported fallback
paths do not guarantee identical typography to the MyESPhome renderer.

## Startup, autostart, and lifecycle

The desktop launcher and boot autostart share the Services readiness check:

1. Firmware initializes the desktop and registers the required capabilities.
2. After system setup is complete, an enabled `hati_autostart` setting starts
   `/sys/apps/hati-services.eapp` if needed.
3. The launcher waits up to 10 seconds for Services, then starts
   `/sys/apps/hati-desktop.eapp`.
4. Panel discovers or launches `lvgl-service.eapp` and opens its screen.

Autostart requires firmware with `experimental-hati-eapps` and the saved
setting enabled. `experimental-hati-eapps-no-autostart` overrides the Panel
setting, disables boot launch, and makes the Panel setting unavailable without
erasing it. Panel-owned Admin autostart remains configurable.
Disabling the setting affects the next boot, not already running apps.

Return to OS closes Panel but leaves Services and Admin running. In Panel
Settings, **Admin auto** enables Admin when Panel starts; the generic EApp
launcher no longer starts Admin independently at boot. It defaults off and is
remains available with `experimental-hati-eapps-no-autostart`. Disabling it
does not stop an already running Admin. Missing executables, readiness
failures, and peer failures are reported; there is no built-in HATi fallback.

## Browser administration and trust

With the matching HTTPS firmware support, Admin serves
`https://<device-ip>/admin` on port 443 while its app is running. The editor
uses document/settings routes and the Services-backed admin authentication
policy. The Home Assistant token is not returned by settings reads.
Panel Settings **Admin PIN** enables or changes the existing browser-admin
PIN. Enter a 4–8 digit PIN twice, or confirm a blank PIN twice to disable it.
The PIN is masked on screen and is never persisted as plaintext. System
settings retain a random-salt PBKDF2-HMAC-SHA256 verifier; an existing
plaintext PIN is migrated automatically on the next settings load.
Without a PIN the admin API is unprotected; even with one, use a trusted
network. The browser API applies a one-minute lockout after five failures.

HTTPS HA connections validate certificates and hostnames; a private CA can
be installed as `/sys/hati/ha-ca.pem`. An explicitly configured HTTP HA URL
uses unencrypted traffic and should be limited to a trusted network.

Native EApps are trusted executable code, not sandboxed plugins. FTP and
firmware OTA are deployment mechanisms, not the HATi document API. Firmware,
EApps, fonts, and saved documents are separate deliverables; updating one
does not automatically install or migrate the others.

## Diagnostics

Kernel-generated native operation logs identify the running EApp, the failed
operation and its original numeric return code. For example:
`hati-gallery.eapp: SD media operation failed: media exceeds the supported file
size or folder entry limit (-44)`. This can mean an oversized image or too many
entries, not necessarily exhausted memory. IPC and font failures also identify
their call context, including peer/request IDs or the font and glyph.

## Implementation references

- [Shared LVGL service](lvgl-service.md)
- [Native-app capabilities and HATi protocols](../esp32/apps/README.md)
- [Firmware profiles, fonts, HTTPS, and OTA](../esp32/firmware/README.md)
- [LVGL rendering plan and device measurements](development/LVGL-Renderoptimized.md)
- [HATi comparison and licensing notes](development/hati-panel-comparison.md)

The native implementation remains experimental. Specific device checks and
benchmarks do not establish complete feature parity with MyESPhome or
production readiness for every transport, tile type, and media mode.
