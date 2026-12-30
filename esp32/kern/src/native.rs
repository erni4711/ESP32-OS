//! Native RV32IMAC apps from mounted storage. The C interface is versioned;
//! loaded code is trusted and shares the firmware's address space.

use crate::{datei, native_image::Image, prozess, sys};
use core::ffi::c_void;
pub use crate::native_ipc::MessageInfo as IpcMessage;

pub const ABI_VERSION: u32 = 1;
pub const INVALID_APP: i32 = -33;
pub const UNSUPPORTED: i32 = -34;
pub const CAP_CLOCK: u32 = 1;
pub const CAP_FONT_METRICS: u32 = 2;
pub const CAP_IPC: u32 = 3;
pub const EVENT_IPC_READY: u32 = 9;
pub const CAP_WALL_CLOCK: u32 = 4;
pub const CAP_ATOMIC_STORAGE: u32 = 5;
pub const CAP_NAMED_STORAGE: u32 = 6;
pub const CAP_PROCESS: u32 = 7;
pub const CAP_TEXT_WEBSOCKET: u32 = 8;
pub const CAP_AUTHENTICATED_GET: u32 = 9;
pub const CAP_NAMED_SETTINGS: u32 = 10;
pub const CAP_DEVICE: u32 = 11;
pub const CAP_RGB565: u32 = 12;
pub const CAP_HTTPS_LISTENER: u32 = 13;
pub const CAP_SD_MEDIA: u32 = 14;
pub const CAP_AUDIO: u32 = 16;
pub const CAP_PARTIAL_REDRAW: u32 = 17;
pub const CAP_IMAGE_BUFFER: u32 = 18;
pub const CAP_HARDWARE_JPEG: u32 = 19;
pub const CAP_SINGLE_FRAMEBUFFER: u32 = 20; // Retired; keep the ABI number reserved.
pub const CAP_FRAME_COPY_BENCHMARK: u32 = 21;
pub const CAP_HATI_CACHE: u32 = 23;
pub const CAP_HATI_EXPORT: u32 = 24;
const MAX_IO: usize = 64 * 1024;
const MAX_TEXT: usize = 4096;

pub(crate) static RUNNER: crate::ProgrammEintrag =
    crate::ProgrammEintrag { name: "native-app", heap_kb: 512, bild_kb: 0, stapel_kb: 64, start: programm };

pub(crate) fn global_heap(entry: &crate::ProgrammEintrag) -> bool {
    cfg!(feature = "native-global-heap") && core::ptr::eq(entry, &RUNNER)
}

pub(crate) fn anzeigename<'a>(entry: &crate::ProgrammEintrag, request: &'a str) -> Option<&'a str> {
    if !core::ptr::eq(entry, &RUNNER) {
        return None;
    }
    let (path, _) = request.split_once('\0')?;
    let name = path.rsplit('/').next()?;
    (!name.is_empty()).then_some(name)
}

#[repr(C)]
#[derive(Default)]
pub struct Event {
    pub kind: u32,
    pub value: u32,
    pub x: i32,
    pub y: i32,
    pub buttons: u32,
}

#[repr(C)]
pub struct Api {
    pub abi_version: u32,
    pub struct_size: u32,
    pub window: unsafe extern "C" fn(i32, i32, u32, u32, *const u8, u32) -> i32,
    pub redraw: extern "C" fn(u32) -> i32,
    pub rectangle: extern "C" fn(i32, i32, u32, u32, u32) -> i32,
    pub text: unsafe extern "C" fn(i32, i32, u32, *const u8, u32) -> i32,
    pub button: extern "C" fn(i32, i32, u32, u32, u32, u32) -> i32,
    pub event: unsafe extern "C" fn(u32, *mut Event) -> i32,
    pub file_read: unsafe extern "C" fn(*const u8, u32, u32, *mut u8, u32) -> i32,
    pub file_write: unsafe extern "C" fn(*const u8, u32, *const u8, u32) -> i32,
    pub alloc: extern "C" fn(u32) -> *mut c_void,
    pub free: unsafe extern "C" fn(*mut c_void) -> i32,
    pub log: unsafe extern "C" fn(*const u8, u32) -> i32,
    pub font_load: unsafe extern "C" fn(*const u8, u32, *mut *mut c_void) -> i32,
    pub font_draw: unsafe extern "C" fn(*const c_void, i32, i32, u32, *const u8, u32) -> i32,
    pub font_free: unsafe extern "C" fn(*mut c_void),
    pub get_interface: unsafe extern "C" fn(u32, u32, *mut *const c_void) -> i32,
}

#[repr(C)]
pub struct ClockInterface {
    pub version: u32,
    pub struct_size: u32,
    pub monotonic_ns: extern "C" fn() -> u64,
}

#[repr(C)]
pub struct ImageBufferInterface {
    pub version: u32,
    pub struct_size: u32,
    pub allocate: extern "C" fn(u32) -> *mut c_void,
    pub release: unsafe extern "C" fn(*mut c_void) -> i32,
}

#[repr(C)]
pub struct HardwareJpegInterface {
    pub version: u32,
    pub struct_size: u32,
    pub decode: unsafe extern "C" fn(*const u8, u32, *mut u32, u32, u32, u32) -> i32,
}

#[repr(C)]
pub struct FrameCopyBenchmarkInterface {
    pub version: u32,
    pub struct_size: u32,
    pub measure: unsafe extern "C" fn(u32, *mut crate::native_frame_copy::Timings) -> i32,
}

static FRAME_COPY_BENCHMARK: FrameCopyBenchmarkInterface = FrameCopyBenchmarkInterface {
    version: 1,
    struct_size: core::mem::size_of::<FrameCopyBenchmarkInterface>() as u32,
    measure: frame_copy_measure,
};

unsafe extern "C" fn frame_copy_measure(method: u32, output: *mut crate::native_frame_copy::Timings) -> i32 {
    if method >= 4 || output.is_null() || !output.is_aligned() {
        return invalid("invalid framebuffer benchmark request");
    }
    prozess::geschuetzt(|| {
        if prozess::eigene_pid().is_none() { return invalid("framebuffer benchmark requires a process"); }
        match crate::native_frame_copy::measure(method) {
            Ok(timings) => {
                unsafe { output.write(timings) };
                0
            }
            Err(error) => {
                sys::debug_text(&format!("Framebuffer benchmark method {method} failed: {error}"));
                error
            }
        }
    })
}

#[repr(C)]
pub struct ClockInterfaceV2 {
    pub version: u32,
    pub struct_size: u32,
    pub monotonic_ns: extern "C" fn() -> u64,
    pub sleep_ms: extern "C" fn(u32) -> i32,
}

#[repr(C)]
pub struct WallClockInterface {
    pub version: u32,
    pub struct_size: u32,
    pub unix_seconds: extern "C" fn() -> i64,
    pub local_seconds: unsafe extern "C" fn(i64, *mut i64) -> i32,
}

#[repr(C)]
pub struct AtomicStorageInterface {
    pub version: u32,
    pub struct_size: u32,
    pub read: unsafe extern "C" fn(*const u8, u32, u32, *mut u8, u32) -> i32,
    pub replace: unsafe extern "C" fn(*const u8, u32, *const u8, u32) -> i32,
}

#[repr(C)]
pub struct HatiCacheInterface {
    pub version: u32,
    pub struct_size: u32,
    pub claim: extern "C" fn() -> i32,
    pub release: extern "C" fn(u32) -> i32,
    pub read: unsafe extern "C" fn(u32, *const u8, u32, u32, *mut u8, u32) -> i32,
    pub reset: unsafe extern "C" fn(u32, *const u8, u32) -> i32,
    pub append: unsafe extern "C" fn(u32, *const u8, u32, u32, *const u8, u32) -> i32,
    pub manifest: unsafe extern "C" fn(u32, *const u8, u32) -> i32,
}

#[repr(C)]
pub struct HatiExportInterface {
    pub version: u32,
    pub struct_size: u32,
    pub begin: extern "C" fn() -> i32,
    pub append: unsafe extern "C" fn(u32, u32, *const u8, u32) -> i32,
    pub finish: extern "C" fn(u32) -> i32,
    pub abort: extern "C" fn(u32) -> i32,
}

#[repr(C)]
pub struct SdMediaInterface {
    pub version: u32,
    pub struct_size: u32,
    pub open: unsafe extern "C" fn(*const u8, u32) -> i32,
    pub count: extern "C" fn(u32) -> i32,
    pub name: unsafe extern "C" fn(u32, u32, *mut u8, u32) -> i32,
    pub read: unsafe extern "C" fn(u32, u32, u32, *mut u8, u32) -> i32,
    pub close: extern "C" fn(u32) -> i32,
}

#[repr(C)]
pub struct SdMediaInterfaceV2 {
    pub base: SdMediaInterface,
    pub open_directories: unsafe extern "C" fn(*const u8, u32) -> i32,
}

#[repr(C)]
pub struct NamedStorageInterface {
    pub version: u32,
    pub struct_size: u32,
    pub claim: unsafe extern "C" fn(*const u8, u32) -> i32,
    pub release: extern "C" fn(u32) -> i32,
    pub read: unsafe extern "C" fn(u32, *const u8, u32, u32, *mut u8, u32) -> i32,
    pub replace: unsafe extern "C" fn(u32, *const u8, u32, *const u8, u32) -> i32,
}

#[repr(C)]
pub struct NamedSettingsInterface {
    pub version: u32,
    pub struct_size: u32,
    pub read: unsafe extern "C" fn(u32, *const u8, u32, *mut u8, u32) -> i32,
    pub write: unsafe extern "C" fn(u32, *const u8, u32, *const u8, u32) -> i32,
}

#[repr(C)]
pub struct DeviceInterface {
    pub version: u32,
    pub struct_size: u32,
    pub read: unsafe extern "C" fn(u32, *mut i32) -> i32,
    pub write: extern "C" fn(u32, i32) -> i32,
}

#[repr(C)]
pub struct Rgb565Interface {
    pub version: u32,
    pub struct_size: u32,
    pub draw: unsafe extern "C" fn(i32, i32, u32, u32, *const u8, u32) -> i32,
}

#[repr(C)]
pub struct Rgb565InterfaceV2 {
    pub base: Rgb565Interface,
    pub present: unsafe extern "C" fn(u32, u32, *const u8, u32, i32, i32, u32, u32) -> i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Rgb565Blend {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub format: u32,
    pub color: u32,
    pub opacity: u32,
    pub pixels: *const u8,
    pub pixels_length: u32,
    pub pixels_stride: u32,
    pub mask: *const u8,
    pub mask_length: u32,
    pub mask_stride: u32,
}

#[repr(C)]
pub struct Rgb565InterfaceV3 {
    pub base: Rgb565InterfaceV2,
    pub blend: unsafe extern "C" fn(*const Rgb565Blend) -> i32,
}

#[repr(C)]
pub struct AudioInterface {
    pub version: u32,
    pub struct_size: u32,
    pub click: extern "C" fn() -> i32,
}

#[repr(C)]
pub struct AudioInterfaceV3 {
    pub base: AudioInterface,
    pub switch_click: extern "C" fn() -> i32,
}

#[repr(C)]
pub struct AudioInterfaceV4 {
    pub base: AudioInterfaceV3,
    pub knock: extern "C" fn() -> i32,
}

#[repr(C)]
pub struct PartialRedrawInterface {
    pub version: u32,
    pub struct_size: u32,
    pub begin: extern "C" fn() -> i32,
}

#[repr(C)]
pub struct PartialRedrawInterfaceV2 {
    pub base: PartialRedrawInterface,
    pub set_timeout_ms: extern "C" fn(u32) -> i32,
}

#[repr(C)]
pub struct SingleFramebufferInterface {
    pub version: u32,
    pub struct_size: u32,
    pub enable: extern "C" fn() -> i32,
}

#[repr(C)]
pub struct ProcessInterface {
    pub version: u32,
    pub struct_size: u32,
    pub launch: unsafe extern "C" fn(*const u8, u32, *const u8, u32) -> i32,
    pub status: extern "C" fn(u32) -> i32,
    pub window_layer: extern "C" fn(u32) -> i32,
}

#[repr(C)]
pub struct ProcessInterfaceV2 {
    pub base: ProcessInterface,
    pub close_window: extern "C" fn() -> i32,
}

#[repr(C)]
#[derive(Default)]
pub struct ProcessMemory {
    pub current_bytes: u32,
    pub peak_bytes: u32,
    pub stack_bytes: u32,
    pub global_heap: u32,
    pub private_heap_current_bytes: u32,
    pub private_heap_peak_bytes: u32,
    pub system_psram_free_bytes: u32,
    pub system_internal_free_bytes: u32,
    pub private_heap_reserve_uses: u32,
    pub websocket_receive_current_bytes: u32,
    pub websocket_receive_peak_bytes: u32,
}

#[repr(C)]
pub struct ProcessInterfaceV3 {
    pub base: ProcessInterfaceV2,
    pub memory: unsafe extern "C" fn(*mut ProcessMemory) -> i32,
}

#[repr(C)]
pub struct ProcessInterfaceV4 {
    pub base: ProcessInterfaceV2,
    pub terminate_out_of_memory: extern "C" fn() -> !,
}

#[repr(C)]
pub struct TextWebSocketInterface {
    pub version: u32,
    pub struct_size: u32,
    pub connect: unsafe extern "C" fn(*const u8, u32, *const u8, u32) -> i32,
    pub send: unsafe extern "C" fn(u32, *const u8, u32) -> i32,
    pub receive: unsafe extern "C" fn(u32, *mut u8, u32) -> i32,
    pub close: extern "C" fn(u32) -> i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct AsyncWebSocketInfo {
    pub phase: u32,
    pub error: i32,
    pub send_phase: u32,
    pub send_error: i32,
    pub receive_length: u32,
    pub worker_running: u32,
}

#[repr(C)]
pub struct AsyncTextWebSocketInterface {
    pub version: u32,
    pub struct_size: u32,
    pub start: unsafe extern "C" fn(*const u8, u32, *const u8, u32, u32) -> i32,
    pub poll: unsafe extern "C" fn(u32, *mut AsyncWebSocketInfo) -> i32,
    pub send: unsafe extern "C" fn(u32, *const u8, u32, u32) -> i32,
    pub take_send_result: extern "C" fn(u32) -> i32,
    pub receive: unsafe extern "C" fn(u32, *mut u8, u32) -> i32,
    pub close: extern "C" fn(u32) -> i32,
    pub release: extern "C" fn(u32) -> i32,
}

#[repr(C)]
pub struct ExclusiveAsyncTextWebSocketInterface {
    pub base: AsyncTextWebSocketInterface,
    pub start_exclusive: unsafe extern "C" fn(*const u8, u32, *const u8, u32, *const u8, u32, u32) -> i32,
}

#[repr(C)]
pub struct BoundedAsyncTextWebSocketInterface {
    pub base: ExclusiveAsyncTextWebSocketInterface,
    pub start_bounded: unsafe extern "C" fn(*const u8, u32, *const u8, u32, *const u8, u32, u32, u32) -> i32,
    pub receive_part: unsafe extern "C" fn(u32, u32, *mut u8, u32) -> i32,
    pub acknowledge: extern "C" fn(u32) -> i32,
}

#[repr(C)]
pub struct ResizableAsyncTextWebSocketInterface {
    pub base: BoundedAsyncTextWebSocketInterface,
    pub resize_receive: extern "C" fn(u32, u32) -> i32,
}

#[repr(C)]
pub struct StreamingAsyncTextWebSocketInterface {
    pub base: ResizableAsyncTextWebSocketInterface,
    pub start_stream: unsafe extern "C" fn(*const u8, u32, *const u8, u32, *const u8, u32, u32) -> i32,
    pub receive_chunk: unsafe extern "C" fn(u32, *mut u8, u32, *mut u32) -> i32,
    pub set_streaming: extern "C" fn(u32, u32) -> i32,
}

#[repr(C)]
pub struct AuthenticatedGetInterface {
    pub version: u32,
    pub struct_size: u32,
    pub get: unsafe extern "C" fn(
        *const u8, u32, *const u8, u32, *const u8, u32, u32, *mut u8, u32, *mut u32,
    ) -> i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct AsyncHttpInfo {
    pub phase: u32,
    pub http_status: u32,
    pub length: u32,
    pub error: i32,
    pub worker_running: u32,
}

#[repr(C)]
pub struct AsyncAuthenticatedGetInterface {
    pub version: u32,
    pub struct_size: u32,
    pub start: unsafe extern "C" fn(*const u8, u32, *const u8, u32, *const u8, u32, u32, u32, u32) -> i32,
    pub poll: unsafe extern "C" fn(u32, *mut AsyncHttpInfo) -> i32,
    pub read: unsafe extern "C" fn(u32, u32, *mut u8, u32) -> i32,
    pub cancel: extern "C" fn(u32) -> i32,
    pub release: extern "C" fn(u32) -> i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct StreamHttpInfo {
    pub phase: u32,
    pub http_status: u32,
    pub available: u32,
    pub error: i32,
    pub worker_running: u32,
}

#[repr(C)]
pub struct StreamAuthenticatedGetInterface {
    pub version: u32,
    pub struct_size: u32,
    pub start: unsafe extern "C" fn(*const u8, u32, *const u8, u32, *const u8, u32, u32, u32, u32) -> i32,
    pub poll: unsafe extern "C" fn(u32, *mut StreamHttpInfo) -> i32,
    pub read: unsafe extern "C" fn(u32, *mut u8, u32) -> i32,
    pub cancel: extern "C" fn(u32) -> i32,
    pub release: extern "C" fn(u32) -> i32,
}

#[repr(C)]
pub struct StreamPublicGetInterface {
    pub base: StreamAuthenticatedGetInterface,
    pub start_public: unsafe extern "C" fn(*const u8, u32, *const u8, u32, u32, u32, u32) -> i32,
}

#[repr(C)]
pub struct HttpsListenerInterface {
    pub version: u32,
    pub struct_size: u32,
    pub start: unsafe extern "C" fn(*const u8, u32) -> i32,
    pub stop: extern "C" fn(u32) -> i32,
    pub claim: unsafe extern "C" fn(u32, *mut crate::native_https::RequestInfo) -> i32,
    pub read: unsafe extern "C" fn(u32, u32, u32, *mut u8, u32) -> i32,
    pub begin_response: unsafe extern "C" fn(u32, u32, u32, *const u8, u32, u32) -> i32,
    pub write_response: unsafe extern "C" fn(u32, u32, u32, *const u8, u32) -> i32,
    pub finish_response: extern "C" fn(u32, u32) -> i32,
}

#[repr(C)]
pub struct StreamingHttpsListenerInterface {
    pub base: HttpsListenerInterface,
    pub accept_body: extern "C" fn(u32, u32) -> i32,
}

#[repr(C)]
pub struct ResponseStreamingHttpsListenerInterface {
    pub base: StreamingHttpsListenerInterface,
    pub begin_stream: unsafe extern "C" fn(u32, u32, u32, *const u8, u32, u32) -> i32,
    pub write_stream: unsafe extern "C" fn(u32, u32, u32, *const u8, u32) -> i32,
    pub finish_stream: extern "C" fn(u32, u32) -> i32,
    pub abort_stream: extern "C" fn(u32, u32) -> i32,
}

#[repr(C)]
pub struct FontMetricsInterface {
    pub version: u32,
    pub struct_size: u32,
    pub measure: unsafe extern "C" fn(*const c_void, *const u8, u32) -> i32,
    pub draw_clipped: unsafe extern "C" fn(*const c_void, i32, i32, u32, *const u8, u32, i32, i32, u32, u32) -> i32,
    pub info: unsafe extern "C" fn(*const c_void, *mut FontInfo) -> i32,
}

#[repr(C)]
pub struct FontMetricsInterfaceV2 {
    pub base: FontMetricsInterface,
    pub glyph: unsafe extern "C" fn(*const c_void, u32, *mut FontGlyph, *mut u8, u32, u32) -> i32,
}

#[repr(C)]
pub struct FontGlyph {
    pub advance: u32,
    pub width: u32,
    pub height: u32,
    pub x: i32,
    pub y: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct FontInfo {
    pub size: u32,
    pub height: u32,
    pub format: u32,
}

#[repr(C)]
pub struct IpcInterface {
    pub version: u32,
    pub struct_size: u32,
    pub publish: unsafe extern "C" fn(*const u8, u32, u32) -> i32,
    pub unpublish: extern "C" fn() -> i32,
    pub discover: unsafe extern "C" fn(*const u8, u32, u32, *mut u32) -> i32,
    pub request: unsafe extern "C" fn(u32, u32, u32, *const u8, u32) -> i32,
    pub reply: unsafe extern "C" fn(u32, u32, *const u8, u32) -> i32,
    pub event: unsafe extern "C" fn(u32, *const u8, u32) -> i32,
    pub receive: unsafe extern "C" fn(*mut IpcMessage, *mut u8, u32) -> i32,
    pub cancel: extern "C" fn(u32) -> i32,
}

#[repr(C)]
pub struct IpcInterfaceV2 {
    pub base: IpcInterface,
    pub watch: extern "C" fn(u32) -> i32,
    pub unwatch: extern "C" fn(u32) -> i32,
}

#[repr(C)]
pub struct IpcInterfaceV3 {
    pub base: IpcInterfaceV2,
    pub enable_event_wake: extern "C" fn() -> i32,
}

#[repr(C)]
pub struct IpcInterfaceV4 {
    pub base: IpcInterfaceV3,
    pub wait_ready: extern "C" fn(u32) -> i32,
}

static CLOCK: ClockInterface = ClockInterface {
    version: 1,
    struct_size: core::mem::size_of::<ClockInterface>() as u32,
    monotonic_ns: clock_monotonic_ns,
};
static CLOCK_V2: ClockInterfaceV2 = ClockInterfaceV2 {
    version: 2,
    struct_size: core::mem::size_of::<ClockInterfaceV2>() as u32,
    monotonic_ns: clock_monotonic_ns,
    sleep_ms: clock_sleep_ms,
};
static WALL_CLOCK: WallClockInterface = WallClockInterface {
    version: 1,
    struct_size: core::mem::size_of::<WallClockInterface>() as u32,
    unix_seconds: wall_clock_unix_seconds,
    local_seconds: wall_clock_local_seconds,
};
static ATOMIC_STORAGE: AtomicStorageInterface = AtomicStorageInterface {
    version: 1,
    struct_size: core::mem::size_of::<AtomicStorageInterface>() as u32,
    read: atomic_read,
    replace: atomic_replace,
};
static HATI_CACHE: HatiCacheInterface = HatiCacheInterface {
    version: 1,
    struct_size: core::mem::size_of::<HatiCacheInterface>() as u32,
    claim: hati_cache_claim,
    release: hati_cache_release,
    read: hati_cache_read,
    reset: hati_cache_reset,
    append: hati_cache_append,
    manifest: hati_cache_manifest,
};
static HATI_EXPORT: HatiExportInterface = HatiExportInterface {
    version: 1,
    struct_size: core::mem::size_of::<HatiExportInterface>() as u32,
    begin: hati_export_begin,
    append: hati_export_append,
    finish: hati_export_finish,
    abort: hati_export_abort,
};
static SD_MEDIA: SdMediaInterface = SdMediaInterface {
    version: 1,
    struct_size: core::mem::size_of::<SdMediaInterface>() as u32,
    open: sd_media_open,
    count: sd_media_count,
    name: sd_media_name,
    read: sd_media_read,
    close: sd_media_close,
};
static SD_MEDIA_V2: SdMediaInterfaceV2 = SdMediaInterfaceV2 {
    base: SdMediaInterface {
        version: 2,
        struct_size: core::mem::size_of::<SdMediaInterfaceV2>() as u32,
        open: sd_media_open,
        count: sd_media_count,
        name: sd_media_name,
        read: sd_media_read,
        close: sd_media_close,
    },
    open_directories: sd_media_open_directories,
};
static NAMED_STORAGE: NamedStorageInterface = NamedStorageInterface {
    version: 1,
    struct_size: core::mem::size_of::<NamedStorageInterface>() as u32,
    claim: named_claim,
    release: named_release,
    read: named_read,
    replace: named_replace,
};
static NAMED_SETTINGS: NamedSettingsInterface = NamedSettingsInterface {
    version: 1,
    struct_size: core::mem::size_of::<NamedSettingsInterface>() as u32,
    read: named_setting_read,
    write: named_setting_write,
};
static DEVICE: DeviceInterface = DeviceInterface {
    version: 1,
    struct_size: core::mem::size_of::<DeviceInterface>() as u32,
    read: device_read,
    write: device_write,
};
static RGB565: Rgb565Interface = Rgb565Interface {
    version: 1,
    struct_size: core::mem::size_of::<Rgb565Interface>() as u32,
    draw: rgb565_draw,
};
static RGB565_V2: Rgb565InterfaceV2 = Rgb565InterfaceV2 {
    base: Rgb565Interface {
        version: 2,
        struct_size: core::mem::size_of::<Rgb565InterfaceV2>() as u32,
        draw: rgb565_draw,
    },
    present: rgb565_present,
};
static RGB565_V3: Rgb565InterfaceV3 = Rgb565InterfaceV3 {
    base: Rgb565InterfaceV2 {
        base: Rgb565Interface {
            version: 3,
            struct_size: core::mem::size_of::<Rgb565InterfaceV3>() as u32,
            draw: rgb565_draw,
        },
        present: rgb565_present,
    },
    blend: rgb565_blend,
};
static AUDIO: AudioInterface = AudioInterface {
    version: 2,
    struct_size: core::mem::size_of::<AudioInterface>() as u32,
    click: audio_click,
};
static AUDIO_V3: AudioInterfaceV3 = AudioInterfaceV3 {
    base: AudioInterface {
        version: 3,
        struct_size: core::mem::size_of::<AudioInterfaceV3>() as u32,
        click: audio_click,
    },
    switch_click: audio_switch_click,
};
static AUDIO_V4: AudioInterfaceV4 = AudioInterfaceV4 {
    base: AudioInterfaceV3 {
        base: AudioInterface {
            version: 4, struct_size: core::mem::size_of::<AudioInterfaceV4>() as u32, click: audio_click,
        },
        switch_click: audio_switch_click,
    },
    knock: audio_knock,
};
static PARTIAL_REDRAW: PartialRedrawInterface = PartialRedrawInterface {
    version: 1,
    struct_size: core::mem::size_of::<PartialRedrawInterface>() as u32,
    begin: partial_redraw,
};
static PARTIAL_REDRAW_V2: PartialRedrawInterfaceV2 = PartialRedrawInterfaceV2 {
    base: PartialRedrawInterface {
        version: 2,
        struct_size: core::mem::size_of::<PartialRedrawInterfaceV2>() as u32,
        begin: partial_redraw,
    },
    set_timeout_ms: redraw_timeout,
};
static PROCESS: ProcessInterface = ProcessInterface {
    version: 1,
    struct_size: core::mem::size_of::<ProcessInterface>() as u32,
    launch: process_launch,
    status: process_status,
    window_layer: process_window_layer,
};
static PROCESS_V2: ProcessInterfaceV2 = ProcessInterfaceV2 {
    base: ProcessInterface {
        version: 2,
        struct_size: core::mem::size_of::<ProcessInterfaceV2>() as u32,
        launch: process_launch,
        status: process_status,
        window_layer: process_window_layer,
    },
    close_window: process_close_window,
};
#[cfg(feature = "hati-memory-stats")]
static PROCESS_V3: ProcessInterfaceV3 = ProcessInterfaceV3 {
    base: ProcessInterfaceV2 {
        base: ProcessInterface {
            version: 3,
            struct_size: core::mem::size_of::<ProcessInterfaceV3>() as u32,
            launch: process_launch,
            status: process_status,
            window_layer: process_window_layer,
        },
        close_window: process_close_window,
    },
    memory: process_memory,
};
static PROCESS_V4: ProcessInterfaceV4 = ProcessInterfaceV4 {
    base: ProcessInterfaceV2 {
        base: ProcessInterface {
            version: 4,
            struct_size: core::mem::size_of::<ProcessInterfaceV4>() as u32,
            launch: process_launch,
            status: process_status,
            window_layer: process_window_layer,
        },
        close_window: process_close_window,
    },
    terminate_out_of_memory: process_terminate_out_of_memory,
};
static TEXT_WEBSOCKET: TextWebSocketInterface = TextWebSocketInterface {
    version: 1,
    struct_size: core::mem::size_of::<TextWebSocketInterface>() as u32,
    connect: websocket_connect,
    send: websocket_send,
    receive: websocket_receive,
    close: websocket_close,
};
static ASYNC_TEXT_WEBSOCKET: AsyncTextWebSocketInterface = AsyncTextWebSocketInterface {
    version: 2,
    struct_size: core::mem::size_of::<AsyncTextWebSocketInterface>() as u32,
    start: async_websocket_start,
    poll: async_websocket_poll,
    send: async_websocket_send,
    take_send_result: async_websocket_take_send_result,
    receive: async_websocket_receive,
    close: async_websocket_close,
    release: async_websocket_release,
};
static EXCLUSIVE_ASYNC_TEXT_WEBSOCKET: ExclusiveAsyncTextWebSocketInterface = ExclusiveAsyncTextWebSocketInterface {
    base: AsyncTextWebSocketInterface {
        version: 3,
        struct_size: core::mem::size_of::<ExclusiveAsyncTextWebSocketInterface>() as u32,
        start: async_websocket_start,
        poll: async_websocket_poll,
        send: async_websocket_send,
        take_send_result: async_websocket_take_send_result,
        receive: async_websocket_receive,
        close: async_websocket_close,
        release: async_websocket_release,
    },
    start_exclusive: async_websocket_start_exclusive,
};
static BOUNDED_ASYNC_TEXT_WEBSOCKET: BoundedAsyncTextWebSocketInterface = BoundedAsyncTextWebSocketInterface {
    base: ExclusiveAsyncTextWebSocketInterface {
        base: AsyncTextWebSocketInterface {
            version: 4,
            struct_size: core::mem::size_of::<BoundedAsyncTextWebSocketInterface>() as u32,
            start: async_websocket_start,
            poll: async_websocket_poll,
            send: async_websocket_send,
            take_send_result: async_websocket_take_send_result,
            receive: async_websocket_receive,
            close: async_websocket_close,
            release: async_websocket_release,
        },
        start_exclusive: async_websocket_start_exclusive,
    },
    start_bounded: async_websocket_start_bounded,
    receive_part: async_websocket_receive_part,
    acknowledge: async_websocket_acknowledge,
};
static RESIZABLE_ASYNC_TEXT_WEBSOCKET: ResizableAsyncTextWebSocketInterface = ResizableAsyncTextWebSocketInterface {
    base: BoundedAsyncTextWebSocketInterface {
        base: ExclusiveAsyncTextWebSocketInterface {
            base: AsyncTextWebSocketInterface {
                version: 5,
                struct_size: core::mem::size_of::<ResizableAsyncTextWebSocketInterface>() as u32,
                start: async_websocket_start,
                poll: async_websocket_poll,
                send: async_websocket_send,
                take_send_result: async_websocket_take_send_result,
                receive: async_websocket_receive,
                close: async_websocket_close,
                release: async_websocket_release,
            },
            start_exclusive: async_websocket_start_exclusive,
        },
        start_bounded: async_websocket_start_bounded,
        receive_part: async_websocket_receive_part,
        acknowledge: async_websocket_acknowledge,
    },
    resize_receive: async_websocket_resize_receive,
};
static STREAMING_ASYNC_TEXT_WEBSOCKET: StreamingAsyncTextWebSocketInterface = StreamingAsyncTextWebSocketInterface {
    base: ResizableAsyncTextWebSocketInterface {
        base: BoundedAsyncTextWebSocketInterface {
            base: ExclusiveAsyncTextWebSocketInterface {
                base: AsyncTextWebSocketInterface {
                    version: 6,
                    struct_size: core::mem::size_of::<StreamingAsyncTextWebSocketInterface>() as u32,
                    start: async_websocket_start,
                    poll: async_websocket_poll,
                    send: async_websocket_send,
                    take_send_result: async_websocket_take_send_result,
                    receive: async_websocket_receive,
                    close: async_websocket_close,
                    release: async_websocket_release,
                },
                start_exclusive: async_websocket_start_exclusive,
            },
            start_bounded: async_websocket_start_bounded,
            receive_part: async_websocket_receive_part,
            acknowledge: async_websocket_acknowledge,
        },
        resize_receive: async_websocket_resize_receive,
    },
    start_stream: async_websocket_start_stream,
    receive_chunk: async_websocket_receive_chunk,
    set_streaming: async_websocket_set_streaming,
};
static AUTHENTICATED_GET: AuthenticatedGetInterface = AuthenticatedGetInterface {
    version: 1,
    struct_size: core::mem::size_of::<AuthenticatedGetInterface>() as u32,
    get: authenticated_get,
};
static ASYNC_AUTHENTICATED_GET: AsyncAuthenticatedGetInterface = AsyncAuthenticatedGetInterface {
    version: 2,
    struct_size: core::mem::size_of::<AsyncAuthenticatedGetInterface>() as u32,
    start: async_http_start,
    poll: async_http_poll,
    read: async_http_read,
    cancel: async_http_cancel,
    release: async_http_release,
};
static STREAM_AUTHENTICATED_GET: StreamAuthenticatedGetInterface = StreamAuthenticatedGetInterface {
    version: 3,
    struct_size: core::mem::size_of::<StreamAuthenticatedGetInterface>() as u32,
    start: stream_http_start,
    poll: stream_http_poll,
    read: stream_http_read,
    cancel: stream_http_cancel,
    release: stream_http_release,
};
static STREAM_PUBLIC_GET: StreamPublicGetInterface = StreamPublicGetInterface {
    base: StreamAuthenticatedGetInterface {
        version: 4,
        struct_size: core::mem::size_of::<StreamPublicGetInterface>() as u32,
        start: stream_http_start,
        poll: stream_http_poll,
        read: stream_http_read,
        cancel: stream_http_cancel,
        release: stream_http_release,
    },
    start_public: stream_public_http_start,
};
static LARGE_STREAM_GET: StreamPublicGetInterface = StreamPublicGetInterface {
    base: StreamAuthenticatedGetInterface {
        version: 5,
        struct_size: core::mem::size_of::<StreamPublicGetInterface>() as u32,
        start: stream_http_start_large,
        poll: stream_http_poll,
        read: stream_http_read_large,
        cancel: stream_http_cancel,
        release: stream_http_release,
    },
    start_public: stream_public_http_start,
};
static HTTPS_LISTENER: HttpsListenerInterface = HttpsListenerInterface {
    version: 1,
    struct_size: core::mem::size_of::<HttpsListenerInterface>() as u32,
    start: https_start,
    stop: https_stop,
    claim: https_claim,
    read: https_read,
    begin_response: https_begin_response,
    write_response: https_write_response,
    finish_response: https_finish_response,
};
static STREAMING_HTTPS_LISTENER: StreamingHttpsListenerInterface = StreamingHttpsListenerInterface {
    base: HttpsListenerInterface {
        version: 2,
        struct_size: core::mem::size_of::<StreamingHttpsListenerInterface>() as u32,
        start: https_start,
        stop: https_stop,
        claim: https_claim,
        read: https_read,
        begin_response: https_begin_response,
        write_response: https_write_response,
        finish_response: https_finish_response,
    },
    accept_body: https_accept_body,
};
static RESPONSE_STREAMING_HTTPS_LISTENER: ResponseStreamingHttpsListenerInterface = ResponseStreamingHttpsListenerInterface {
    base: StreamingHttpsListenerInterface {
        base: HttpsListenerInterface {
            version: 3,
            struct_size: core::mem::size_of::<ResponseStreamingHttpsListenerInterface>() as u32,
            start: https_start,
            stop: https_stop,
            claim: https_claim,
            read: https_read,
            begin_response: https_begin_response,
            write_response: https_write_response,
            finish_response: https_finish_response,
        },
        accept_body: https_accept_body,
    },
    begin_stream: https_begin_stream,
    write_stream: https_write_stream,
    finish_stream: https_finish_stream,
    abort_stream: https_abort_stream,
};
static FONT_METRICS: FontMetricsInterface = FontMetricsInterface {
    version: 1,
    struct_size: core::mem::size_of::<FontMetricsInterface>() as u32,
    measure: font_measure,
    draw_clipped: font_draw_clipped,
    info: font_info,
};
static FONT_METRICS_V2: FontMetricsInterfaceV2 = FontMetricsInterfaceV2 {
    base: FontMetricsInterface {
        version: 2,
        struct_size: core::mem::size_of::<FontMetricsInterfaceV2>() as u32,
        measure: font_measure,
        draw_clipped: font_draw_clipped,
        info: font_info,
    },
    glyph: font_glyph,
};
static IPC: IpcInterface = IpcInterface {
    version: 1,
    struct_size: core::mem::size_of::<IpcInterface>() as u32,
    publish: ipc_publish,
    unpublish: ipc_unpublish,
    discover: ipc_discover,
    request: ipc_request,
    reply: ipc_reply,
    event: ipc_event,
    receive: ipc_receive,
    cancel: ipc_cancel,
};
static IPC_V2: IpcInterfaceV2 = IpcInterfaceV2 {
    base: IpcInterface {
        version: 2,
        struct_size: core::mem::size_of::<IpcInterfaceV2>() as u32,
        publish: ipc_publish,
        unpublish: ipc_unpublish,
        discover: ipc_discover,
        request: ipc_request,
        reply: ipc_reply,
        event: ipc_event,
        receive: ipc_receive,
        cancel: ipc_cancel,
    },
    watch: ipc_watch,
    unwatch: ipc_unwatch,
};
static IPC_V3: IpcInterfaceV3 = IpcInterfaceV3 {
    base: IpcInterfaceV2 {
        base: IpcInterface {
            version: 3,
            struct_size: core::mem::size_of::<IpcInterfaceV3>() as u32,
            publish: ipc_publish,
            unpublish: ipc_unpublish,
            discover: ipc_discover,
            request: ipc_request,
            reply: ipc_reply,
            event: ipc_event,
            receive: ipc_receive,
            cancel: ipc_cancel,
        },
        watch: ipc_watch,
        unwatch: ipc_unwatch,
    },
    enable_event_wake: ipc_enable_event_wake,
};
static IPC_V4: IpcInterfaceV4 = IpcInterfaceV4 {
    base: IpcInterfaceV3 {
        base: IpcInterfaceV2 {
            base: IpcInterface {
                version: 4,
                struct_size: core::mem::size_of::<IpcInterfaceV4>() as u32,
                publish: ipc_publish,
                unpublish: ipc_unpublish,
                discover: ipc_discover,
                request: ipc_request,
                reply: ipc_reply,
                event: ipc_event,
                receive: ipc_receive,
                cancel: ipc_cancel,
            },
            watch: ipc_watch,
            unwatch: ipc_unwatch,
        },
        enable_event_wake: ipc_enable_event_wake,
    },
    wait_ready: ipc_wait_ready,
};

pub static API: Api = Api {
    abi_version: ABI_VERSION,
    struct_size: core::mem::size_of::<Api>() as u32,
    window,
    redraw,
    rectangle,
    text,
    button,
    event,
    file_read,
    file_write,
    alloc,
    free,
    log,
    font_load,
    font_draw,
    font_free,
    get_interface,
};

static IMAGE_BUFFER: ImageBufferInterface = ImageBufferInterface {
    version: 1,
    struct_size: core::mem::size_of::<ImageBufferInterface>() as u32,
    allocate: image_buffer_allocate,
    release: image_buffer_release,
};

static HARDWARE_JPEG: HardwareJpegInterface = HardwareJpegInterface {
    version: 1,
    struct_size: core::mem::size_of::<HardwareJpegInterface>() as u32,
    decode: hardware_jpeg_decode,
};

unsafe extern "C" fn hardware_jpeg_decode(
    bytes: *const u8, length: u32, pixels: *mut u32, count: u32, width: u32, height: u32,
) -> i32 {
    if bytes.is_null() || pixels.is_null() || !pixels.is_aligned() || length == 0 || length > 512 * 1024
        || width == 0 || height == 0 || width.checked_mul(height) != Some(count) || count > 1024 * 1024
    {
        return invalid("invalid hardware JPEG buffers");
    }
    prozess::geschuetzt(|| {
        if prozess::eigene_pid().is_none() { return invalid("hardware JPEG requires a process"); }
        // SAFETY: native applications must supply readable input and an exclusive output allocation.
        let input = unsafe { core::slice::from_raw_parts(bytes, length as usize) };
        let output = unsafe { core::slice::from_raw_parts_mut(pixels, count as usize) };
        crate::native_jpeg::decode(input, output, width, height)
    })
}

extern "C" fn image_buffer_allocate(size: u32) -> *mut c_void {
    let pointer: *mut c_void = prozess::geschuetzt(|| {
        let Some(pid) = prozess::eigene_pid() else { return core::ptr::null_mut() };
        crate::native_image_buffer::allocate(pid, size as usize).cast()
    });
    if pointer.is_null() { prozess::speicher_fehler_loggen("image buffer", size as usize); }
    pointer
}

unsafe extern "C" fn image_buffer_release(pointer: *mut c_void) -> i32 {
    prozess::geschuetzt(|| {
        let Some(pid) = prozess::eigene_pid() else { return invalid("image buffer release requires a process") };
        if crate::native_image_buffer::release(pid, pointer.cast()) { 0 }
        else { invalid("invalid image buffer") }
    })
}

#[cfg(target_pointer_width = "32")]
const _: () = {
    assert!(core::mem::offset_of!(Api, font_load) == 52);
    assert!(core::mem::offset_of!(Api, get_interface) == 64);
    assert!(core::mem::size_of::<Api>() == 68);
    assert!(core::mem::size_of::<FontGlyph>() == 20);
    assert!(core::mem::size_of::<FontMetricsInterfaceV2>() == 24);
    assert!(core::mem::size_of::<IpcMessage>() == 20);
    assert!(core::mem::size_of::<IpcInterface>() == 40);
    assert!(core::mem::size_of::<WallClockInterface>() == 16);
    assert!(core::mem::size_of::<AtomicStorageInterface>() == 16);
    assert!(core::mem::size_of::<NamedStorageInterface>() == 24);
    assert!(core::mem::size_of::<NamedSettingsInterface>() == 16);
    assert!(core::mem::size_of::<AudioInterface>() == 12);
    assert!(core::mem::size_of::<AudioInterfaceV3>() == 16);
    assert!(core::mem::size_of::<AudioInterfaceV4>() == 20);
    assert!(core::mem::size_of::<PartialRedrawInterface>() == 12);
    assert!(core::mem::size_of::<SingleFramebufferInterface>() == 12);
    assert!(core::mem::size_of::<ImageBufferInterface>() == 16);
    assert!(core::mem::size_of::<HardwareJpegInterface>() == 12);
    assert!(core::mem::size_of::<FrameCopyBenchmarkInterface>() == 12);
    assert!(core::mem::size_of::<crate::native_frame_copy::Timings>() == 56);
    assert!(core::mem::size_of::<DeviceInterface>() == 16);
    assert!(core::mem::size_of::<Rgb565Interface>() == 12);
    assert!(core::mem::size_of::<Rgb565InterfaceV2>() == 16);
    assert!(core::mem::size_of::<Rgb565InterfaceV3>() == 20);
    assert!(core::mem::size_of::<Rgb565Blend>() == 52);
    assert!(core::mem::size_of::<ProcessInterface>() == 20);
    assert!(core::mem::size_of::<ProcessInterfaceV2>() == 24);
    assert!(core::mem::size_of::<ProcessInterfaceV3>() == 28);
    assert!(core::mem::size_of::<ProcessInterfaceV4>() == 28);
    assert!(core::mem::size_of::<ProcessMemory>() == 44);
    assert!(core::mem::size_of::<ClockInterfaceV2>() == 16);
    assert!(core::mem::size_of::<TextWebSocketInterface>() == 24);
    assert!(core::mem::size_of::<AsyncTextWebSocketInterface>() == 36);
    assert!(core::mem::size_of::<ExclusiveAsyncTextWebSocketInterface>() == 40);
    assert!(core::mem::size_of::<BoundedAsyncTextWebSocketInterface>() == 52);
    assert!(core::mem::size_of::<ResizableAsyncTextWebSocketInterface>() == 56);
    assert!(core::mem::size_of::<StreamingAsyncTextWebSocketInterface>() == 68);
    assert!(core::mem::size_of::<AuthenticatedGetInterface>() == 12);
    assert!(core::mem::size_of::<AsyncAuthenticatedGetInterface>() == 28);
    assert!(core::mem::size_of::<AsyncHttpInfo>() == 20);
    assert!(core::mem::size_of::<StreamHttpInfo>() == 20);
    assert!(core::mem::size_of::<StreamAuthenticatedGetInterface>() == 28);
    assert!(core::mem::size_of::<StreamPublicGetInterface>() == 32);
    assert!(core::mem::size_of::<HttpsListenerInterface>() == 36);
    assert!(core::mem::size_of::<StreamingHttpsListenerInterface>() == 40);
    assert!(core::mem::size_of::<ResponseStreamingHttpsListenerInterface>() == 56);
    assert!(core::mem::size_of::<crate::native_https::RequestInfo>() == 8);
};

pub fn ist_app(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("eapp"))
}

extern "C" fn clock_sleep_ms(ms: u32) -> i32 {
    if prozess::eigene_pid().is_none() || ms > 1000 {
        return invalid("sleep requires a process and at most 1000 ms");
    }
    sys::warten(ms.div_ceil(10));
    0
}

fn image_file_size(path: &str) -> Result<usize, i32> {
    let mut info = [0u8; 40];
    let status = datei::info(path, &mut info);
    if status != datei::OK {
        return Err(-(status as i32));
    }
    let size = u64::from_le_bytes(info[32..40].try_into().unwrap());
    if info[0] & 0x10 != 0 || size == 0 || size > crate::native_image::MAX_FILE_SIZE as u64 {
        sys::debug_text(&format!("Native app {path}: invalid file size or directory"));
        return Err(INVALID_APP);
    }
    Ok(size as usize)
}

fn read_image_bytes(path: &str, bytes: &mut [u8]) -> Result<(), i32> {
    let (status, count) = datei::lesen(path, 0, bytes);
    if status != datei::OK || count as usize != bytes.len() {
        sys::debug_text(&format!("Native app {path}: incomplete read ({status}, {count}/{})", bytes.len()));
        return Err(-(datei::FS_FEHLER as i32));
    }
    Ok(())
}

fn read_image(path: &str) -> Result<Vec<u8>, i32> {
    let size = image_file_size(path)?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(size).map_err(|_| {
        sys::debug_text("Native app: insufficient memory to read image");
        -30
    })?;
    bytes.resize(size, 0);
    read_image_bytes(path, &mut bytes)?;
    Ok(bytes)
}

#[cfg(any(test, all(target_os = "espidf", target_arch = "riscv32")))]
struct RunnerImage {
    owner: u32,
    pointer: *mut u8,
    size: usize,
}

#[cfg(any(test, all(target_os = "espidf", target_arch = "riscv32")))]
impl RunnerImage {
    fn read(path: &str) -> Result<Self, i32> {
        let size = image_file_size(path)?;
        let owner = prozess::eigene_pid().ok_or_else(|| {
            sys::debug_text("Native app: image read requires a process");
            INVALID_APP
        })?;
        let pointer = crate::native_image_buffer::allocate(owner, size);
        if pointer.is_null() {
            sys::debug_text("Native app: insufficient memory to read image");
            return Err(-30);
        }
        let image = Self { owner, pointer, size };
        // SAFETY: this process owns an exclusive allocation of exactly `size` bytes.
        let bytes = unsafe { core::slice::from_raw_parts_mut(image.pointer, image.size) };
        read_image_bytes(path, bytes)?;
        Ok(image)
    }

    fn bytes(&self) -> &[u8] {
        // SAFETY: the process owns the allocation until this value is dropped.
        unsafe { core::slice::from_raw_parts(self.pointer, self.size) }
    }
}

#[cfg(any(test, all(target_os = "espidf", target_arch = "riscv32")))]
impl Drop for RunnerImage {
    fn drop(&mut self) {
        if !crate::native_image_buffer::release(self.owner, self.pointer) {
            sys::debug_text("Native app: failed to release image buffer");
        }
    }
}

fn validate(bytes: &[u8], path: &str) -> Result<crate::native_image::MemoryRequirements, i32> {
    Image::parse(bytes).and_then(|_| crate::native_image::MemoryRequirements::parse(bytes)).map_err(|error| {
        sys::debug_text(&format!("Native app {path}: {error}"));
        INVALID_APP
    })
}

/// Validate before creating a task. The runner reads and validates again so a
/// removed or replaced card/file cannot turn a checked image into unchecked code.
pub fn starten(path: &str, arguments: &str) -> i32 {
    if path.contains('\0') || arguments.contains('\0') {
        sys::debug_text("Native app: NUL in path or arguments");
        return INVALID_APP;
    }
    let path = format!("/{}", datei::normalisieren(path, &datei::aktueller_ordner()).join("/"));
    let request = format!("{path}\0{arguments}");
    if request.chars().count() > 256 {
        sys::debug_text("Native app: path and arguments exceed 256 characters");
        return INVALID_APP;
    }
    let result = prozess::geschuetzt(|| prozess::kern_abschnitt(|| {
        let bytes = read_image(&path)?;
        validate(&bytes, &path)
    }));
    let memory = match result { Ok(memory) => memory, Err(code) => return code };
    if !cfg!(all(target_os = "espidf", target_arch = "riscv32")) {
        sys::debug_text("Native app: execution requires an ESP32-P4 firmware build");
        return UNSUPPORTED;
    }
    #[cfg(all(target_os = "espidf", target_arch = "riscv32"))]
    // SAFETY: queries the firmware's fixed memory protection configuration.
    if unsafe { esp32os_app_supported() } == 0 {
        return UNSUPPORTED;
    }
    match prozess::starte_mit_reservierung(&RUNNER, &request, memory) {
        Ok(pid) => pid as i32,
        Err(error) => {
            sys::debug_text(&format!(
                "Native app {}: start failed ({error:?}), heap={} stack={} bytes, system_largest={} system_free={}",
                anzeigename(&RUNNER, &request).unwrap_or(RUNNER.name),
                memory.heap_kb() * 1024, memory.stack_kb() * 1024,
                prozess::system_frei(), prozess::system_frei_gesamt()
            ));
            match error {
                crate::StartFehler::KeinSpeicher => -30,
                crate::StartFehler::ZuVieleProgramme => -32,
                _ => -31,
            }
        }
    }
}

// Owned by the process table, not a local Drop guard: ESP-IDF task termination
// does not unwind Rust/C stacks. It is freed only after every task has stopped.
pub(crate) struct Executable {
    pointer: usize,
    size: usize,
}

static EXECUTABLE_PSRAM_BYTES: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

/// Aligned payload bytes currently reserved for native executable images.
pub fn executable_psram_bytes() -> usize {
    EXECUTABLE_PSRAM_BYTES.load(core::sync::atomic::Ordering::Relaxed)
}

impl Executable {
    pub(crate) fn allocated_bytes(&self) -> usize { self.size.div_ceil(128) * 128 }

    #[cfg(any(test, all(target_os = "espidf", target_arch = "riscv32")))]
    fn new(pointer: usize, size: usize) -> Self {
        EXECUTABLE_PSRAM_BYTES.fetch_add(size.div_ceil(128) * 128, core::sync::atomic::Ordering::Relaxed);
        Self { pointer, size }
    }
}

#[cfg(all(target_os = "espidf", target_arch = "riscv32"))]
unsafe extern "C" {
    fn esp32os_app_supported() -> i32;
    fn esp32os_app_alloc(size: usize) -> *mut u8;
    fn esp32os_app_free(pointer: *mut u8);
    fn esp32os_app_sync(pointer: *mut u8, size: usize) -> i32;
}

impl Drop for Executable {
    fn drop(&mut self) {
        EXECUTABLE_PSRAM_BYTES.fetch_sub(self.size.div_ceil(128) * 128, core::sync::atomic::Ordering::Relaxed);
        #[cfg(all(target_os = "espidf", target_arch = "riscv32"))]
        // SAFETY: exclusively owned allocation, all tasks have stopped.
        unsafe {
            esp32os_app_free(self.pointer as *mut u8);
        }
        #[cfg(not(all(target_os = "espidf", target_arch = "riscv32")))]
        let _ = (self.pointer, self.size);
    }
}

fn programm() {
    #[cfg(all(target_os = "espidf", target_arch = "riscv32"))]
    {
        let request = prozess::argumente();
        let (path, arguments) = request.split_once('\0').expect("native app request");
        let entry = prozess::geschuetzt(|| -> Result<usize, String> {
            let bytes = RunnerImage::read(path).map_err(|code| format!("read failed ({code})"))?;
            let image = Image::parse(bytes.bytes()).map_err(|error| error.to_string())?;
            let memory = crate::native_image::MemoryRequirements::parse(bytes.bytes()).map_err(|error| error.to_string())?;
            if prozess::eigene_speichervorgabe() != Some((memory.heap_kb(), memory.stack_kb())) {
                return Err("EApp memory metadata changed after launch validation".into());
            }
            prozess::kern_abschnitt(|| {
                sys::debug_text(&format!(
                    "EAPP-MEM start {path}: heap={} KiB stack={} KiB image={} bytes global={}",
                    memory.heap_kb(), memory.stack_kb(), image.memory_size(), cfg!(feature = "native-global-heap")
                ));
            });
            // SAFETY: C helper returns aligned, byte-addressable executable RAM.
            let pointer = unsafe { esp32os_app_alloc(image.memory_size()) };
            if pointer.is_null() {
                return Err("not enough PSRAM for executable image".into());
            }
            let executable = Executable::new(pointer as usize, image.memory_size());
            // SAFETY: fresh allocation has exactly this size and is exclusive.
            let destination = unsafe { core::slice::from_raw_parts_mut(pointer, executable.size) };
            image.load(destination, pointer as u32).map_err(|error| error.to_string())?;
            // SAFETY: initialized allocation, not yet executing.
            let status = unsafe { esp32os_app_sync(pointer, executable.size) };
            if status != 0 {
                return Err(format!("instruction cache synchronization failed ({status})"));
            }
            let entry = executable.pointer + image.entry_offset();
            prozess::natives_abbild_setzen(executable).map_err(|_| "could not attach executable to process")?;
            Ok(entry)
        })
        .unwrap_or_else(|error| panic!("Native app {path}: {error}"));
        datei::ordner_setzen(&format!("{path}.data"));
        sys::maske(0x27);
        // SAFETY: validated RV32 ELF entry in executable memory; SDK ABI v1.
        let main: unsafe extern "C" fn(*const Api, *const u8, u32) -> i32 = unsafe { core::mem::transmute(entry) };
        let status = unsafe { main(&API, arguments.as_ptr(), arguments.len() as u32) };
        prozess::kern_abschnitt(|| {
            if let Some(info) = prozess::speicher_liste().into_iter().find(|p| Some(p.pid) == prozess::eigene_pid()) {
                sys::debug_text(&format!("EAPP-MEM exit {}", info.speicher_diagnose()));
            }
        });
        if status != 0 {
            panic!("Native app {path} returned {status}");
        }
    }
}

fn invalid(message: &str) -> i32 {
    sys::debug_text(&error_message(message, INVALID_APP));
    INVALID_APP
}

fn error_message(operation: &str, code: i32) -> String {
    let reason = match code {
        -2 | -34 => "operation not supported",
        -5 => "requested resource not found",
        -6 => "end of file reached",
        -8 => "storage is full",
        -9 => "input/output error",
        -10 => "access denied",
        -11 => "storage device unavailable",
        -12 | -30 => "not enough memory",
        -33 => "invalid argument or request",
        -35 => "resource is busy",
        -36 => "service or handle unavailable",
        -37 => "buffer is too small",
        -38 => "operation timed out",
        -39 => "service exited or disconnected",
        -40 => "no message available",
        -41 => "data saved, but temporary-file cleanup failed",
        -42 => "storage recovery failed",
        -43 => "operation cancelled",
        -44 => "media exceeds the supported file size or folder entry limit",
        _ => "unrecognized native error",
    };
    let app = prozess::eigener_anzeigename();
    format!("{}: {operation}: {reason} ({code})", app.as_deref().unwrap_or("Native app"))
}

unsafe fn utf8<'a>(pointer: *const u8, len: u32, max: usize) -> Result<&'a str, i32> {
    if len as usize > max || (pointer.is_null() && len != 0) {
        return Err(invalid("invalid string length or pointer"));
    }
    if len == 0 {
        return Ok("");
    }
    // SAFETY: native apps must supply valid buffers; they are not sandboxed.
    let bytes = unsafe { core::slice::from_raw_parts(pointer, len as usize) };
    core::str::from_utf8(bytes).map_err(|_| invalid("text is not UTF-8"))
}

fn geometry(x: i32, y: i32, width: u32, height: u32) -> Result<(u32, u32), i32> {
    if !(-32768..=32767).contains(&x)
        || !(-32768..=32767).contains(&y)
        || width == 0
        || height == 0
        || width > 32767
        || height > 32767
    {
        return Err(invalid("invalid rectangle"));
    }
    Ok(((x as u32) << 16 | width, (y as u32) << 16 | height))
}

unsafe extern "C" fn window(x: i32, y: i32, width: u32, height: u32, title: *const u8, len: u32) -> i32 {
    let Ok(title) = (unsafe { utf8(title, len, 128) }) else {
        return INVALID_APP;
    };
    if width == 0 && height == 0 {
        if x != 0 || y != 0 {
            return invalid("fullscreen requires origin (0, 0)");
        }
        let screen = sys::bildschirmgroesse();
        let width = (screen >> 16) + 1;
        let height = (screen & 0xFFFF) + 1;
        if width > 32767 || height > 32767 {
            return invalid("fullscreen dimensions out of range");
        }
        sys::fenster(width - 1, height - 1, 0x01000000, 0, Some(title));
        sys::fensterebene(2, u32::MAX, 1);
        return (width << 16 | height) as i32;
    }
    let Ok((px, py)) = geometry(x, y, width, height) else {
        return INVALID_APP;
    };
    sys::fenster((px & 0xFFFF0000) | (width - 1), (py & 0xFFFF0000) | (height - 1), 0x33F0F0F0, 0, Some(title));
    0
}

extern "C" fn redraw(begin: u32) -> i32 {
    if begin > 1 {
        return invalid("redraw expects 0 or 1");
    }
    sys::neuzeichnen(if begin == 1 { 1 } else { 2 });
    0
}

extern "C" fn partial_redraw() -> i32 {
    if prozess::eigene_pid().is_none() { return invalid("partial redraw requires a process"); }
    sys::neuzeichnen(3);
    0
}

extern "C" fn redraw_timeout(timeout_ms: u32) -> i32 {
    if timeout_ms != 0 && !(100..=60_000).contains(&timeout_ms) {
        return invalid("redraw timeout must be 0 or 100..60000 ms");
    }
    if !sys::redraw_limit_setzen(u64::from(timeout_ms) * 1_000_000) {
        return invalid("redraw timeout requires a window");
    }
    0
}

extern "C" fn rectangle(x: i32, y: i32, width: u32, height: u32, color: u32) -> i32 {
    match geometry(x, y, width, height) {
        Ok((px, py)) => {
            sys::rechteck(px, py, color & 0xFFFFFF);
            0
        }
        Err(code) => code,
    }
}

unsafe extern "C" fn text(x: i32, y: i32, color: u32, pointer: *const u8, len: u32) -> i32 {
    let Ok(value) = (unsafe { utf8(pointer, len, MAX_TEXT) }) else { return INVALID_APP };
    if !(-32768..=32767).contains(&x) || !(-32768..=32767).contains(&y) {
        return invalid("text coordinates out of range");
    }
    sys::text(
        (x as u32) << 16 | y as u32 & 0xFFFF,
        0x30000000 | color & 0xFFFFFF,
        value.as_bytes(),
        value.chars().count() as u32,
        0,
    );
    0
}

extern "C" fn button(x: i32, y: i32, width: u32, height: u32, id: u32, color: u32) -> i32 {
    if !(2..=0xFFFFFF).contains(&id) {
        return invalid("button IDs must be 2..16777215 (1 is Close)");
    }
    match geometry(x, y, width, height) {
        Ok((px, py)) => {
            sys::knopf(px, py, id, color & 0xFFFFFF);
            0
        }
        Err(code) => code,
    }
}

unsafe extern "C" fn event(timeout_ms: u32, output: *mut Event) -> i32 {
    if output.is_null() {
        return invalid("event output is null");
    }
    let kind = sys::natives_ereignis(timeout_ms);
    let position = sys::maus(1);
    let value = match kind {
        2 => sys::taste(),
        3 => sys::knopf_id() >> 8,
        _ => 0,
    };
    // SAFETY: caller provides a writable Event.
    unsafe {
        output.write(Event {
            kind,
            value,
            x: (position >> 16) as i16 as i32,
            y: position as i16 as i32,
            buttons: sys::maus(2),
        })
    };
    0
}

fn local_name(name: &str) -> Result<&str, i32> {
    if name.is_empty()
        || name.len() > 64
        || name == "."
        || name == ".."
        || name.chars().any(|c| c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
    {
        return Err(invalid("expected a local file name (1..64 bytes, no path)"));
    }
    Ok(name)
}

unsafe extern "C" fn file_read(name: *const u8, name_len: u32, offset: u32, buffer: *mut u8, capacity: u32) -> i32 {
    let Ok(name) = (unsafe { utf8(name, name_len, 64) }).and_then(local_name) else { return INVALID_APP };
    if capacity as usize > MAX_IO || (capacity != 0 && buffer.is_null()) {
        return invalid("invalid read buffer");
    }
    if capacity == 0 {
        return 0;
    }
    // SAFETY: caller provides a writable buffer of capacity bytes.
    let output = unsafe { core::slice::from_raw_parts_mut(buffer, capacity as usize) };
    let (status, count) = datei::lesen(name, u64::from(offset), output);
    if status == datei::OK || status == datei::EOF {
        count as i32
    } else {
        sys::debug_text(&error_message(&format!("read {name} failed"), -(status as i32)));
        -(status as i32)
    }
}

unsafe extern "C" fn file_write(name: *const u8, name_len: u32, buffer: *const u8, len: u32) -> i32 {
    let Ok(name) = (unsafe { utf8(name, name_len, 64) }).and_then(local_name) else { return INVALID_APP };
    if len as usize > MAX_IO || (len != 0 && buffer.is_null()) {
        return invalid("invalid write buffer");
    }
    let status = datei::ordner_erstellen(&datei::aktueller_ordner());
    if status != datei::OK {
        sys::debug_text(&error_message("could not create data directory", -(status as i32)));
        return -(status as i32);
    }
    // SAFETY: caller provides len readable bytes; null is allowed only for zero.
    let bytes = if len == 0 { &[] } else { unsafe { core::slice::from_raw_parts(buffer, len as usize) } };
    let (status, count) = datei::erstellen(name, bytes);
    if status == datei::OK && count == len {
        count as i32
    } else {
        let code = -(if status == datei::OK { datei::FS_FEHLER } else { status } as i32);
        sys::debug_text(&error_message(&format!("write {name} failed after {count} of {len} bytes"), code));
        code
    }
}

fn atomic_name(name: &str) -> Result<&str, i32> {
    let name = local_name(name)?;
    let tail = name.as_bytes().get(name.len().saturating_sub(4)..).unwrap_or_default();
    if tail.eq_ignore_ascii_case(b".tmp") || tail.eq_ignore_ascii_case(b".bak") {
        return Err(invalid("atomic storage reserves .tmp and .bak names"));
    }
    Ok(name)
}

unsafe extern "C" fn atomic_read(name: *const u8, name_len: u32, offset: u32, buffer: *mut u8, capacity: u32) -> i32 {
    let Ok(name) = (unsafe { utf8(name, name_len, 64) }).and_then(atomic_name) else { return INVALID_APP };
    if capacity as usize > MAX_IO || (capacity != 0 && buffer.is_null()) {
        return invalid("invalid atomic read buffer");
    }
    let output = if capacity == 0 { &mut [] } else { unsafe { core::slice::from_raw_parts_mut(buffer, capacity as usize) } };
    datei::atomar_lesen(name, u64::from(offset), output)
}

unsafe extern "C" fn atomic_replace(name: *const u8, name_len: u32, buffer: *const u8, len: u32) -> i32 {
    let Ok(name) = (unsafe { utf8(name, name_len, 64) }).and_then(atomic_name) else { return INVALID_APP };
    if len as usize > MAX_IO || (len != 0 && buffer.is_null()) {
        return invalid("invalid atomic replacement buffer");
    }
    let bytes = if len == 0 { &[] } else { unsafe { core::slice::from_raw_parts(buffer, len as usize) } };
    datei::atomar_ersetzen(name, bytes)
}

extern "C" fn hati_cache_claim() -> i32 {
    match prozess::eigene_pid().ok_or(INVALID_APP).and_then(crate::native_hati_cache::claim) {
        Ok(handle) => handle as i32,
        Err(code) => code,
    }
}

extern "C" fn hati_cache_release(handle: u32) -> i32 {
    match prozess::eigene_pid().ok_or(INVALID_APP).and_then(|pid| crate::native_hati_cache::release(pid, handle)) {
        Ok(()) => 0,
        Err(code) => code,
    }
}

unsafe extern "C" fn hati_cache_read(
    handle: u32, name: *const u8, name_len: u32, offset: u32, output: *mut u8, capacity: u32,
) -> i32 {
    let Ok(name) = (unsafe { utf8(name, name_len, 32) }) else { return INVALID_APP };
    if capacity as usize > MAX_IO || (capacity != 0 && output.is_null()) { return INVALID_APP; }
    let Some(pid) = prozess::eigene_pid() else { return INVALID_APP };
    let output = if capacity == 0 { &mut [] } else { unsafe { core::slice::from_raw_parts_mut(output, capacity as usize) } };
    crate::native_hati_cache::read(pid, handle, name, offset, output)
}

unsafe extern "C" fn hati_cache_reset(handle: u32, name: *const u8, name_len: u32) -> i32 {
    let Ok(name) = (unsafe { utf8(name, name_len, 32) }) else { return INVALID_APP };
    let Some(pid) = prozess::eigene_pid() else { return INVALID_APP };
    crate::native_hati_cache::reset(pid, handle, name)
}

unsafe extern "C" fn hati_cache_append(
    handle: u32, name: *const u8, name_len: u32, offset: u32, data: *const u8, len: u32,
) -> i32 {
    let Ok(name) = (unsafe { utf8(name, name_len, 32) }) else { return INVALID_APP };
    if len as usize > MAX_IO || (len != 0 && data.is_null()) { return INVALID_APP; }
    let Some(pid) = prozess::eigene_pid() else { return INVALID_APP };
    let data = if len == 0 { &[] } else { unsafe { core::slice::from_raw_parts(data, len as usize) } };
    crate::native_hati_cache::append(pid, handle, name, offset, data)
}

unsafe extern "C" fn hati_cache_manifest(handle: u32, data: *const u8, len: u32) -> i32 {
    if len as usize > MAX_IO || (len != 0 && data.is_null()) { return INVALID_APP; }
    let Some(pid) = prozess::eigene_pid() else { return INVALID_APP };
    let data = if len == 0 { &[] } else { unsafe { core::slice::from_raw_parts(data, len as usize) } };
    crate::native_hati_cache::manifest(pid, handle, data)
}

extern "C" fn hati_export_begin() -> i32 {
    match prozess::eigene_pid().ok_or(INVALID_APP).and_then(crate::native_hati_export::begin) {
        Ok(handle) => handle as i32,
        Err(code) => code,
    }
}

unsafe extern "C" fn hati_export_append(handle: u32, offset: u32, data: *const u8, len: u32) -> i32 {
    if len == 0 || len as usize > crate::native_hati_export::MAX_CHUNK || data.is_null() { return INVALID_APP; }
    let Some(pid) = prozess::eigene_pid() else { return INVALID_APP };
    let bytes = unsafe { core::slice::from_raw_parts(data, len as usize) };
    match crate::native_hati_export::append(pid, handle, offset, bytes) {
        Ok(()) => 0,
        Err(code) => code,
    }
}

extern "C" fn hati_export_finish(handle: u32) -> i32 {
    match prozess::eigene_pid().ok_or(INVALID_APP).and_then(|pid| crate::native_hati_export::finish(pid, handle)) {
        Ok(()) => 0,
        Err(code) => code,
    }
}

extern "C" fn hati_export_abort(handle: u32) -> i32 {
    match prozess::eigene_pid().ok_or(INVALID_APP).and_then(|pid| crate::native_hati_export::abort(pid, handle)) {
        Ok(()) => 0,
        Err(code) => code,
    }
}

fn sd_media_status(result: Result<usize, i32>) -> i32 {
    match result {
        Ok(value) => i32::try_from(value).unwrap_or(INVALID_APP),
        Err(code) => {
            sys::debug_text(&error_message("SD media operation failed", code));
            code
        }
    }
}

unsafe extern "C" fn sd_media_open(path: *const u8, len: u32) -> i32 {
    let result = (|| {
        let path = unsafe { utf8(path, len, 1024) }?;
        let pid = prozess::eigene_pid().ok_or(INVALID_APP)?;
        crate::native_sd_media::open(pid, path).map(|handle| handle as usize)
    })();
    sd_media_status(result)
}

unsafe extern "C" fn sd_media_open_directories(path: *const u8, len: u32) -> i32 {
    let result = (|| {
        let path = unsafe { utf8(path, len, 1024) }?;
        let pid = prozess::eigene_pid().ok_or(INVALID_APP)?;
        crate::native_sd_media::open_directories(pid, path).map(|handle| handle as usize)
    })();
    sd_media_status(result)
}

extern "C" fn sd_media_count(handle: u32) -> i32 {
    sd_media_status(prozess::eigene_pid().ok_or(INVALID_APP)
        .and_then(|pid| crate::native_sd_media::count(pid, handle)))
}

unsafe extern "C" fn sd_media_name(handle: u32, index: u32, output: *mut u8, capacity: u32) -> i32 {
    if capacity as usize > MAX_IO || (capacity != 0 && output.is_null()) { return invalid("invalid SD media name buffer"); }
    let output = if capacity == 0 { &mut [] } else { unsafe { core::slice::from_raw_parts_mut(output, capacity as usize) } };
    sd_media_status(prozess::eigene_pid().ok_or(INVALID_APP)
        .and_then(|pid| crate::native_sd_media::name(pid, handle, index as usize, output)))
}

unsafe extern "C" fn sd_media_read(handle: u32, index: u32, offset: u32, output: *mut u8, capacity: u32) -> i32 {
    if capacity as usize > MAX_IO || (capacity != 0 && output.is_null()) { return invalid("invalid SD media read buffer"); }
    let output = if capacity == 0 { &mut [] } else { unsafe { core::slice::from_raw_parts_mut(output, capacity as usize) } };
    sd_media_status(prozess::eigene_pid().ok_or(INVALID_APP)
        .and_then(|pid| crate::native_sd_media::read(pid, handle, index as usize, offset, output)))
}

extern "C" fn sd_media_close(handle: u32) -> i32 {
    sd_media_status(prozess::eigene_pid().ok_or(INVALID_APP)
        .and_then(|pid| crate::native_sd_media::close(pid, handle).map(|_| 0)))
}

unsafe extern "C" fn named_claim(name: *const u8, name_len: u32) -> i32 {
    let result = (|| {
        let name = unsafe { utf8(name, name_len, 32) }?;
        let pid = prozess::eigene_pid().ok_or(INVALID_APP)?;
        crate::native_storage::claim(pid, name)
    })();
    match result {
        Ok(handle) => handle as i32,
        Err(code) => {
            sys::debug_text(&error_message("storage claim failed", code));
            code
        }
    }
}

extern "C" fn named_release(handle: u32) -> i32 {
    let result = prozess::eigene_pid().ok_or(INVALID_APP)
        .and_then(|pid| crate::native_storage::release(pid, handle));
    match result {
        Ok(()) => 0,
        Err(code) => {
            sys::debug_text(&error_message("storage release failed", code));
            code
        }
    }
}

unsafe extern "C" fn named_read(
    handle: u32, name: *const u8, name_len: u32, offset: u32, buffer: *mut u8, capacity: u32,
) -> i32 {
    let Ok(name) = (unsafe { utf8(name, name_len, 64) }) else { return INVALID_APP };
    if !crate::native_storage::valid_relative_file_name(name) || capacity as usize > MAX_IO
        || (capacity != 0 && buffer.is_null())
    {
        return invalid("invalid named storage read");
    }
    let Some(pid) = prozess::eigene_pid() else { return invalid("named storage requires a process") };
    let output = if capacity == 0 { &mut [] } else { unsafe { core::slice::from_raw_parts_mut(buffer, capacity as usize) } };
    let result = crate::native_storage::read(pid, handle, name, offset, output);
    if result < 0 { sys::debug_text(&error_message("named storage read failed", result)); }
    result
}

unsafe extern "C" fn named_replace(
    handle: u32, name: *const u8, name_len: u32, buffer: *const u8, len: u32,
) -> i32 {
    let Ok(name) = (unsafe { utf8(name, name_len, 64) }) else { return INVALID_APP };
    if !crate::native_storage::valid_relative_file_name(name) || len as usize > MAX_IO
        || (len != 0 && buffer.is_null())
    {
        return invalid("invalid named storage replacement");
    }
    let Some(pid) = prozess::eigene_pid() else { return invalid("named storage requires a process") };
    let data = if len == 0 { &[] } else { unsafe { core::slice::from_raw_parts(buffer, len as usize) } };
    let result = crate::native_storage::replace(pid, handle, name, data);
    if result < 0 { sys::debug_text(&error_message("named storage replacement failed", result)); }
    result
}

unsafe extern "C" fn named_setting_read(
    handle: u32, name: *const u8, name_len: u32, buffer: *mut u8, capacity: u32,
) -> i32 {
    let Ok(name) = (unsafe { utf8(name, name_len, 64) }) else { return INVALID_APP };
    if capacity as usize > crate::native_storage::MAX_SETTING_VALUE || (capacity != 0 && buffer.is_null()) {
        return invalid("invalid settings read buffer");
    }
    let Some(pid) = prozess::eigene_pid() else { return invalid("settings require a process") };
    let output = if capacity == 0 { &mut [] } else { unsafe { core::slice::from_raw_parts_mut(buffer, capacity as usize) } };
    let result = crate::native_storage::setting_read(pid, handle, name, output);
    if result < 0 && result != -(datei::NICHT_GEFUNDEN as i32) {
        sys::debug_text(&error_message("settings read failed", result));
    }
    result
}

unsafe extern "C" fn named_setting_write(
    handle: u32, name: *const u8, name_len: u32, buffer: *const u8, len: u32,
) -> i32 {
    let Ok(name) = (unsafe { utf8(name, name_len, 64) }) else { return INVALID_APP };
    if len as usize > crate::native_storage::MAX_SETTING_VALUE || (len != 0 && buffer.is_null()) {
        return invalid("invalid settings write buffer");
    }
    let Some(pid) = prozess::eigene_pid() else { return invalid("settings require a process") };
    let value = if len == 0 { &[] } else { unsafe { core::slice::from_raw_parts(buffer, len as usize) } };
    let result = crate::native_storage::setting_write(pid, handle, name, value);
    if result < 0 { sys::debug_text(&error_message("settings write failed", result)); }
    result
}

unsafe extern "C" fn device_read(key: u32, output: *mut i32) -> i32 {
    if output.is_null() || !output.is_aligned() || prozess::eigene_pid().is_none() {
        return invalid("invalid device read");
    }
    match crate::native_device::read(key) {
        Ok(value) => { unsafe { output.write(value) }; 0 }
        Err(error) => {
            sys::debug_text(&error_message("device read failed", error));
            error
        }
    }
}

extern "C" fn device_write(key: u32, value: i32) -> i32 {
    if prozess::eigene_pid().is_none() { return invalid("device write requires a process"); }
    match crate::native_device::write(key, value) {
        Ok(()) => 0,
        Err(error) => {
            sys::debug_text(&error_message("device write failed", error));
            error
        }
    }
}

extern "C" fn audio_click() -> i32 {
    if prozess::eigene_pid().is_none() { return invalid("audio requires a process"); }
    crate::ton::klick();
    0
}

extern "C" fn audio_switch_click() -> i32 {
    if prozess::eigene_pid().is_none() { return invalid("audio requires a process"); }
    crate::ton::schalter_klick();
    0
}

extern "C" fn audio_knock() -> i32 {
    if prozess::eigene_pid().is_none() { return invalid("audio requires a process"); }
    crate::ton::klopfen();
    0
}

unsafe extern "C" fn rgb565_draw(
    x: i32, y: i32, width: u32, height: u32, pixels: *const u8, length: u32,
) -> i32 {
    if geometry(x, y, width, height).is_err() { return INVALID_APP; }
    let Some(required) = width.checked_mul(height).and_then(|size| size.checked_mul(2)) else {
        return invalid("RGB565 dimensions overflow");
    };
    if required as usize > MAX_IO || length != required || pixels.is_null() || prozess::eigene_pid().is_none() {
        return invalid("invalid RGB565 image buffer");
    }
    let data = unsafe { core::slice::from_raw_parts(pixels, required as usize) };
    let dimensions = width << 16 | height;
    let position = (x as u32) << 16 | (y as u32 & 0xffff);
    sys::palettenbild(data, dimensions, position, 16, &[], 0);
    0
}

unsafe extern "C" fn rgb565_blend(request: *const Rgb565Blend) -> i32 {
    if request.is_null() || !request.is_aligned() || prozess::eigene_pid().is_none() {
        return invalid("invalid RGB565 blend request");
    }
    // SAFETY: native callers provide a readable request for this synchronous call.
    let request = unsafe { *request };
    if geometry(request.x, request.y, request.width, request.height).is_err()
        || request.opacity > 255 || request.color > u16::MAX as u32
        || request.pixels_length as usize > MAX_IO || request.mask_length as usize > MAX_IO
    {
        return invalid("invalid RGB565 blend dimensions or values");
    }
    let width = request.width as usize;
    let height = request.height as usize;
    let checked_buffer = |ptr: *const u8, length: u32, stride: u32, row: usize| {
        !ptr.is_null() && (stride as usize) >= row &&
            (height - 1).checked_mul(stride as usize).and_then(|n| n.checked_add(row))
                .is_some_and(|required| required <= length as usize)
    };
    let quelle = match request.format {
        0 if request.pixels.is_null() && request.pixels_length == 0 && request.pixels_stride == 0 =>
            crate::grafik::Rgb565Quelle::Farbe(request.color as u16),
        1 if checked_buffer(request.pixels, request.pixels_length, request.pixels_stride, width * 2) => {
            // SAFETY: the caller keeps the validated image buffer alive until this call returns.
            let pixels = unsafe { core::slice::from_raw_parts(request.pixels, request.pixels_length as usize) };
            crate::grafik::Rgb565Quelle::Bild(pixels, request.pixels_stride as usize)
        }
        2 if checked_buffer(request.pixels, request.pixels_length, request.pixels_stride, width * 4) => {
            // SAFETY: the caller keeps the validated image buffer alive until this call returns.
            let pixels = unsafe { core::slice::from_raw_parts(request.pixels, request.pixels_length as usize) };
            crate::grafik::Rgb565Quelle::Xrgb8888(pixels, request.pixels_stride as usize)
        }
        _ => return invalid("invalid RGB565 blend source"),
    };
    let mask = if request.mask.is_null() && request.mask_length == 0 && request.mask_stride == 0 {
        None
    } else if checked_buffer(request.mask, request.mask_length, request.mask_stride, width) {
        // SAFETY: the caller keeps the validated mask buffer alive until this call returns.
        Some((unsafe { core::slice::from_raw_parts(request.mask, request.mask_length as usize) },
              request.mask_stride as usize))
    } else {
        return invalid("invalid RGB565 blend mask");
    };
    match sys::rgb565_mischen(request.x, request.y, width, height, quelle, mask, request.opacity as u8) {
        Ok(()) => 0,
        Err(error) => {
            sys::debug_text(&error_message("RGB565 blend failed", error));
            error
        }
    }
}

unsafe extern "C" fn rgb565_present(
    width: u32, height: u32, pixels: *const u8, length: u32,
    x: i32, y: i32, dirty_width: u32, dirty_height: u32,
) -> i32 {
    if geometry(0, 0, width, height).is_err() || geometry(x, y, dirty_width, dirty_height).is_err()
        || x < 0 || y < 0 || x as u32 + dirty_width > width || y as u32 + dirty_height > height
        || width.checked_mul(height).and_then(|size| size.checked_mul(2)) != Some(length)
    {
        return invalid("invalid RGB565 frame bounds");
    }
    let Some(pid) = prozess::eigene_pid() else { return invalid("frame presentation requires a process") };
    if !crate::native_image_buffer::owns(pid, pixels, length as usize) {
        return invalid("RGB565 frame must be a process-owned image buffer");
    }
    // SAFETY: the owner supplies a registered, stable image allocation for this synchronous call.
    let data = unsafe { core::slice::from_raw_parts(pixels, length as usize) };
    match sys::rgb565_present(data, width as i32, height as i32, crate::grafik::Clip {
        x0: x, y0: y, x1: x + dirty_width as i32, y1: y + dirty_height as i32,
    }) {
        Ok(()) => 0,
        Err(error) => {
            sys::debug_text(&error_message("frame presentation failed", error));
            error
        }
    }
}

unsafe extern "C" fn authenticated_get(
    url: *const u8, url_len: u32, token: *const u8, token_len: u32, ca: *const u8, ca_len: u32,
    image: u32, output: *mut u8, capacity: u32, status: *mut u32,
) -> i32 {
    if status.is_null() || !status.is_aligned() { return invalid("invalid HTTP status output"); }
    unsafe { status.write(0) };
    let Ok(url) = (unsafe { utf8(url, url_len, crate::native_http::MAX_URL) }) else { return INVALID_APP };
    let Ok(token) = (unsafe { utf8(token, token_len, 255) }) else { return INVALID_APP };
    if ca_len as usize > crate::native_websocket::MAX_CA || (ca_len != 0 && ca.is_null())
        || image > 1 || capacity < 2 || capacity as usize > crate::native_http::MAX_RESPONSE + 1
        || output.is_null() || prozess::eigene_pid().is_none()
    {
        return invalid("invalid authenticated HTTP request");
    }
    let ca = if ca_len == 0 { &[] } else { unsafe { core::slice::from_raw_parts(ca, ca_len as usize) } };
    let output = unsafe { core::slice::from_raw_parts_mut(output, capacity as usize) };
    match crate::native_http::get(url, token, ca, image != 0, output) {
        Ok((http_status, size)) => {
            unsafe { status.write(u32::from(http_status)) };
            size as i32
        }
        Err(code) => {
            sys::debug_text(&error_message("authenticated HTTP request failed", code));
            code
        }
    }
}

unsafe extern "C" fn async_http_start(
    url: *const u8, url_len: u32, token: *const u8, token_len: u32, ca: *const u8, ca_len: u32,
    image: u32, max_bytes: u32, timeout_ms: u32,
) -> i32 {
    let Ok(url) = (unsafe { utf8(url, url_len, crate::native_http::MAX_URL) }) else { return INVALID_APP };
    let Ok(token) = (unsafe { utf8(token, token_len, 255) }) else { return INVALID_APP };
    if ca_len as usize > crate::native_websocket::MAX_CA || (ca_len != 0 && ca.is_null()) || image > 1 {
        return invalid("invalid asynchronous HTTP request");
    }
    let Some(pid) = prozess::eigene_pid() else { return invalid("HTTP requires a process") };
    let ca = if ca_len == 0 { &[] } else { unsafe { core::slice::from_raw_parts(ca, ca_len as usize) } };
    match crate::native_async_http::BROKER.start(pid, url, token, ca, image != 0, max_bytes as usize, timeout_ms) {
        Ok(handle) => handle as i32,
        Err(code) => code,
    }
}

unsafe extern "C" fn async_http_poll(handle: u32, output: *mut AsyncHttpInfo) -> i32 {
    if output.is_null() || !output.is_aligned() { return invalid("invalid asynchronous HTTP status output"); }
    unsafe { output.write(AsyncHttpInfo::default()) };
    let Some(pid) = prozess::eigene_pid() else { return invalid("HTTP requires a process") };
    let observation = match crate::native_async_http::BROKER.poll(pid, handle) {
        Ok(observation) => observation,
        Err(code) => return code,
    };
    let mut info = AsyncHttpInfo { worker_running: u32::from(observation.worker_running), ..Default::default() };
    match observation.status {
        crate::native_async_http::Status::Pending => {}
        crate::native_async_http::Status::Ready { http_status, length } => {
            info.phase = 1;
            info.http_status = u32::from(http_status);
            info.length = length as u32;
        }
        crate::native_async_http::Status::Failed(code) => { info.phase = 2; info.error = code; }
        crate::native_async_http::Status::Cancelled => info.phase = 3,
        crate::native_async_http::Status::TimedOut => info.phase = 4,
    }
    unsafe { output.write(info) };
    0
}

unsafe extern "C" fn async_http_read(handle: u32, offset: u32, output: *mut u8, capacity: u32) -> i32 {
    if capacity as usize > crate::native_async_http::MAX_CHUNK || (capacity != 0 && output.is_null()) {
        return invalid("invalid asynchronous HTTP read buffer");
    }
    let Some(pid) = prozess::eigene_pid() else { return invalid("HTTP requires a process") };
    let output = if capacity == 0 { &mut [] } else { unsafe { core::slice::from_raw_parts_mut(output, capacity as usize) } };
    match crate::native_async_http::BROKER.read(pid, handle, offset as usize, output) {
        Ok(count) => count as i32,
        Err(code) => code,
    }
}

extern "C" fn async_http_cancel(handle: u32) -> i32 {
    let Some(pid) = prozess::eigene_pid() else { return invalid("HTTP requires a process") };
    crate::native_async_http::BROKER.cancel(pid, handle).map_or_else(|code| code, |()| 0)
}

extern "C" fn async_http_release(handle: u32) -> i32 {
    let Some(pid) = prozess::eigene_pid() else { return invalid("HTTP requires a process") };
    crate::native_async_http::BROKER.release(pid, handle).map_or_else(|code| code, |()| 0)
}

unsafe extern "C" fn stream_http_start(
    url: *const u8, url_len: u32, token: *const u8, token_len: u32, ca: *const u8, ca_len: u32,
    image: u32, max_bytes: u32, timeout_ms: u32,
) -> i32 {
    let Ok(url) = (unsafe { utf8(url, url_len, crate::native_http::MAX_URL) }) else { return INVALID_APP };
    let Ok(token) = (unsafe { utf8(token, token_len, 255) }) else { return INVALID_APP };
    if ca_len as usize > crate::native_websocket::MAX_CA || (ca_len != 0 && ca.is_null()) || image > 1 {
        return invalid("invalid streaming HTTP request");
    }
    let Some(pid) = prozess::eigene_pid() else { return invalid("HTTP requires a process") };
    let ca = if ca_len == 0 { &[] } else { unsafe { core::slice::from_raw_parts(ca, ca_len as usize) } };
    crate::native_stream_http::BROKER.start(pid, url, token, ca, image != 0, max_bytes as usize, timeout_ms)
        .map_or_else(|code| code, |handle| handle as i32)
}

unsafe extern "C" fn stream_public_http_start(
    url: *const u8, url_len: u32, ca: *const u8, ca_len: u32,
    image: u32, max_bytes: u32, timeout_ms: u32,
) -> i32 {
    let Ok(url) = (unsafe { utf8(url, url_len, crate::native_http::MAX_URL) }) else { return INVALID_APP };
    if ca_len as usize > crate::native_websocket::MAX_CA || (ca_len != 0 && ca.is_null()) || image > 1 {
        return invalid("invalid public streaming HTTP request");
    }
    let Some(pid) = prozess::eigene_pid() else { return invalid("HTTP requires a process") };
    let ca = if ca_len == 0 { &[] } else { unsafe { core::slice::from_raw_parts(ca, ca_len as usize) } };
    crate::native_stream_http::BROKER.start_public(pid, url, ca, image != 0, max_bytes as usize, timeout_ms)
        .map_or_else(|code| code, |handle| handle as i32)
}

unsafe extern "C" fn stream_http_start_large(
    url: *const u8, url_len: u32, token: *const u8, token_len: u32, ca: *const u8, ca_len: u32,
    image: u32, max_bytes: u32, timeout_ms: u32,
) -> i32 {
    let Ok(url) = (unsafe { utf8(url, url_len, crate::native_http::MAX_URL) }) else { return INVALID_APP };
    let Ok(token) = (unsafe { utf8(token, token_len, 255) }) else { return INVALID_APP };
    if ca_len as usize > crate::native_websocket::MAX_CA || (ca_len != 0 && ca.is_null()) || image > 1 {
        return invalid("invalid streaming HTTP request");
    }
    let Some(pid) = prozess::eigene_pid() else { return invalid("HTTP requires a process") };
    let ca = if ca_len == 0 { &[] } else { unsafe { core::slice::from_raw_parts(ca, ca_len as usize) } };
    crate::native_stream_http::BROKER.start_large(pid, url, token, ca, image != 0, max_bytes as usize, timeout_ms)
        .map_or_else(|code| code, |handle| handle as i32)
}

unsafe extern "C" fn stream_http_poll(handle: u32, output: *mut StreamHttpInfo) -> i32 {
    if output.is_null() || !output.is_aligned() { return invalid("invalid streaming HTTP status output"); }
    unsafe { output.write(StreamHttpInfo::default()) };
    let Some(pid) = prozess::eigene_pid() else { return invalid("HTTP requires a process") };
    let observation = match crate::native_stream_http::BROKER.poll(pid, handle) {
        Ok(observation) => observation,
        Err(code) => return code,
    };
    let mut info = StreamHttpInfo {
        http_status: u32::from(observation.http_status.unwrap_or(0)),
        available: observation.available as u32,
        worker_running: u32::from(observation.worker_running),
        ..Default::default()
    };
    match observation.status {
        crate::native_stream_http::Status::Pending => {}
        crate::native_stream_http::Status::Complete => info.phase = 1,
        crate::native_stream_http::Status::Failed(code) => { info.phase = 2; info.error = code; }
        crate::native_stream_http::Status::Cancelled => info.phase = 3,
        crate::native_stream_http::Status::TimedOut => info.phase = 4,
    }
    unsafe { output.write(info) };
    0
}

unsafe extern "C" fn stream_http_read(handle: u32, output: *mut u8, capacity: u32) -> i32 {
    if capacity == 0 || capacity as usize > crate::native_stream_http::MAX_CHUNK || output.is_null() {
        return invalid("invalid streaming HTTP read buffer");
    }
    let Some(pid) = prozess::eigene_pid() else { return invalid("HTTP requires a process") };
    let output = unsafe { core::slice::from_raw_parts_mut(output, capacity as usize) };
    crate::native_stream_http::BROKER.read(pid, handle, output).map_or_else(|code| code, |count| count as i32)
}

unsafe extern "C" fn stream_http_read_large(handle: u32, output: *mut u8, capacity: u32) -> i32 {
    if capacity == 0 || capacity as usize > crate::native_stream_http::LARGE_CHUNK || output.is_null() {
        return invalid("invalid streaming HTTP read buffer");
    }
    let Some(pid) = prozess::eigene_pid() else { return invalid("HTTP requires a process") };
    let output = unsafe { core::slice::from_raw_parts_mut(output, capacity as usize) };
    crate::native_stream_http::BROKER.read(pid, handle, output).map_or_else(|code| code, |count| count as i32)
}

extern "C" fn stream_http_cancel(handle: u32) -> i32 {
    let Some(pid) = prozess::eigene_pid() else { return invalid("HTTP requires a process") };
    crate::native_stream_http::BROKER.cancel(pid, handle).map_or_else(|code| code, |()| 0)
}

extern "C" fn stream_http_release(handle: u32) -> i32 {
    let Some(pid) = prozess::eigene_pid() else { return invalid("HTTP requires a process") };
    crate::native_stream_http::BROKER.release(pid, handle).map_or_else(|code| code, |()| 0)
}

unsafe extern "C" fn async_websocket_start(
    url: *const u8, url_len: u32, ca: *const u8, ca_len: u32, timeout_ms: u32,
) -> i32 {
    let Ok(url) = (unsafe { utf8(url, url_len, crate::native_websocket::MAX_URL) }) else { return INVALID_APP };
    if ca_len as usize > crate::native_websocket::MAX_CA || (ca_len != 0 && ca.is_null()) {
        return invalid("invalid asynchronous WebSocket CA buffer");
    }
    let Some(pid) = prozess::eigene_pid() else { return invalid("WebSocket requires a process") };
    let ca = if ca_len == 0 { &[] } else { unsafe { core::slice::from_raw_parts(ca, ca_len as usize) } };
    crate::native_async_websocket::BROKER.start(pid, url, ca, timeout_ms).map_or_else(|code| code, |handle| handle as i32)
}

unsafe extern "C" fn async_websocket_start_exclusive(
    key: *const u8, key_len: u32, url: *const u8, url_len: u32,
    ca: *const u8, ca_len: u32, timeout_ms: u32,
) -> i32 {
    let Ok(key) = (unsafe { utf8(key, key_len, crate::native_async_websocket::MAX_EXCLUSIVE_KEY) }) else { return INVALID_APP };
    let Ok(url) = (unsafe { utf8(url, url_len, crate::native_websocket::MAX_URL) }) else { return INVALID_APP };
    if ca_len as usize > crate::native_websocket::MAX_CA || (ca_len != 0 && ca.is_null()) {
        return invalid("invalid asynchronous WebSocket CA buffer");
    }
    let Some(pid) = prozess::eigene_pid() else { return invalid("WebSocket requires a process") };
    let ca = if ca_len == 0 { &[] } else { unsafe { core::slice::from_raw_parts(ca, ca_len as usize) } };
    crate::native_async_websocket::BROKER.start_exclusive(pid, key, url, ca, timeout_ms)
        .map_or_else(|code| code, |handle| handle as i32)
}

unsafe extern "C" fn async_websocket_start_bounded(
    key: *const u8, key_len: u32, url: *const u8, url_len: u32,
    ca: *const u8, ca_len: u32, timeout_ms: u32, capacity: u32,
) -> i32 {
    let Ok(key) = (unsafe { utf8(key, key_len, crate::native_async_websocket::MAX_EXCLUSIVE_KEY) }) else { return INVALID_APP };
    let Ok(url) = (unsafe { utf8(url, url_len, crate::native_websocket::MAX_URL) }) else { return INVALID_APP };
    if ca_len as usize > crate::native_websocket::MAX_CA || (ca_len != 0 && ca.is_null()) {
        return invalid("invalid asynchronous WebSocket CA buffer");
    }
    let Some(pid) = prozess::eigene_pid() else { return invalid("WebSocket requires a process") };
    let ca = if ca_len == 0 { &[] } else { unsafe { core::slice::from_raw_parts(ca, ca_len as usize) } };
    crate::native_async_websocket::BROKER.start_exclusive_bounded(pid, key, url, ca, timeout_ms, capacity as usize)
        .map_or_else(|code| code, |handle| handle as i32)
}

unsafe extern "C" fn async_websocket_start_stream(
    key: *const u8, key_len: u32, url: *const u8, url_len: u32,
    ca: *const u8, ca_len: u32, timeout_ms: u32,
) -> i32 {
    let Ok(key) = (unsafe { utf8(key, key_len, crate::native_async_websocket::MAX_EXCLUSIVE_KEY) }) else { return INVALID_APP };
    let Ok(url) = (unsafe { utf8(url, url_len, crate::native_websocket::MAX_URL) }) else { return INVALID_APP };
    if ca_len as usize > crate::native_websocket::MAX_CA || (ca_len != 0 && ca.is_null()) {
        return invalid("invalid asynchronous WebSocket CA buffer");
    }
    let Some(pid) = prozess::eigene_pid() else { return invalid("WebSocket requires a process") };
    let ca = if ca_len == 0 { &[] } else { unsafe { core::slice::from_raw_parts(ca, ca_len as usize) } };
    crate::native_async_websocket::BROKER.start_exclusive_stream(pid, key, url, ca, timeout_ms)
        .map_or_else(|code| code, |handle| handle as i32)
}

unsafe extern "C" fn async_websocket_poll(handle: u32, output: *mut AsyncWebSocketInfo) -> i32 {
    if output.is_null() || !output.is_aligned() { return invalid("invalid asynchronous WebSocket status output"); }
    unsafe { output.write(AsyncWebSocketInfo::default()) };
    let Some(pid) = prozess::eigene_pid() else { return invalid("WebSocket requires a process") };
    let observation = match crate::native_async_websocket::BROKER.poll(pid, handle) {
        Ok(observation) => observation,
        Err(code) => return code,
    };
    let mut info = AsyncWebSocketInfo {
        receive_length: observation.receive_length as u32,
        worker_running: u32::from(observation.worker_running),
        ..Default::default()
    };
    use crate::native_async_websocket::{SendStatus, Status};
    match observation.status {
        Status::Connecting => {}
        Status::Connected => info.phase = 1,
        Status::Closed => info.phase = 2,
        Status::TimedOut => info.phase = 3,
        Status::Failed(code) => { info.phase = 4; info.error = code; }
    }
    match observation.send {
        SendStatus::Idle => {}
        SendStatus::Pending => info.send_phase = 1,
        SendStatus::Complete(result) => {
            info.send_phase = 2;
            if let Err(code) = result { info.send_error = code; }
        }
    }
    unsafe { output.write(info) };
    0
}

unsafe extern "C" fn async_websocket_send(handle: u32, data: *const u8, len: u32, timeout_ms: u32) -> i32 {
    if len == 0 || len as usize > crate::native_websocket::MAX_SEND || data.is_null() {
        return invalid("invalid asynchronous WebSocket send buffer");
    }
    let Some(pid) = prozess::eigene_pid() else { return invalid("WebSocket requires a process") };
    let data = unsafe { core::slice::from_raw_parts(data, len as usize) };
    crate::native_async_websocket::BROKER.send(pid, handle, data, timeout_ms).map_or_else(|code| code, |()| 0)
}

extern "C" fn async_websocket_take_send_result(handle: u32) -> i32 {
    let Some(pid) = prozess::eigene_pid() else { return invalid("WebSocket requires a process") };
    match crate::native_async_websocket::BROKER.take_send_result(pid, handle) {
        Ok(result) => result.map_or_else(|code| code, |()| 0),
        Err(code) => code,
    }
}

unsafe extern "C" fn async_websocket_receive(handle: u32, output: *mut u8, capacity: u32) -> i32 {
    if capacity == 0 || capacity as usize > crate::native_websocket::MAX_RECEIVE || output.is_null() {
        return invalid("invalid asynchronous WebSocket receive buffer");
    }
    let Some(pid) = prozess::eigene_pid() else { return invalid("WebSocket requires a process") };
    let output = unsafe { core::slice::from_raw_parts_mut(output, capacity as usize) };
    crate::native_async_websocket::BROKER.receive(pid, handle, output).map_or_else(|code| code, |size| size as i32)
}

unsafe extern "C" fn async_websocket_receive_part(handle: u32, offset: u32, output: *mut u8, capacity: u32) -> i32 {
    if capacity == 0 || capacity as usize > crate::native_websocket::MAX_RECEIVE || output.is_null() {
        return invalid("invalid asynchronous WebSocket receive buffer");
    }
    let Some(pid) = prozess::eigene_pid() else { return invalid("WebSocket requires a process") };
    let output = unsafe { core::slice::from_raw_parts_mut(output, capacity as usize) };
    crate::native_async_websocket::BROKER.receive_part(pid, handle, offset as usize, output)
        .map_or_else(|code| code, |size| size as i32)
}

unsafe extern "C" fn async_websocket_receive_chunk(handle: u32, output: *mut u8, capacity: u32, flags: *mut u32) -> i32 {
    if capacity == 0 || capacity > 4096 || output.is_null() || flags.is_null() || !flags.is_aligned() {
        return invalid("invalid streaming WebSocket receive buffer");
    }
    let Some(pid) = prozess::eigene_pid() else { return invalid("WebSocket requires a process") };
    let output = unsafe { core::slice::from_raw_parts_mut(output, capacity as usize) };
    match crate::native_async_websocket::BROKER.receive_chunk(pid, handle, output) {
        Ok(chunk) => {
            unsafe { flags.write(u32::from(chunk.start) | (u32::from(chunk.end) << 1)) };
            chunk.length as i32
        }
        Err(code) => code,
    }
}

extern "C" fn async_websocket_set_streaming(handle: u32, enabled: u32) -> i32 {
    if enabled > 1 { return invalid("invalid streaming WebSocket mode"); }
    let Some(pid) = prozess::eigene_pid() else { return invalid("WebSocket requires a process") };
    crate::native_async_websocket::BROKER.set_streaming(pid, handle, enabled != 0)
        .map_or_else(|code| code, |()| 0)
}

extern "C" fn async_websocket_acknowledge(handle: u32) -> i32 {
    let Some(pid) = prozess::eigene_pid() else { return invalid("WebSocket requires a process") };
    crate::native_async_websocket::BROKER.acknowledge(pid, handle).map_or_else(|code| code, |()| 0)
}

extern "C" fn async_websocket_resize_receive(handle: u32, capacity: u32) -> i32 {
    let Some(pid) = prozess::eigene_pid() else { return invalid("WebSocket requires a process") };
    crate::native_async_websocket::BROKER.resize_receive(pid, handle, capacity as usize)
        .map_or_else(|code| code, |()| 0)
}

extern "C" fn async_websocket_close(handle: u32) -> i32 {
    let Some(pid) = prozess::eigene_pid() else { return invalid("WebSocket requires a process") };
    crate::native_async_websocket::BROKER.close(pid, handle).map_or_else(|code| code, |()| 0)
}

extern "C" fn async_websocket_release(handle: u32) -> i32 {
    let Some(pid) = prozess::eigene_pid() else { return invalid("WebSocket requires a process") };
    crate::native_async_websocket::BROKER.release(pid, handle).map_or_else(|code| code, |()| 0)
}

unsafe extern "C" fn websocket_connect(url: *const u8, url_len: u32, ca: *const u8, ca_len: u32) -> i32 {
    let Ok(url) = (unsafe { utf8(url, url_len, crate::native_websocket::MAX_URL) }) else { return INVALID_APP };
    if ca_len as usize > crate::native_websocket::MAX_CA || (ca_len != 0 && ca.is_null()) {
        return invalid("invalid WebSocket CA buffer");
    }
    let Some(pid) = prozess::eigene_pid() else { return invalid("WebSocket requires a process") };
    let ca = if ca_len == 0 { &[] } else { unsafe { core::slice::from_raw_parts(ca, ca_len as usize) } };
    let result = crate::native_websocket::connect(pid, url, ca);
    if result < 0 { sys::debug_text(&error_message("WebSocket connect failed", result)); }
    result
}

unsafe extern "C" fn websocket_send(handle: u32, data: *const u8, len: u32) -> i32 {
    if len == 0 || len as usize > crate::native_websocket::MAX_SEND || data.is_null() {
        return invalid("invalid WebSocket send buffer");
    }
    let Some(pid) = prozess::eigene_pid() else { return invalid("WebSocket requires a process") };
    let data = unsafe { core::slice::from_raw_parts(data, len as usize) };
    let result = crate::native_websocket::send(pid, handle, data);
    if result < 0 { sys::debug_text(&error_message("WebSocket send failed", result)); }
    result
}

unsafe extern "C" fn websocket_receive(handle: u32, output: *mut u8, capacity: u32) -> i32 {
    if capacity == 0 || capacity as usize > crate::native_websocket::MAX_RECEIVE || output.is_null() {
        return invalid("invalid WebSocket receive buffer");
    }
    let Some(pid) = prozess::eigene_pid() else { return invalid("WebSocket requires a process") };
    let output = unsafe { core::slice::from_raw_parts_mut(output, capacity as usize) };
    let result = crate::native_websocket::receive(pid, handle, output);
    if result < 0 { sys::debug_text(&error_message("WebSocket receive failed", result)); }
    result
}

extern "C" fn websocket_close(handle: u32) -> i32 {
    let Some(pid) = prozess::eigene_pid() else { return invalid("WebSocket requires a process") };
    let result = crate::native_websocket::close(pid, handle);
    if result < 0 { sys::debug_text(&error_message("WebSocket close failed", result)); }
    result
}

unsafe extern "C" fn process_launch(
    path: *const u8, path_len: u32, arguments: *const u8, arguments_len: u32,
) -> i32 {
    let Ok(path) = (unsafe { utf8(path, path_len, 255) }) else { return INVALID_APP };
    let Ok(arguments) = (unsafe { utf8(arguments, arguments_len, 255) }) else { return INVALID_APP };
    if !path.starts_with('/') || !ist_app(path) || path.chars().any(char::is_control) {
        return invalid("process launch requires an absolute eapp path");
    }
    if prozess::eigene_pid().is_none() { return invalid("process launch requires a process"); }
    let result = starten(path, arguments);
    if result <= 0 { sys::debug_text(&error_message("process launch failed", result)); }
    result
}

extern "C" fn process_status(pid: u32) -> i32 {
    if prozess::eigene_pid().is_none() { return invalid("process status requires a process"); }
    let result = prozess::nativer_status(pid);
    if result < 0 && result != -36 {
        sys::debug_text(&error_message("process status failed", result));
    }
    result
}

extern "C" fn process_window_layer(foreground: u32) -> i32 {
    if foreground > 1 { return invalid("window layer must be 0 or 1"); }
    if sys::fensterebene(2, u32::MAX, foreground) == 0 {
        return invalid("could not change current window layer");
    }
    0
}

extern "C" fn process_close_window() -> i32 {
    if prozess::eigene_pid().is_none() {
        return invalid("closing a window requires a process");
    }
    sys::fenster_entfernen();
    0
}

extern "C" fn process_terminate_out_of_memory() -> ! {
    prozess::beende_selbst(prozess::Ende::SpeicherVoll)
}

#[cfg(feature = "hati-memory-stats")]
unsafe extern "C" fn process_memory(output: *mut ProcessMemory) -> i32 {
    if output.is_null() || !output.is_aligned() {
        return invalid("process memory requires an aligned output");
    }
    let Some((current, peak, stack, global, heap_current, heap_peak)) = prozess::eigene_heap_metriken() else {
        return invalid("process memory requires a process");
    };
    let (Ok(current_bytes), Ok(peak_bytes), Ok(stack_bytes)) =
        (u32::try_from(current), u32::try_from(peak), u32::try_from(stack)) else {
            return invalid("process memory counters exceed ABI limits");
        };
    let (Ok(private_heap_current_bytes), Ok(private_heap_peak_bytes)) =
        (u32::try_from(heap_current), u32::try_from(heap_peak)) else {
            return invalid("process memory counters exceed ABI limits");
        };
    let (receive_current, receive_peak) = crate::native_async_websocket::receive_buffer_stats();
    let (Ok(websocket_receive_current_bytes), Ok(websocket_receive_peak_bytes)) =
        (u32::try_from(receive_current), u32::try_from(receive_peak)) else {
            return invalid("WebSocket receive counters exceed ABI limits");
        };
    unsafe { output.write(ProcessMemory {
        current_bytes, peak_bytes, stack_bytes, global_heap: u32::from(global),
        private_heap_current_bytes, private_heap_peak_bytes,
        system_psram_free_bytes: u32::try_from(prozess::system_heap_frei()).unwrap_or(u32::MAX),
        system_internal_free_bytes: u32::try_from(prozess::intern_frei()).unwrap_or(u32::MAX),
        private_heap_reserve_uses: u32::try_from(sys::notreserve_benutzt()).unwrap_or(u32::MAX),
        websocket_receive_current_bytes, websocket_receive_peak_bytes,
    }); }
    0
}

extern "C" fn alloc(size: u32) -> *mut c_void {
    let pointer = sys::speicher_holen(size as usize).cast::<c_void>();
    if pointer.is_null() {
        prozess::speicher_fehler_loggen("native allocation", size as usize);
    }
    pointer
}

unsafe extern "C" fn free(pointer: *mut c_void) -> i32 {
    if pointer.is_null() {
        return 0;
    }
    // SAFETY: apps must pass allocations returned by this interface.
    if unsafe { sys::speicher_frei(pointer.cast()) } { 0 } else { invalid("invalid allocation") }
}

unsafe extern "C" fn log(pointer: *const u8, len: u32) -> i32 {
    match unsafe { utf8(pointer, len, MAX_TEXT) } {
        Ok(value) => {
            sys::debug_text(value);
            0
        }
        Err(code) => code,
    }
}

unsafe extern "C" fn font_load(name: *const u8, len: u32, output: *mut *mut c_void) -> i32 {
    if output.is_null() || !output.is_aligned() {
        return invalid("invalid font output");
    }
    unsafe { output.write(core::ptr::null_mut()) };
    let Ok(name) = (unsafe { utf8(name, len, 64) }).and_then(local_name) else { return INVALID_APP };
    let Some(pid) = prozess::eigene_pid() else { return invalid("font loading requires a process"); };
    let handle = match crate::native_font_cache::open(pid, name) {
        Ok(handle) => handle,
        Err(code) => {
            sys::debug_text(&error_message("could not load cached font", code));
            return code;
        }
    };
    unsafe { output.write(handle as usize as *mut c_void); }
    0
}

fn font_key(font: *const c_void) -> Result<(u32, u32), i32> {
    let pid = prozess::eigene_pid().ok_or_else(|| invalid("font access requires a process"))?;
    let id = u32::try_from(font as usize).ok().filter(|id| *id != 0)
        .ok_or_else(|| invalid("invalid font handle"))?;
    Ok((pid, id))
}

unsafe extern "C" fn font_draw(font: *const c_void, x: i32, y: i32, color: u32, text: *const u8, len: u32) -> i32 {
    if !(-32768..=32767).contains(&x) || !(-32768..=32767).contains(&y)
    {
        return invalid("invalid font or coordinates");
    }
    let (pid, id) = match font_key(font) { Ok(key) => key, Err(code) => return code };
    let Ok(text) = (unsafe { utf8(text, len, MAX_TEXT) }) else { return INVALID_APP };
    match crate::native_font_cache::with_font(pid, id, |font| font.draw(x, y, text, color & 0xFFFFFF, None)) {
        Ok(width) => width,
        Err(code) => {
            sys::debug_text(&error_message("font draw failed", code));
            code
        }
    }
}

unsafe extern "C" fn font_free(font: *mut c_void) {
    if !font.is_null() {
        let result = font_key(font).and_then(|(pid, id)| crate::native_font_cache::close(pid, id));
        if let Err(code) = result {
            sys::debug_text(&error_message("font release failed", code));
        }
    }
}

extern "C" fn clock_monotonic_ns() -> u64 {
    sys::zeit_ns()
}

extern "C" fn wall_clock_unix_seconds() -> i64 {
    crate::zeit::unix()
}

unsafe extern "C" fn wall_clock_local_seconds(utc: i64, output: *mut i64) -> i32 {
    if output.is_null() || !output.is_aligned() || !(-62_135_596_800..=253_402_300_799).contains(&utc) {
        return invalid("invalid local clock conversion");
    }
    unsafe { output.write(crate::zeit::lokal(utc)) };
    0
}

unsafe extern "C" fn font_measure(font: *const c_void, text: *const u8, len: u32) -> i32 {
    let (pid, id) = match font_key(font) { Ok(key) => key, Err(code) => return code };
    let Ok(text) = (unsafe { utf8(text, len, MAX_TEXT) }) else { return INVALID_APP };
    match crate::native_font_cache::with_font(pid, id, |font| font.measure(text)) {
        Ok(width) => width,
        Err(code) => {
            sys::debug_text(&error_message("font measurement failed", code));
            code
        }
    }
}

unsafe extern "C" fn font_draw_clipped(
    font: *const c_void, x: i32, y: i32, color: u32, text: *const u8, len: u32,
    clip_x: i32, clip_y: i32, clip_width: u32, clip_height: u32,
) -> i32 {
    if !(-32768..=32767).contains(&x) || !(-32768..=32767).contains(&y)
        || !(-32768..=32767).contains(&clip_x) || !(-32768..=32767).contains(&clip_y)
        || clip_width == 0 || clip_width > 32767 || clip_height == 0 || clip_height > 32767
    {
        return invalid("invalid clipped font draw");
    }
    let (pid, id) = match font_key(font) { Ok(key) => key, Err(code) => return code };
    let Ok(text) = (unsafe { utf8(text, len, MAX_TEXT) }) else { return INVALID_APP };
    let clip = Some((clip_x, clip_y, clip_width as i32, clip_height as i32));
    match crate::native_font_cache::with_font(pid, id, |font| font.draw(x, y, text, color & 0xFFFFFF, clip)) {
        Ok(width) => width,
        Err(code) => {
            sys::debug_text(&error_message("clipped font draw failed", code));
            code
        }
    }
}

unsafe extern "C" fn font_info(font: *const c_void, output: *mut FontInfo) -> i32 {
    if output.is_null() || !output.is_aligned() {
        return invalid("invalid font information output");
    }
    let (pid, id) = match font_key(font) { Ok(key) => key, Err(code) => return code };
    match crate::native_font_cache::with_font(pid, id, |font|
        Ok(FontInfo { size: u32::from(font.size), height: u32::from(font.height), format: font.format() }))
    {
        Ok(info) => { unsafe { output.write(info); } 0 }
        Err(code) => {
            sys::debug_text(&error_message("font information failed", code));
            code
        }
    }
}

unsafe extern "C" fn font_glyph(
    font: *const c_void, character: u32, info: *mut FontGlyph, pixels: *mut u8, capacity: u32, stride: u32,
) -> i32 {
    if info.is_null() || !info.is_aligned() || capacity > 65536
        || (capacity != 0 && pixels.is_null()) || (pixels.is_null() && stride != 0)
    {
        return invalid("invalid font glyph output");
    }
    let Some(character) = char::from_u32(character) else { return invalid("invalid font glyph character") };
    let (pid, id) = match font_key(font) { Ok(key) => key, Err(code) => return code };
    let font_name = crate::native_font_cache::name(pid, id)
        .map_or_else(|| format!("handle {id}"), |name| format!("\"{name}\" (handle {id})"));
    let output = if pixels.is_null() {
        None
    } else {
        Some((unsafe { core::slice::from_raw_parts_mut(pixels, capacity as usize) }, stride as usize))
    };
    match crate::native_font_cache::with_font(pid, id, |font| font.glyph_alpha(character, output)) {
        Ok(glyph) => {
            unsafe { info.write(FontGlyph {
                advance: glyph.advance, width: glyph.width, height: glyph.height, x: glyph.x, y: glyph.y,
            }) };
            0
        }
        Err(code) => {
            sys::debug_text(&error_message(
                &format!("native::font_glyph U+{:04X} from {font_name} failed", character as u32),
                code,
            ));
            code
        }
    }
}

fn https_status(result: Result<(), i32>) -> i32 {
    match result {
        Ok(()) => 0,
        Err(code) => {
            if code != crate::native_ipc::EMPTY {
                sys::debug_text(&error_message("HTTPS listener operation failed", code));
            }
            code
        }
    }
}

unsafe fn https_bytes<'a>(pointer: *const u8, len: u32, limit: usize) -> Result<&'a [u8], i32> {
    if len as usize > limit || (len != 0 && pointer.is_null()) {
        return Err(invalid("invalid HTTPS listener buffer"));
    }
    if len == 0 { return Ok(&[]); }
    Ok(unsafe { core::slice::from_raw_parts(pointer, len as usize) })
}

unsafe extern "C" fn https_start(headers: *const u8, len: u32) -> i32 {
    let result = (|| {
        let headers = unsafe { https_bytes(headers, len, crate::native_https::MAX_RESPONSE_METADATA) }?;
        crate::native_https::start_listener(ipc_pid()?, headers)
    })();
    match result {
        Ok(handle) => handle as i32,
        Err(code) => {
            https_status(Err(code))
        }
    }
}

extern "C" fn https_stop(handle: u32) -> i32 {
    https_status(ipc_pid().and_then(|pid| crate::native_https::stop_listener(pid, handle)))
}

unsafe extern "C" fn https_claim(handle: u32, output: *mut crate::native_https::RequestInfo) -> i32 {
    if output.is_null() || !output.is_aligned() { return invalid("invalid HTTPS request output"); }
    unsafe { output.write(crate::native_https::RequestInfo::default()) };
    https_status((|| {
        let request = crate::native_https::BROKER.claim(ipc_pid()?, handle)?;
        unsafe { output.write(request) };
        Ok(())
    })())
}

unsafe extern "C" fn https_read(handle: u32, id: u32, offset: u32, data: *mut u8, capacity: u32) -> i32 {
    if capacity as usize > crate::native_https::MAX_CHUNK || (capacity != 0 && data.is_null()) {
        return invalid("invalid HTTPS request buffer");
    }
    let data = if capacity == 0 { &mut [] } else { unsafe { core::slice::from_raw_parts_mut(data, capacity as usize) } };
    match ipc_pid().and_then(|pid| crate::native_https::BROKER.read(pid, handle, id, offset as usize, data)) {
        Ok(size) => size as i32,
        Err(code) => https_status(Err(code)),
    }
}

unsafe extern "C" fn https_begin_response(
    handle: u32, id: u32, status: u32, metadata: *const u8, len: u32, body_len: u32,
) -> i32 {
    https_status((|| {
        let status = u16::try_from(status).map_err(|_| INVALID_APP)?;
        let metadata = unsafe { https_bytes(metadata, len, crate::native_https::MAX_RESPONSE_METADATA) }?;
        crate::native_https::BROKER.begin_http_response(ipc_pid()?, handle, id, status, metadata, body_len as usize)
    })())
}

unsafe extern "C" fn https_write_response(handle: u32, id: u32, offset: u32, data: *const u8, len: u32) -> i32 {
    https_status((|| {
        let data = unsafe { https_bytes(data, len, crate::native_https::MAX_CHUNK) }?;
        crate::native_https::BROKER.write_response(ipc_pid()?, handle, id, offset as usize, data)
    })())
}

extern "C" fn https_finish_response(handle: u32, id: u32) -> i32 {
    https_status(ipc_pid().and_then(|pid| crate::native_https::BROKER.finish_response(pid, handle, id)))
}

extern "C" fn https_accept_body(handle: u32, id: u32) -> i32 {
    https_status(ipc_pid().and_then(|pid| crate::native_https::BROKER.accept_body(pid, handle, id)))
}

unsafe extern "C" fn https_begin_stream(
    handle: u32, id: u32, status: u32, metadata: *const u8, len: u32, body_len: u32,
) -> i32 {
    https_status((|| {
        let status = u16::try_from(status).map_err(|_| INVALID_APP)?;
        let metadata = unsafe { https_bytes(metadata, len, crate::native_https::MAX_RESPONSE_METADATA) }?;
        crate::native_https::BROKER.begin_stream(ipc_pid()?, handle, id, status, metadata, body_len as usize)
    })())
}

unsafe extern "C" fn https_write_stream(handle: u32, id: u32, offset: u32, data: *const u8, len: u32) -> i32 {
    let result = (|| {
        let data = unsafe { https_bytes(data, len, crate::native_https::MAX_CHUNK) }?;
        crate::native_https::BROKER.write_stream(ipc_pid()?, handle, id, offset as usize, data)
    })();
    if result == Err(crate::native_ipc::BUSY) { return crate::native_ipc::BUSY; }
    https_status(result)
}

extern "C" fn https_finish_stream(handle: u32, id: u32) -> i32 {
    https_status(ipc_pid().and_then(|pid| crate::native_https::BROKER.finish_stream(pid, handle, id)))
}

extern "C" fn https_abort_stream(handle: u32, id: u32) -> i32 {
    https_status(ipc_pid().and_then(|pid| crate::native_https::BROKER.abort_stream(pid, handle, id)))
}

fn ipc_status(operation: &str, result: Result<(), i32>) -> i32 {
    match result {
        Ok(()) => 0,
        Err(code) => {
            if code != crate::native_ipc::EMPTY {
                sys::debug_text(&error_message(operation, code));
            }
            code
        }
    }
}

fn ipc_pid() -> Result<u32, i32> {
    prozess::eigene_pid().ok_or(INVALID_APP)
}

unsafe fn ipc_data<'a>(pointer: *const u8, len: u32) -> Result<&'a [u8], i32> {
    if len as usize > crate::native_ipc::MAX_PAYLOAD || (pointer.is_null() && len != 0) {
        return Err(invalid("invalid IPC payload"));
    }
    if len == 0 { return Ok(&[]); }
    Ok(unsafe { core::slice::from_raw_parts(pointer, len as usize) })
}

unsafe extern "C" fn ipc_publish(name: *const u8, len: u32, version: u32) -> i32 {
    let operation = unsafe { utf8(name, len, crate::native_ipc::MAX_NAME) }.map_or_else(
        |_| format!("native::ipc_publish version={version}"),
        |name| format!("native::ipc_publish service=\"{name}\" version={version}"),
    );
    ipc_status(&operation, (|| {
        let name = unsafe { utf8(name, len, crate::native_ipc::MAX_NAME) }?;
        crate::native_ipc::publish(ipc_pid()?, name, version)
    })())
}

extern "C" fn ipc_unpublish() -> i32 {
    ipc_status("native::ipc_unpublish", (|| {
        crate::native_ipc::unpublish(ipc_pid()?)
    })())
}

unsafe extern "C" fn ipc_discover(name: *const u8, len: u32, version: u32, output: *mut u32) -> i32 {
    if output.is_null() || !output.is_aligned() { return invalid("invalid IPC peer output"); }
    unsafe { output.write(0) };
    let operation = unsafe { utf8(name, len, crate::native_ipc::MAX_NAME) }.map_or_else(
        |_| format!("native::ipc_discover version={version}"),
        |name| format!("native::ipc_discover service=\"{name}\" version={version}"),
    );
    ipc_status(&operation, (|| {
        let name = unsafe { utf8(name, len, crate::native_ipc::MAX_NAME) }?;
        let peer = crate::native_ipc::discover(name, version)?;
        unsafe { output.write(peer) };
        Ok(())
    })())
}

unsafe extern "C" fn ipc_request(peer: u32, id: u32, timeout_ms: u32, data: *const u8, len: u32) -> i32 {
    ipc_status(&format!("native::ipc_request peer={peer} request={id} timeout_ms={timeout_ms} bytes={len}"), (|| {
        let data = unsafe { ipc_data(data, len) }?;
        crate::native_ipc::request(ipc_pid()?, peer, id, timeout_ms, sys::zeit_ns(), data)
    })())
}

unsafe extern "C" fn ipc_reply(peer: u32, id: u32, data: *const u8, len: u32) -> i32 {
    ipc_status(&format!("native::ipc_reply peer={peer} request={id} bytes={len}"), (|| {
        let data = unsafe { ipc_data(data, len) }?;
        crate::native_ipc::reply(ipc_pid()?, peer, id, sys::zeit_ns(), data)
    })())
}

unsafe extern "C" fn ipc_event(peer: u32, data: *const u8, len: u32) -> i32 {
    ipc_status(&format!("native::ipc_event peer={peer} bytes={len}"), (|| {
        let data = unsafe { ipc_data(data, len) }?;
        crate::native_ipc::event(ipc_pid()?, peer, data)
    })())
}

unsafe extern "C" fn ipc_receive(info: *mut crate::native_ipc::MessageInfo, data: *mut u8, capacity: u32) -> i32 {
    if info.is_null() || !info.is_aligned() || capacity as usize > crate::native_ipc::MAX_PAYLOAD
        || (data.is_null() && capacity != 0)
    {
        return invalid("invalid IPC receive output");
    }
    unsafe { info.write(crate::native_ipc::MessageInfo::default()) };
    let data = if capacity == 0 { &mut [] } else { unsafe { core::slice::from_raw_parts_mut(data, capacity as usize) } };
    ipc_status(&format!("native::ipc_receive capacity={capacity}"), (|| {
        let message = crate::native_ipc::receive(ipc_pid()?, sys::zeit_ns(), data)?;
        unsafe { info.write(message) };
        Ok(())
    })())
}

extern "C" fn ipc_cancel(id: u32) -> i32 {
    ipc_status(&format!("native::ipc_cancel request={id}"), ipc_pid().and_then(|pid| crate::native_ipc::cancel(pid, id)))
}

extern "C" fn ipc_watch(peer: u32) -> i32 {
    ipc_status(&format!("native::ipc_watch peer={peer}"), ipc_pid().and_then(|pid| crate::native_ipc::watch(pid, peer)))
}

extern "C" fn ipc_unwatch(peer: u32) -> i32 {
    ipc_status(&format!("native::ipc_unwatch peer={peer}"), ipc_pid().and_then(|pid| crate::native_ipc::unwatch(pid, peer)))
}

extern "C" fn ipc_enable_event_wake() -> i32 {
    ipc_status("native::ipc_enable_event_wake", ipc_pid().and_then(crate::native_ipc::enable_event_wake))
}

extern "C" fn ipc_wait_ready(timeout_ms: u32) -> i32 {
    match ipc_pid().and_then(|pid| sys::natives_ipc_warten(pid, timeout_ms)) {
        Ok(ready) => i32::from(ready),
        Err(code) => code,
    }
}

unsafe extern "C" fn get_interface(id: u32, version: u32, output: *mut *const c_void) -> i32 {
    if output.is_null() || !output.is_aligned() {
        return invalid("invalid capability output");
    }
    unsafe { output.write(core::ptr::null()) };
    let interface = match (id, version) {
        (CAP_CLOCK, 1) => core::ptr::from_ref(&CLOCK).cast(),
        (CAP_CLOCK, 2) => core::ptr::from_ref(&CLOCK_V2).cast(),
        (CAP_FONT_METRICS, 1) => core::ptr::from_ref(&FONT_METRICS).cast(),
        (CAP_FONT_METRICS, 2) => core::ptr::from_ref(&FONT_METRICS_V2).cast(),
        (CAP_IPC, 1) => core::ptr::from_ref(&IPC).cast(),
        (CAP_IPC, 2) => core::ptr::from_ref(&IPC_V2).cast(),
        (CAP_IPC, 3) => core::ptr::from_ref(&IPC_V3).cast(),
        (CAP_IPC, 4) => core::ptr::from_ref(&IPC_V4).cast(),
        (CAP_WALL_CLOCK, 1) => core::ptr::from_ref(&WALL_CLOCK).cast(),
        (CAP_ATOMIC_STORAGE, 1) => core::ptr::from_ref(&ATOMIC_STORAGE).cast(),
        (CAP_HATI_CACHE, 1) => core::ptr::from_ref(&HATI_CACHE).cast(),
        (CAP_HATI_EXPORT, 1) if crate::native_sd_media::available() => core::ptr::from_ref(&HATI_EXPORT).cast(),
        (CAP_SD_MEDIA, 1) if crate::native_sd_media::available() => core::ptr::from_ref(&SD_MEDIA).cast(),
        (CAP_SD_MEDIA, 2) if crate::native_sd_media::available() => core::ptr::from_ref(&SD_MEDIA_V2).cast(),
        (CAP_NAMED_STORAGE, 1) => core::ptr::from_ref(&NAMED_STORAGE).cast(),
        (CAP_NAMED_SETTINGS, 1) => core::ptr::from_ref(&NAMED_SETTINGS).cast(),
        (CAP_DEVICE, 1) => core::ptr::from_ref(&DEVICE).cast(),
        (CAP_RGB565, 1) => core::ptr::from_ref(&RGB565).cast(),
        (CAP_RGB565, 2) => core::ptr::from_ref(&RGB565_V2).cast(),
        (CAP_RGB565, 3) => core::ptr::from_ref(&RGB565_V3).cast(),
        (CAP_AUDIO, 2) => core::ptr::from_ref(&AUDIO).cast(),
        (CAP_AUDIO, 3) => core::ptr::from_ref(&AUDIO_V3).cast(),
        (CAP_AUDIO, 4) => core::ptr::from_ref(&AUDIO_V4).cast(),
        (CAP_PARTIAL_REDRAW, 1) => core::ptr::from_ref(&PARTIAL_REDRAW).cast(),
        (CAP_PARTIAL_REDRAW, 2) => core::ptr::from_ref(&PARTIAL_REDRAW_V2).cast(),
        (CAP_IMAGE_BUFFER, 1) => core::ptr::from_ref(&IMAGE_BUFFER).cast(),
        (CAP_HARDWARE_JPEG, 1) if crate::native_jpeg::available() => core::ptr::from_ref(&HARDWARE_JPEG).cast(),
        (CAP_FRAME_COPY_BENCHMARK, 1) if crate::native_frame_copy::available() =>
            core::ptr::from_ref(&FRAME_COPY_BENCHMARK).cast(),
        (crate::native_scanout::CAPABILITY, 1) if crate::native_scanout::available() =>
            core::ptr::from_ref(&crate::native_scanout::INTERFACE).cast(),
        (CAP_PROCESS, 1) => core::ptr::from_ref(&PROCESS).cast(),
        (CAP_PROCESS, 2) => core::ptr::from_ref(&PROCESS_V2).cast(),
        #[cfg(feature = "hati-memory-stats")]
        (CAP_PROCESS, 3) => core::ptr::from_ref(&PROCESS_V3).cast(),
        (CAP_PROCESS, 4) => core::ptr::from_ref(&PROCESS_V4).cast(),
        (CAP_TEXT_WEBSOCKET, 1) => core::ptr::from_ref(&TEXT_WEBSOCKET).cast(),
        (CAP_TEXT_WEBSOCKET, 2) if crate::native_async_websocket::available() =>
            core::ptr::from_ref(&ASYNC_TEXT_WEBSOCKET).cast(),
        (CAP_TEXT_WEBSOCKET, 3) if crate::native_async_websocket::available() =>
            core::ptr::from_ref(&EXCLUSIVE_ASYNC_TEXT_WEBSOCKET).cast(),
        (CAP_TEXT_WEBSOCKET, 4) if crate::native_async_websocket::available() =>
            core::ptr::from_ref(&BOUNDED_ASYNC_TEXT_WEBSOCKET).cast(),
        (CAP_TEXT_WEBSOCKET, 5) if crate::native_async_websocket::available() =>
            core::ptr::from_ref(&RESIZABLE_ASYNC_TEXT_WEBSOCKET).cast(),
        (CAP_TEXT_WEBSOCKET, 6) if crate::native_async_websocket::available() =>
            core::ptr::from_ref(&STREAMING_ASYNC_TEXT_WEBSOCKET).cast(),
        (CAP_AUTHENTICATED_GET, 1) => core::ptr::from_ref(&AUTHENTICATED_GET).cast(),
        (CAP_AUTHENTICATED_GET, 2) if crate::native_async_http::available() =>
            core::ptr::from_ref(&ASYNC_AUTHENTICATED_GET).cast(),
        (CAP_AUTHENTICATED_GET, 3) if crate::native_stream_http::available() =>
            core::ptr::from_ref(&STREAM_AUTHENTICATED_GET).cast(),
        (CAP_AUTHENTICATED_GET, 4) if crate::native_stream_http::public_available() =>
            core::ptr::from_ref(&STREAM_PUBLIC_GET).cast(),
        (CAP_AUTHENTICATED_GET, 5) if crate::native_stream_http::public_available() =>
            core::ptr::from_ref(&LARGE_STREAM_GET).cast(),
        (CAP_HTTPS_LISTENER, 1) if crate::native_https::available() => core::ptr::from_ref(&HTTPS_LISTENER).cast(),
        (CAP_HTTPS_LISTENER, 2) if crate::native_https::streaming_available() =>
            core::ptr::from_ref(&STREAMING_HTTPS_LISTENER).cast(),
        (CAP_HTTPS_LISTENER, 3) if crate::native_https::streaming_available() =>
            core::ptr::from_ref(&RESPONSE_STREAMING_HTTPS_LISTENER).cast(),
        _ => {
            sys::debug_text(&error_message(
                &format!("capability discovery id={id} version={version} failed"),
                UNSUPPORTED,
            ));
            return UNSUPPORTED;
        }
    };
    unsafe { output.write(interface) };
    0
}

#[cfg(test)]
mod tests {
    fn read_large_runner_image() {
        let owner = crate::prozess::eigene_pid().unwrap();
        let image = super::RunnerImage::read("/runner-image-test/large.eapp").unwrap();
        assert_eq!(image.bytes().len(), 384 * 1024);
        assert!(image.bytes().iter().all(|&byte| byte == 0x5a));
        assert_eq!(crate::native_image_buffer::bytes(owner), 384 * 1024);
        assert!(!crate::prozess::ende_angefordert());
        drop(image);
        assert_eq!(crate::native_image_buffer::bytes(owner), 0);
        assert!(super::RunnerImage::read("/runner-image-test/missing.eapp").is_err());
        assert_eq!(crate::native_image_buffer::bytes(owner), 0);
    }

    #[test]
    fn runner_reads_large_image_outside_small_process_arena() {
        use std::time::{Duration, Instant};

        static ENTRY: crate::ProgrammEintrag = crate::ProgrammEintrag {
            name: "runner-image-test", heap_kb: 32, bild_kb: 0, stapel_kb: 32,
            start: read_large_runner_image,
        };
        crate::init(&crate::PC, &[]);
        let root = std::env::temp_dir().join(format!("esp32os-runner-image-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("large.eapp"), vec![0x5a; 384 * 1024]).unwrap();
        crate::datei::einhaengen("/runner-image-test", &root);
        let pid = crate::prozess::starte_mit_reservierung(
            &ENTRY, "", crate::native_image::MemoryRequirements::new(32, 32).unwrap(),
        ).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let result = loop {
            crate::aufraeumen();
            if let Some(result) = crate::ende_von(pid) { break result; }
            assert!(Instant::now() < deadline, "runner image test did not finish");
            std::thread::sleep(Duration::from_millis(1));
        };
        std::fs::remove_file(root.join("large.eapp")).unwrap();
        std::fs::remove_dir(&root).unwrap();
        assert_eq!(result, crate::Ende::Normal);
    }

    #[test]
    fn native_error_messages_explain_failures_with_codes() {
        for (operation, code, expected) in [
            ("SD media operation failed", -44,
                "Native app: SD media operation failed: media exceeds the supported file size or folder entry limit (-44)"),
            ("font glyph failed", -5, "Native app: font glyph failed: requested resource not found (-5)"),
            ("device write failed", -34, "Native app: device write failed: operation not supported (-34)"),
            ("storage claim failed", -30, "Native app: storage claim failed: not enough memory (-30)"),
            ("settings write failed", -41,
                "Native app: settings write failed: data saved, but temporary-file cleanup failed (-41)"),
            ("IPC operation failed", -999, "Native app: IPC operation failed: unrecognized native error (-999)"),
        ] {
            assert_eq!(super::error_message(operation, code), expected);
        }
    }

    #[test]
    fn readable_sd_media_errors_preserve_api_results() {
        assert_eq!(super::sd_media_status(Err(-44)), -44);
        assert_eq!(super::sd_media_status(Ok(123)), 123);
    }

    #[test]
    fn shared_heap_only_selects_the_real_native_runner() {
        assert_eq!(super::global_heap(&super::RUNNER), cfg!(feature = "native-global-heap"));
        let copy = crate::ProgrammEintrag { ..super::RUNNER };
        assert!(!super::global_heap(&copy));
    }

    #[test]
    fn audio_rejects_click_without_a_process() {
        assert!(super::audio_click() < 0);
        assert!(super::audio_switch_click() < 0);
        assert!(super::audio_knock() < 0);
    }

    #[test]
    fn retired_audio_interface_is_not_exposed() {
        let mut output = core::ptr::null();
        assert_eq!(unsafe { super::get_interface(super::CAP_AUDIO, 1, &mut output) }, super::UNSUPPORTED);
        assert!(output.is_null());
    }

    #[test]
    fn glyph_interface_is_versioned_and_rejects_invalid_outputs() {
        let mut output = core::ptr::null();
        assert_eq!(unsafe { super::get_interface(super::CAP_FONT_METRICS, 2, &mut output) }, 0);
        let table = unsafe { &*output.cast::<super::FontMetricsInterfaceV2>() };
        assert_eq!(table.base.version, 2);
        assert_eq!(table.base.struct_size as usize, core::mem::size_of::<super::FontMetricsInterfaceV2>());
        let mut glyph = super::FontGlyph { advance: 0, width: 0, height: 0, x: 0, y: 0 };
        assert_eq!(unsafe { (table.glyph)(core::ptr::null(), 0x110000, &mut glyph, core::ptr::null_mut(), 0, 0) }, super::INVALID_APP);
        assert_eq!(unsafe { (table.glyph)(core::ptr::null(), 65, &mut glyph, core::ptr::null_mut(), 1, 0) }, super::INVALID_APP);
    }

    #[test]
    fn executable_accounting_tracks_aligned_lifetime() {
        let before = super::executable_psram_bytes();
        let first = super::Executable::new(1, 129);
        let second = super::Executable::new(2, 128);
        assert_eq!(super::executable_psram_bytes(), before + 384);
        drop(first);
        assert_eq!(super::executable_psram_bytes(), before + 128);
        drop(second);
        assert_eq!(super::executable_psram_bytes(), before);
    }
    use super::*;

    #[test]
    fn temporary_media_is_not_exposed_before_isolation_is_ready() {
        let mut output: *const c_void = core::ptr::NonNull::<u8>::dangling().as_ptr().cast();
        assert_eq!(unsafe { get_interface(esp32os_app::CAP_TEMP_MEDIA, 1, &mut output) }, UNSUPPORTED);
        assert!(output.is_null());
    }

    #[test]
    fn runner_display_name_is_only_the_executable_basename() {
        assert_eq!(anzeigename(&RUNNER, "/sys/apps/hati-services.eapp\0private arguments"), Some("hati-services.eapp"));
        assert_eq!(anzeigename(&RUNNER, "/sd0/1/apps/hati-admin.EAPP\0"), Some("hati-admin.EAPP"));
        assert_eq!(anzeigename(&RUNNER, "/sys/apps/ä.eapp\0secret"), Some("ä.eapp"));
        assert_eq!(anzeigename(&RUNNER, "/sys/apps/\0secret"), None);
        assert_eq!(anzeigename(&RUNNER, "/sys/apps/app.eapp"), None);
        let other = crate::ProgrammEintrag { name: "native-app", heap_kb: 64, bild_kb: 0, stapel_kb: 64, start: programm };
        assert_eq!(anzeigename(&other, "/sys/apps/app.eapp\0secret"), None);
    }

    #[test]
    fn app_suffix_and_local_file_names() {
        assert!(ist_app("/sys/apps/Hello.EAPP"));
        assert!(!ist_app("/sys/apps/hello.eapp/data"));
        assert_eq!(local_name("state.bin"), Ok("state.bin"));
        for value in ["", ".", "..", "../state", "/sys/settings", "a\\b", "C:state", "a\nb"] {
            assert!(local_name(value).is_err(), "{value:?}");
        }
        assert!(local_name(&"a".repeat(65)).is_err());
    }
}
