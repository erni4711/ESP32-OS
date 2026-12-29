//! ABI-1 layout, matching `include/esp32os_app.h`.

use core::ffi::c_void;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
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
    pub redraw: unsafe extern "C" fn(u32) -> i32,
    pub rectangle: unsafe extern "C" fn(i32, i32, u32, u32, u32) -> i32,
    pub text: unsafe extern "C" fn(i32, i32, u32, *const u8, u32) -> i32,
    pub button: unsafe extern "C" fn(i32, i32, u32, u32, u32, u32) -> i32,
    pub event: unsafe extern "C" fn(u32, *mut Event) -> i32,
    pub file_read: unsafe extern "C" fn(*const u8, u32, u32, *mut u8, u32) -> i32,
    pub file_write: unsafe extern "C" fn(*const u8, u32, *const u8, u32) -> i32,
    pub alloc: unsafe extern "C" fn(u32) -> *mut c_void,
    pub free: unsafe extern "C" fn(*mut c_void) -> i32,
    pub log: unsafe extern "C" fn(*const u8, u32) -> i32,
}

#[repr(C)]
pub struct FontExtension {
    pub base: Api,
    pub font_load: unsafe extern "C" fn(*const u8, u32, *mut *mut c_void) -> i32,
    pub font_draw: unsafe extern "C" fn(*const c_void, i32, i32, u32, *const u8, u32) -> i32,
    pub font_free: unsafe extern "C" fn(*mut c_void),
}

#[repr(C)]
pub struct DiscoveryExtension {
    pub font: FontExtension,
    pub get_interface: unsafe extern "C" fn(u32, u32, *mut *const c_void) -> i32,
}

#[repr(C)]
pub struct ClockV1 {
    pub version: u32,
    pub struct_size: u32,
    pub monotonic_ns: unsafe extern "C" fn() -> u64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct ScanoutInfo {
    pub width: u32,
    pub height: u32,
    pub physical_width: u32,
    pub physical_height: u32,
    pub stride: u32,
    pub bytes: u32,
    pub alignment: u32,
    pub buffers: u32,
    pub format: u32,
    pub orientation: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct ScanoutLease {
    pub address: usize,
    pub id: u32,
    pub generation: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScanoutMetrics {
    pub cache_us: u32,
    pub submit_us: u32,
    pub confirmed_us: u32,
}

#[repr(C)]
pub struct ScanoutV1 {
    pub version: u32,
    pub struct_size: u32,
    pub query: unsafe extern "C" fn(*mut ScanoutInfo) -> i32,
    pub enter: unsafe extern "C" fn() -> i32,
    pub acquire: unsafe extern "C" fn(*mut ScanoutLease) -> i32,
    pub present: unsafe extern "C" fn(u32, u32, *mut ScanoutMetrics) -> i32,
    pub cancel: unsafe extern "C" fn(u32, u32) -> i32,
    pub leave: unsafe extern "C" fn() -> i32,
    pub pointer: unsafe extern "C" fn(*mut Event) -> i32,
}

#[repr(C)]
pub struct ImageBufferV1 {
    pub version: u32,
    pub struct_size: u32,
    pub allocate: unsafe extern "C" fn(u32) -> *mut c_void,
    pub release: unsafe extern "C" fn(*mut c_void) -> i32,
}

#[repr(C)]
pub struct HardwareJpegV1 {
    pub version: u32,
    pub struct_size: u32,
    pub decode: unsafe extern "C" fn(*const u8, u32, *mut u32, u32, u32, u32) -> i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameCopyTimings {
    pub width: u32,
    pub height: u32,
    pub bytes: u32,
    pub samples: u32,
    pub verified_copies: u32,
    pub copy_us: [u32; 3],
    pub cache_us: [u32; 3],
    pub ready_us: [u32; 3],
}

#[repr(C)]
pub struct FrameCopyBenchmarkV1 {
    pub version: u32,
    pub struct_size: u32,
    pub measure: unsafe extern "C" fn(u32, *mut FrameCopyTimings) -> i32,
}

#[repr(C)]
pub struct ClockV2 {
    pub version: u32,
    pub struct_size: u32,
    pub monotonic_ns: unsafe extern "C" fn() -> u64,
    pub sleep_ms: unsafe extern "C" fn(u32) -> i32,
}

#[repr(C)]
pub struct TextWebSocketV1 {
    pub version: u32,
    pub struct_size: u32,
    pub connect: unsafe extern "C" fn(*const u8, u32, *const u8, u32) -> i32,
    pub send: unsafe extern "C" fn(u32, *const u8, u32) -> i32,
    pub receive: unsafe extern "C" fn(u32, *mut u8, u32) -> i32,
    pub close: unsafe extern "C" fn(u32) -> i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AsyncWebSocketInfo {
    pub phase: u32,
    pub error: i32,
    pub send_phase: u32,
    pub send_error: i32,
    pub receive_length: u32,
    pub worker_running: u32,
}

#[repr(C)]
pub struct TextWebSocketV2 {
    pub version: u32,
    pub struct_size: u32,
    pub start: unsafe extern "C" fn(*const u8, u32, *const u8, u32, u32) -> i32,
    pub poll: unsafe extern "C" fn(u32, *mut AsyncWebSocketInfo) -> i32,
    pub send: unsafe extern "C" fn(u32, *const u8, u32, u32) -> i32,
    pub take_send_result: unsafe extern "C" fn(u32) -> i32,
    pub receive: unsafe extern "C" fn(u32, *mut u8, u32) -> i32,
    pub close: unsafe extern "C" fn(u32) -> i32,
    pub release: unsafe extern "C" fn(u32) -> i32,
}

#[repr(C)]
pub struct TextWebSocketV3 {
    pub base: TextWebSocketV2,
    pub start_exclusive: unsafe extern "C" fn(*const u8, u32, *const u8, u32, *const u8, u32, u32) -> i32,
}

#[repr(C)]
pub struct TextWebSocketV4 {
    pub base: TextWebSocketV3,
    pub start_bounded: unsafe extern "C" fn(*const u8, u32, *const u8, u32, *const u8, u32, u32, u32) -> i32,
    pub receive_part: unsafe extern "C" fn(u32, u32, *mut u8, u32) -> i32,
    pub acknowledge: unsafe extern "C" fn(u32) -> i32,
}

#[repr(C)]
pub struct TextWebSocketV5 {
    pub base: TextWebSocketV4,
    pub resize_receive: unsafe extern "C" fn(u32, u32) -> i32,
}

#[repr(C)]
pub struct TextWebSocketV6 {
    pub base: TextWebSocketV5,
    pub start_stream: unsafe extern "C" fn(*const u8, u32, *const u8, u32, *const u8, u32, u32) -> i32,
    pub receive_chunk: unsafe extern "C" fn(u32, *mut u8, u32, *mut u32) -> i32,
    pub set_streaming: unsafe extern "C" fn(u32, u32) -> i32,
}

#[repr(C)]
pub struct AuthenticatedGetV1 {
    pub version: u32,
    pub struct_size: u32,
    pub get: unsafe extern "C" fn(*const u8, u32, *const u8, u32, *const u8, u32, u32, *mut u8, u32, *mut u32) -> i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AsyncHttpInfo {
    pub phase: u32,
    pub http_status: u32,
    pub length: u32,
    pub error: i32,
    pub worker_running: u32,
}

#[repr(C)]
pub struct AuthenticatedGetV2 {
    pub version: u32,
    pub struct_size: u32,
    pub start: unsafe extern "C" fn(*const u8, u32, *const u8, u32, *const u8, u32, u32, u32, u32) -> i32,
    pub poll: unsafe extern "C" fn(u32, *mut AsyncHttpInfo) -> i32,
    pub read: unsafe extern "C" fn(u32, u32, *mut u8, u32) -> i32,
    pub cancel: unsafe extern "C" fn(u32) -> i32,
    pub release: unsafe extern "C" fn(u32) -> i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StreamHttpInfo {
    pub phase: u32,
    pub http_status: u32,
    pub available: u32,
    pub error: i32,
    pub worker_running: u32,
}

#[repr(C)]
pub struct AuthenticatedGetV3 {
    pub version: u32,
    pub struct_size: u32,
    pub start: unsafe extern "C" fn(*const u8, u32, *const u8, u32, *const u8, u32, u32, u32, u32) -> i32,
    pub poll: unsafe extern "C" fn(u32, *mut StreamHttpInfo) -> i32,
    pub read: unsafe extern "C" fn(u32, *mut u8, u32) -> i32,
    pub cancel: unsafe extern "C" fn(u32) -> i32,
    pub release: unsafe extern "C" fn(u32) -> i32,
}

#[repr(C)]
pub struct AuthenticatedGetV4 {
    pub base: AuthenticatedGetV3,
    pub start_public: unsafe extern "C" fn(*const u8, u32, *const u8, u32, u32, u32, u32) -> i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HttpsRequest {
    pub id: u32,
    pub length: u32,
}

#[repr(C)]
pub struct HttpsListenerV1 {
    pub version: u32,
    pub struct_size: u32,
    pub start: unsafe extern "C" fn(*const u8, u32) -> i32,
    pub stop: unsafe extern "C" fn(u32) -> i32,
    pub claim: unsafe extern "C" fn(u32, *mut HttpsRequest) -> i32,
    pub read: unsafe extern "C" fn(u32, u32, u32, *mut u8, u32) -> i32,
    pub begin_response: unsafe extern "C" fn(u32, u32, u32, *const u8, u32, u32) -> i32,
    pub write_response: unsafe extern "C" fn(u32, u32, u32, *const u8, u32) -> i32,
    pub finish_response: unsafe extern "C" fn(u32, u32) -> i32,
}

#[repr(C)]
pub struct HttpsListenerV2 {
    pub base: HttpsListenerV1,
    pub accept_body: unsafe extern "C" fn(u32, u32) -> i32,
}

#[repr(C)]
pub struct HttpsListenerV3 {
    pub base: HttpsListenerV2,
    pub begin_stream: unsafe extern "C" fn(u32, u32, u32, *const u8, u32, u32) -> i32,
    pub write_stream: unsafe extern "C" fn(u32, u32, u32, *const u8, u32) -> i32,
    pub finish_stream: unsafe extern "C" fn(u32, u32) -> i32,
    pub abort_stream: unsafe extern "C" fn(u32, u32) -> i32,
}

#[repr(C)]
pub struct WallClockV1 {
    pub version: u32,
    pub struct_size: u32,
    pub unix_seconds: unsafe extern "C" fn() -> i64,
    pub local_seconds: unsafe extern "C" fn(i64, *mut i64) -> i32,
}

#[repr(C)]
pub struct AtomicStorageV1 {
    pub version: u32,
    pub struct_size: u32,
    pub read: unsafe extern "C" fn(*const u8, u32, u32, *mut u8, u32) -> i32,
    pub replace: unsafe extern "C" fn(*const u8, u32, *const u8, u32) -> i32,
}

#[repr(C)]
pub struct HatiCacheV1 {
    pub version: u32,
    pub struct_size: u32,
    pub claim: unsafe extern "C" fn() -> i32,
    pub release: unsafe extern "C" fn(u32) -> i32,
    pub read: unsafe extern "C" fn(u32, *const u8, u32, u32, *mut u8, u32) -> i32,
    pub reset: unsafe extern "C" fn(u32, *const u8, u32) -> i32,
    pub append: unsafe extern "C" fn(u32, *const u8, u32, u32, *const u8, u32) -> i32,
    pub manifest: unsafe extern "C" fn(u32, *const u8, u32) -> i32,
}

#[repr(C)]
pub struct HatiExportV1 {
    pub version: u32,
    pub struct_size: u32,
    pub begin: unsafe extern "C" fn() -> i32,
    pub append: unsafe extern "C" fn(u32, u32, *const u8, u32) -> i32,
    pub finish: unsafe extern "C" fn(u32) -> i32,
    pub abort: unsafe extern "C" fn(u32) -> i32,
}

#[repr(C)]
pub struct SdMediaV1 {
    pub version: u32,
    pub struct_size: u32,
    pub open: unsafe extern "C" fn(*const u8, u32) -> i32,
    pub count: unsafe extern "C" fn(u32) -> i32,
    pub name: unsafe extern "C" fn(u32, u32, *mut u8, u32) -> i32,
    pub read: unsafe extern "C" fn(u32, u32, u32, *mut u8, u32) -> i32,
    pub close: unsafe extern "C" fn(u32) -> i32,
}

#[repr(C)]
pub struct SdMediaV2 {
    pub base: SdMediaV1,
    pub open_directories: unsafe extern "C" fn(*const u8, u32) -> i32,
}

#[repr(C)]
pub struct TempMediaV1 {
    pub version: u32,
    pub struct_size: u32,
    pub create: unsafe extern "C" fn(u32) -> i32,
    pub append: unsafe extern "C" fn(u32, u32, *const u8, u32) -> i32,
    pub seal: unsafe extern "C" fn(u32) -> i32,
    pub read: unsafe extern "C" fn(u32, u32, *mut u8, u32) -> i32,
    pub close: unsafe extern "C" fn(u32) -> i32,
}

#[repr(C)]
pub struct NamedStorageV1 {
    pub version: u32,
    pub struct_size: u32,
    pub claim: unsafe extern "C" fn(*const u8, u32) -> i32,
    pub release: unsafe extern "C" fn(u32) -> i32,
    pub read: unsafe extern "C" fn(u32, *const u8, u32, u32, *mut u8, u32) -> i32,
    pub replace: unsafe extern "C" fn(u32, *const u8, u32, *const u8, u32) -> i32,
}

#[repr(C)]
pub struct NamedSettingsV1 {
    pub version: u32,
    pub struct_size: u32,
    pub read: unsafe extern "C" fn(u32, *const u8, u32, *mut u8, u32) -> i32,
    pub write: unsafe extern "C" fn(u32, *const u8, u32, *const u8, u32) -> i32,
}

#[repr(C)]
pub struct DeviceV1 {
    pub version: u32,
    pub struct_size: u32,
    pub read: unsafe extern "C" fn(u32, *mut i32) -> i32,
    pub write: unsafe extern "C" fn(u32, i32) -> i32,
}

#[repr(C)]
pub struct Rgb565V1 {
    pub version: u32,
    pub struct_size: u32,
    pub draw: unsafe extern "C" fn(i32, i32, u32, u32, *const u8, u32) -> i32,
}

#[repr(C)]
pub struct Rgb565V2 {
    pub base: Rgb565V1,
    pub present: unsafe extern "C" fn(u32, u32, *const u8, u32, i32, i32, u32, u32) -> i32,
}

#[repr(C)]
pub struct AudioV2 {
    pub version: u32,
    pub struct_size: u32,
    pub click: unsafe extern "C" fn() -> i32,
}

#[repr(C)]
pub struct AudioV3 {
    pub base: AudioV2,
    pub switch_click: unsafe extern "C" fn() -> i32,
}

#[repr(C)]
pub struct AudioV4 {
    pub base: AudioV3,
    pub knock: unsafe extern "C" fn() -> i32,
}

#[repr(C)]
pub struct PartialRedrawV1 {
    pub version: u32,
    pub struct_size: u32,
    pub begin: unsafe extern "C" fn() -> i32,
}

#[repr(C)]
pub struct SingleFramebufferV1 {
    pub version: u32,
    pub struct_size: u32,
    pub enable: unsafe extern "C" fn() -> i32,
}

#[repr(C)]
pub struct ProcessV1 {
    pub version: u32,
    pub struct_size: u32,
    pub launch: unsafe extern "C" fn(*const u8, u32, *const u8, u32) -> i32,
    pub status: unsafe extern "C" fn(u32) -> i32,
    pub window_layer: unsafe extern "C" fn(u32) -> i32,
}

#[repr(C)]
pub struct ProcessV2 {
    pub base: ProcessV1,
    pub close_window: unsafe extern "C" fn() -> i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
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
pub struct ProcessV3 {
    pub base: ProcessV2,
    pub memory: unsafe extern "C" fn(*mut ProcessMemory) -> i32,
}

#[repr(C)]
pub struct ProcessV4 {
    pub base: ProcessV2,
    pub terminate_out_of_memory: unsafe extern "C" fn() -> !,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct FontInfo {
    pub size: u32,
    pub height: u32,
    pub format: u32,
}

#[repr(C)]
pub struct FontMetricsV1 {
    pub version: u32,
    pub struct_size: u32,
    pub measure: unsafe extern "C" fn(*const c_void, *const u8, u32) -> i32,
    pub draw_clipped: unsafe extern "C" fn(*const c_void, i32, i32, u32, *const u8, u32, i32, i32, u32, u32) -> i32,
    pub info: unsafe extern "C" fn(*const c_void, *mut FontInfo) -> i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct FontGlyph {
    pub advance: u32,
    pub width: u32,
    pub height: u32,
    pub x: i32,
    pub y: i32,
}

#[repr(C)]
pub struct FontMetricsV2 {
    pub base: FontMetricsV1,
    pub glyph: unsafe extern "C" fn(*const c_void, u32, *mut FontGlyph, *mut u8, u32, u32) -> i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct IpcMessage {
    pub kind: u32,
    pub peer: u32,
    pub request_id: u32,
    pub status: i32,
    pub length: u32,
}

#[repr(C)]
pub struct IpcV1 {
    pub version: u32,
    pub struct_size: u32,
    pub publish: unsafe extern "C" fn(*const u8, u32, u32) -> i32,
    pub unpublish: unsafe extern "C" fn() -> i32,
    pub discover: unsafe extern "C" fn(*const u8, u32, u32, *mut u32) -> i32,
    pub request: unsafe extern "C" fn(u32, u32, u32, *const u8, u32) -> i32,
    pub reply: unsafe extern "C" fn(u32, u32, *const u8, u32) -> i32,
    pub event: unsafe extern "C" fn(u32, *const u8, u32) -> i32,
    pub receive: unsafe extern "C" fn(*mut IpcMessage, *mut u8, u32) -> i32,
    pub cancel: unsafe extern "C" fn(u32) -> i32,
}

#[repr(C)]
pub struct IpcV2 {
    pub base: IpcV1,
    pub watch: unsafe extern "C" fn(u32) -> i32,
    pub unwatch: unsafe extern "C" fn(u32) -> i32,
}

#[repr(C)]
pub struct IpcV3 {
    pub base: IpcV2,
    pub enable_event_wake: unsafe extern "C" fn() -> i32,
}

#[repr(C)]
pub struct IpcV4 {
    pub base: IpcV3,
    pub wait_ready: unsafe extern "C" fn(u32) -> i32,
}

#[cfg(target_pointer_width = "32")]
const _: () = {
    assert!(core::mem::size_of::<Api>() == 52);
    assert!(core::mem::size_of::<FontExtension>() == 64);
    assert!(core::mem::size_of::<DiscoveryExtension>() == 68);
    assert!(core::mem::size_of::<IpcMessage>() == 20);
    assert!(core::mem::size_of::<IpcV1>() == 40);
    assert!(core::mem::size_of::<IpcV2>() == 48);
    assert!(core::mem::size_of::<IpcV3>() == 52);
    assert!(core::mem::size_of::<IpcV4>() == 56);
    assert!(core::mem::size_of::<WallClockV1>() == 16);
    assert!(core::mem::size_of::<AtomicStorageV1>() == 16);
    assert!(core::mem::size_of::<NamedStorageV1>() == 24);
    assert!(core::mem::size_of::<AudioV2>() == 12);
    assert!(core::mem::size_of::<AudioV3>() == 16);
    assert!(core::mem::size_of::<AudioV4>() == 20);
    assert!(core::mem::size_of::<PartialRedrawV1>() == 12);
    assert!(core::mem::size_of::<SingleFramebufferV1>() == 12);
    assert!(core::mem::size_of::<ImageBufferV1>() == 16);
    assert!(core::mem::size_of::<HardwareJpegV1>() == 12);
    assert!(core::mem::size_of::<FrameCopyBenchmarkV1>() == 12);
    assert!(core::mem::size_of::<FrameCopyTimings>() == 56);
    assert!(core::mem::size_of::<ProcessV1>() == 20);
    assert!(core::mem::size_of::<ProcessV2>() == 24);
    assert!(core::mem::size_of::<ProcessV3>() == 28);
    assert!(core::mem::size_of::<ProcessMemory>() == 44);
    assert!(core::mem::size_of::<ClockV2>() == 16);
    assert!(core::mem::size_of::<TextWebSocketV1>() == 24);
    assert!(core::mem::size_of::<TextWebSocketV2>() == 36);
    assert!(core::mem::size_of::<TextWebSocketV3>() == 40);
    assert!(core::mem::size_of::<TextWebSocketV4>() == 52);
    assert!(core::mem::size_of::<TextWebSocketV5>() == 56);
    assert!(core::mem::size_of::<TextWebSocketV6>() == 68);
    assert!(core::mem::size_of::<AsyncWebSocketInfo>() == 24);
    assert!(core::mem::size_of::<HttpsRequest>() == 8);
    assert!(core::mem::size_of::<HttpsListenerV1>() == 36);
    assert!(core::mem::size_of::<HttpsListenerV2>() == 40);
    assert!(core::mem::size_of::<HttpsListenerV3>() == 56);
    assert!(core::mem::size_of::<AuthenticatedGetV1>() == 12);
    assert!(core::mem::size_of::<AuthenticatedGetV2>() == 28);
    assert!(core::mem::size_of::<AuthenticatedGetV3>() == 28);
    assert!(core::mem::size_of::<StreamHttpInfo>() == 20);
    assert!(core::mem::size_of::<AsyncHttpInfo>() == 20);
    assert!(core::mem::offset_of!(FontExtension, font_load) == 52);
    assert!(core::mem::offset_of!(DiscoveryExtension, get_interface) == 64);
    assert!(core::mem::size_of::<Event>() == 20);
};
