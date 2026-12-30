//! Freestanding Rust apps for ESP32-OS's ABI-1 native loader.
#![no_std]

#[cfg(all(target_os = "none", target_arch = "riscv32"))]
use core::sync::atomic::{AtomicPtr, Ordering};

mod allocator;
pub mod raw;
mod scanout;
pub use scanout::{Scanout, ScanoutFrame};
#[cfg(feature = "allocation-stats")]
pub use allocator::AllocationStats;
pub use allocator::AppAllocator;
pub use esp32os_http_wire as http_wire;
pub use raw::Event;
pub use raw::FontInfo;
pub use raw::HttpsRequest;
pub use raw::IpcMessage;
pub use raw::FrameCopyTimings;

pub const ABI_VERSION: u32 = 1;
pub const WAIT_FOREVER: u32 = u32::MAX;
pub const EVENT_TIMEOUT: u32 = 0;
pub const EVENT_REDRAW: u32 = 1;
pub const EVENT_KEY: u32 = 2;
pub const EVENT_BUTTON: u32 = 3;
pub const EVENT_POINTER: u32 = 6;
pub const EVENT_IPC_READY: u32 = 9;
pub const BUTTON_CLOSE: u32 = 1;
pub const CAP_CLOCK: u32 = 1;
pub const CAP_FONT_METRICS: u32 = 2;
pub const CAP_IPC: u32 = 3;
pub const CAP_WALL_CLOCK: u32 = 4;
pub const CAP_ATOMIC_STORAGE: u32 = 5;
pub const CAP_NAMED_STORAGE: u32 = 6;
pub const CAP_PROCESS: u32 = 7;
pub const CAP_TEXT_WEBSOCKET: u32 = 8;
pub const CAP_AUTHENTICATED_GET: u32 = 9;
pub const CAP_NAMED_SETTINGS: u32 = 10;
pub const CAP_DEVICE: u32 = 11;
pub const CAP_RGB565: u32 = 12;
pub const CAP_AUDIO: u32 = 16;
pub const CAP_PARTIAL_REDRAW: u32 = 17;
pub const CAP_IMAGE_BUFFER: u32 = 18;
pub const CAP_HARDWARE_JPEG: u32 = 19;
pub const CAP_SINGLE_FRAMEBUFFER: u32 = 20;
pub const CAP_FRAME_COPY_BENCHMARK: u32 = 21;
pub const CAP_HATI_CACHE: u32 = 23;
pub const CAP_HATI_EXPORT: u32 = 24;
pub const CAP_HTTPS_LISTENER: u32 = 13;
pub const CAP_SD_MEDIA: u32 = 14;
pub const CAP_TEMP_MEDIA: u32 = 15;
pub const IPC_REQUEST: u32 = 1;
pub const IPC_REPLY: u32 = 2;
pub const IPC_EVENT: u32 = 3;
pub const IPC_FAILURE: u32 = 4;
pub const IPC_PEER_EXIT: u32 = 5;
pub const IPC_MAX_PAYLOAD: usize = 2048;

#[cfg(all(target_os = "none", target_arch = "riscv32"))]
static PANIC_API: AtomicPtr<raw::Api> = AtomicPtr::new(core::ptr::null_mut());

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Error(pub i32);

impl Error {
    pub const NOT_FOUND: Self = Self(-5);
    pub const IO: Self = Self(-9);
    pub const INVALID: Self = Self(-33);
    pub const UNSUPPORTED: Self = Self(-34);
    pub const BUSY: Self = Self(-35);
    pub const NO_PEER: Self = Self(-36);
    pub const TOO_SMALL: Self = Self(-37);
    pub const TIMEOUT: Self = Self(-38);
    pub const PEER_GONE: Self = Self(-39);
    pub const EMPTY: Self = Self(-40);
    pub const COMMITTED_CLEANUP: Self = Self(-41);
    pub const RECOVERY_FAILED: Self = Self(-42);
    pub const CANCELLED: Self = Self(-43);
    pub const MEDIA_TOO_LARGE: Self = Self(-44);

    pub const fn description(self) -> &'static str {
        match self.0 {
            -5 => "requested resource not found",
            -6 => "end of file reached",
            -8 => "storage is full",
            -9 => "input/output error",
            -10 => "access denied",
            -11 => "storage device unavailable",
            -12 | -30 => "not enough memory",
            -31 => "process start failed",
            -32 => "too many processes",
            -33 => "invalid argument or request",
            -2 | -34 => "operation not supported",
            -35 => "resource is busy",
            -36 => "service or handle unavailable",
            -37 => "buffer is too small",
            -38 => "operation timed out",
            -39 => "service exited or disconnected",
            -40 => "no message available",
            -41 => "data saved, but temporary-file cleanup failed",
            -42 => "storage recovery failed",
            -43 => "operation cancelled",
            -44 => "media exceeds the supported size or entry limit",
            _ => "unrecognized native error",
        }
    }
}

pub type Result<T> = core::result::Result<T, Error>;

fn checked(status: i32) -> Result<usize> {
    if status < 0 { Err(Error(status)) } else { Ok(status as usize) }
}

pub const HTTPS_STREAM_UNKNOWN_LENGTH: usize = u32::MAX as usize;

fn length(len: usize) -> Result<u32> {
    u32::try_from(len).map_err(|_| Error::INVALID)
}

fn interface<T>(base: &raw::Api, id: u32, version: u32) -> Result<&T> {
    if base.struct_size < core::mem::size_of::<raw::DiscoveryExtension>() as u32 {
        return Err(Error::UNSUPPORTED);
    }
    let api = unsafe { &*core::ptr::from_ref(base).cast::<raw::DiscoveryExtension>() };
    let mut pointer = core::ptr::null();
    checked(unsafe { (api.get_interface)(id, version, &mut pointer) })?;
    let pointer = pointer.cast::<T>();
    if pointer.is_null() || !pointer.is_aligned() {
        return Err(Error::INVALID);
    }
    let header = pointer.cast::<u32>();
    if unsafe { header.read() } != version || unsafe { header.add(1).read() } < core::mem::size_of::<T>() as u32 {
        return Err(Error::INVALID);
    }
    Ok(unsafe { &*pointer })
}

pub struct ImageBuffer<'a> {
    api: &'a raw::ImageBufferV1,
    pointer: *mut u32,
    pixels: usize,
}

pub struct HardwareJpeg<'a> {
    api: &'a raw::HardwareJpegV1,
}

#[derive(Clone, Copy)]
#[repr(u32)]
pub enum FrameCopyMethod {
    Cpu = 0,
    Ppa = 1,
    AxiGdma = 2,
    Dma2d = 3,
}

pub struct FrameCopyBenchmark<'a> {
    api: &'a raw::FrameCopyBenchmarkV1,
}

impl FrameCopyBenchmark<'_> {
    pub fn measure(&self, method: FrameCopyMethod) -> Result<FrameCopyTimings> {
        let mut timings = FrameCopyTimings::default();
        checked(unsafe { (self.api.measure)(method as u32, &mut timings) })?;
        Ok(timings)
    }
}

impl HardwareJpeg<'_> {
    pub fn decode(&self, bytes: &[u8], pixels: &mut [u32], width: u32, height: u32) -> Result<()> {
        let count = width.checked_mul(height).ok_or(Error::INVALID)?;
        if usize::try_from(count).ok() != Some(pixels.len()) {
            return Err(Error::INVALID);
        }
        checked(unsafe {
            (self.api.decode)(bytes.as_ptr(), length(bytes.len())?, pixels.as_mut_ptr(), count, width, height)
        })
        .map(|_| ())
    }
}

impl core::ops::Deref for ImageBuffer<'_> {
    type Target = [u32];
    fn deref(&self) -> &[u32] {
        // SAFETY: the kernel owns this initialized allocation until release.
        unsafe { core::slice::from_raw_parts(self.pointer, self.pixels) }
    }
}

impl core::ops::DerefMut for ImageBuffer<'_> {
    fn deref_mut(&mut self) -> &mut [u32] {
        // SAFETY: the allocation is uniquely borrowed for this call.
        unsafe { core::slice::from_raw_parts_mut(self.pointer, self.pixels) }
    }
}

impl Drop for ImageBuffer<'_> {
    fn drop(&mut self) {
        // The kernel logs invalid releases and reclaims outstanding buffers on exit.
        unsafe {
            (self.api.release)(self.pointer.cast());
        }
    }
}

pub struct App<'a> {
    api: &'a raw::Api,
}

impl<'a> App<'a> {
    /// Validate the loader's interface before borrowing the full table.
    ///
    /// # Safety
    /// A non-null pointer must point to a readable, aligned ABI header. If its
    /// version and size match, the advertised table bytes must be readable,
    /// fully initialized and immutable for `'a`. Its callbacks and returned
    /// interface tables must follow the documented ABI and remain valid for
    /// `'a`; callbacks access supplied buffers only during their calls.
    pub unsafe fn from_raw(api: *const raw::Api) -> Result<Self> {
        #[repr(C)]
        struct Header {
            version: u32,
            size: u32,
        }
        if api.is_null() || !api.is_aligned() {
            return Err(Error::INVALID);
        }
        let header = unsafe { &*api.cast::<Header>() };
        if header.version != ABI_VERSION || header.size < core::mem::size_of::<raw::Api>() as u32 {
            return Err(Error::INVALID);
        }
        Ok(Self { api: unsafe { &*api } })
    }

    pub fn raw_api(&self) -> &raw::Api {
        self.api
    }

    pub fn window(&self, x: i32, y: i32, width: u32, height: u32, title: &str) -> Result<()> {
        checked(unsafe { (self.api.window)(x, y, width, height, title.as_ptr(), length(title.len())?) }).map(|_| ())
    }

    /// Create a borderless window above the taskbar and return the display size.
    /// Use instead of `window`, starting with the first redraw. Older firmware
    /// without fullscreen support returns an error; ABI-1's table is unchanged.
    pub fn fullscreen(&self, title: &str) -> Result<(u32, u32)> {
        let dimensions =
            checked(unsafe { (self.api.window)(0, 0, 0, 0, title.as_ptr(), length(title.len())?) })? as u32;
        let size = (dimensions >> 16, dimensions & 0xFFFF);
        if size.0 == 0 || size.1 == 0 { Err(Error::INVALID) } else { Ok(size) }
    }

    pub fn redraw(&self, begin: bool) -> Result<()> {
        checked(unsafe { (self.api.redraw)(u32::from(begin)) }).map(|_| ())
    }

    /// Begin a partial repaint without clearing existing touch targets.
    /// Finish with `redraw(false)`. Older firmware returns `UNSUPPORTED`.
    pub fn redraw_partial(&self) -> Result<()> {
        let api: &raw::PartialRedrawV1 = interface(self.api, CAP_PARTIAL_REDRAW, 1)?;
        if checked(unsafe { (api.begin)() })? != 0 {
            return Err(Error::INVALID);
        }
        Ok(())
    }

    /// Compatibility with old firmware; current firmware returns `UNSUPPORTED`.
    pub fn single_framebuffer(&self) -> Result<()> {
        let api: &raw::SingleFramebufferV1 = interface(self.api, CAP_SINGLE_FRAMEBUFFER, 1)?;
        checked(unsafe { (api.enable)() }).map(|_| ())
    }

    pub fn rectangle(&self, x: i32, y: i32, width: u32, height: u32, color: u32) -> Result<()> {
        checked(unsafe { (self.api.rectangle)(x, y, width, height, color) }).map(|_| ())
    }

    pub fn text(&self, x: i32, y: i32, color: u32, text: &str) -> Result<()> {
        checked(unsafe { (self.api.text)(x, y, color, text.as_ptr(), length(text.len())?) }).map(|_| ())
    }

    pub fn button(&self, x: i32, y: i32, width: u32, height: u32, id: u32, color: u32) -> Result<()> {
        checked(unsafe { (self.api.button)(x, y, width, height, id, color) }).map(|_| ())
    }

    pub fn event(&self, timeout_ms: u32) -> Result<Event> {
        let mut event = Event::default();
        checked(unsafe { (self.api.event)(timeout_ms, &mut event) })?;
        Ok(event)
    }

    pub fn file_read(&self, name: &str, offset: u32, buffer: &mut [u8]) -> Result<usize> {
        let count = checked(unsafe {
            (self.api.file_read)(name.as_ptr(), length(name.len())?, offset, buffer.as_mut_ptr(), length(buffer.len())?)
        })?;
        if count > buffer.len() {
            return Err(Error::INVALID);
        }
        Ok(count)
    }

    pub fn file_write(&self, name: &str, buffer: &[u8]) -> Result<usize> {
        let count = checked(unsafe {
            (self.api.file_write)(name.as_ptr(), length(name.len())?, buffer.as_ptr(), length(buffer.len())?)
        })?;
        if count > buffer.len() {
            return Err(Error::INVALID);
        }
        Ok(count)
    }

    pub fn log(&self, text: &str) -> Result<()> {
        checked(unsafe { (self.api.log)(text.as_ptr(), length(text.len())?) }).map(|_| ())
    }

    pub fn load_font(&self, name: &str) -> Result<Font<'_>> {
        if self.api.struct_size < core::mem::size_of::<raw::FontExtension>() as u32 {
            return Err(Error::UNSUPPORTED);
        }
        let api = unsafe { &*core::ptr::from_ref(self.api).cast::<raw::FontExtension>() };
        let mut handle = core::ptr::null_mut();
        checked(unsafe { (api.font_load)(name.as_ptr(), length(name.len())?, &mut handle) })?;
        if handle.is_null() {
            return Err(Error::INVALID);
        }
        Ok(Font { api, handle })
    }

    pub fn clock(&self) -> Result<Clock<'_>> {
        Ok(Clock { api: interface(self.api, CAP_CLOCK, 1)? })
    }

    pub fn clock_with_sleep(&self) -> Result<ClockWithSleep<'_>> {
        Ok(ClockWithSleep { api: interface(self.api, CAP_CLOCK, 2)? })
    }

    pub fn wall_clock(&self) -> Result<WallClock<'_>> {
        Ok(WallClock { api: interface(self.api, CAP_WALL_CLOCK, 1)? })
    }

    pub fn atomic_storage(&self) -> Result<AtomicStorage<'_>> {
        Ok(AtomicStorage { api: interface(self.api, CAP_ATOMIC_STORAGE, 1)? })
    }

    pub fn claim_hati_cache(&self) -> Result<HatiCache<'_>> {
        let api: &raw::HatiCacheV1 = interface(self.api, CAP_HATI_CACHE, 1)?;
        let handle = checked(unsafe { (api.claim)() })?;
        if handle == 0 { return Err(Error::INVALID); }
        Ok(HatiCache { api, handle: handle as u32 })
    }

    pub fn begin_hati_export(&self) -> Result<HatiExport<'_>> {
        let api: &raw::HatiExportV1 = interface(self.api, CAP_HATI_EXPORT, 1)?;
        let handle = checked(unsafe { (api.begin)() })?;
        if handle == 0 { return Err(Error::INVALID); }
        Ok(HatiExport { api, handle: handle as u32, offset: 0 })
    }

    pub fn image_buffer(&self, pixels: usize) -> Result<ImageBuffer<'_>> {
        let api: &raw::ImageBufferV1 = interface(self.api, CAP_IMAGE_BUFFER, 1)?;
        let bytes = pixels.checked_mul(core::mem::size_of::<u32>()).ok_or(Error::MEDIA_TOO_LARGE)?;
        let bytes = u32::try_from(bytes).map_err(|_| Error::MEDIA_TOO_LARGE)?;
        if bytes == 0 {
            return Err(Error::INVALID);
        }
        let pointer = unsafe { (api.allocate)(bytes) }.cast::<u32>();
        if pointer.is_null() {
            return Err(Error(-30));
        }
        if !pointer.is_aligned() {
            unsafe {
                (api.release)(pointer.cast());
            }
            return Err(Error::INVALID);
        }
        Ok(ImageBuffer { api, pointer, pixels })
    }

    pub fn hardware_jpeg(&self) -> Result<HardwareJpeg<'_>> {
        Ok(HardwareJpeg { api: interface(self.api, CAP_HARDWARE_JPEG, 1)? })
    }

    pub fn frame_copy_benchmark(&self) -> Result<FrameCopyBenchmark<'_>> {
        Ok(FrameCopyBenchmark { api: interface(self.api, CAP_FRAME_COPY_BENCHMARK, 1)? })
    }

    pub fn open_sd_media(&self, path: &str) -> Result<SdMediaFolder<'_>> {
        let api: &raw::SdMediaV1 = interface(self.api, CAP_SD_MEDIA, 1)?;
        let handle = checked(unsafe { (api.open)(path.as_ptr(), length(path.len())?) })?;
        if handle == 0 {
            return Err(Error::INVALID);
        }
        Ok(SdMediaFolder { api, handle: handle as u32 })
    }

    pub fn open_sd_directories(&self, path: &str) -> Result<SdMediaFolder<'_>> {
        let api: &raw::SdMediaV2 = interface(self.api, CAP_SD_MEDIA, 2)?;
        let handle = checked(unsafe { (api.open_directories)(path.as_ptr(), length(path.len())?) })?;
        if handle == 0 {
            return Err(Error::INVALID);
        }
        Ok(SdMediaFolder { api: &api.base, handle: handle as u32 })
    }

    pub fn create_temp_media(&self, max_bytes: u32) -> Result<TempMedia<'_>> {
        let api: &raw::TempMediaV1 = interface(self.api, CAP_TEMP_MEDIA, 1)?;
        let handle = checked(unsafe { (api.create)(max_bytes) })?;
        if handle == 0 {
            return Err(Error::INVALID);
        }
        Ok(TempMedia { api, handle: handle as u32, offset: 0 })
    }

    pub fn claim_storage(&self, name: &str) -> Result<NamedStorage<'_>> {
        let api: &raw::NamedStorageV1 = interface(self.api, CAP_NAMED_STORAGE, 1)?;
        let handle = checked(unsafe { (api.claim)(name.as_ptr(), length(name.len())?) })?;
        if handle == 0 {
            return Err(Error::INVALID);
        }
        Ok(NamedStorage { api, base: self.api, handle: handle as u32 })
    }

    pub fn process(&self) -> Result<Process<'_>> {
        Ok(Process { api: interface(self.api, CAP_PROCESS, 1)?, base: self.api })
    }

    pub fn device(&self) -> Result<Device<'_>> {
        Ok(Device { api: interface(self.api, CAP_DEVICE, 1)? })
    }

    pub fn draw_rgb565(&self, x: i32, y: i32, width: u32, height: u32, pixels: &[u8]) -> Result<()> {
        let api: &raw::Rgb565V1 = interface(self.api, CAP_RGB565, 1)?;
        let status = checked(unsafe { (api.draw)(x, y, width, height, pixels.as_ptr(), length(pixels.len())?) })?;
        if status != 0 {
            return Err(Error::INVALID);
        }
        Ok(())
    }

    pub fn audio(&self) -> Result<Audio<'_>> {
        match interface::<raw::AudioV4>(self.api, CAP_AUDIO, 4) {
            Ok(api) => return Ok(Audio { api: &api.base.base, switch: Some(&api.base), knock: Some(api) }),
            Err(Error::UNSUPPORTED) => {}
            Err(error) => return Err(error),
        }
        match interface::<raw::AudioV3>(self.api, CAP_AUDIO, 3) {
            Ok(api) => Ok(Audio { api: &api.base, switch: Some(api), knock: None }),
            Err(Error::UNSUPPORTED) => Ok(Audio { api: interface(self.api, CAP_AUDIO, 2)?, switch: None, knock: None }),
            Err(error) => Err(error),
        }
    }

    pub fn text_websocket(&self, url: &str, ca: &[u8]) -> Result<TextWebSocket<'_>> {
        let api: &raw::TextWebSocketV1 = interface(self.api, CAP_TEXT_WEBSOCKET, 1)?;
        let handle =
            checked(unsafe { (api.connect)(url.as_ptr(), length(url.len())?, ca.as_ptr(), length(ca.len())?) })?;
        if handle == 0 {
            return Err(Error::INVALID);
        }
        Ok(TextWebSocket { api, handle: handle as u32 })
    }

    /// Experimental worker-backed WebSocket. The backend may continue
    /// running after close or a timeout, and timed-out sends are uncertain.
    pub fn async_text_websocket(&self, url: &str, ca: &[u8], timeout_ms: u32) -> Result<AsyncTextWebSocket<'_>> {
        let api: &raw::TextWebSocketV2 = interface(self.api, CAP_TEXT_WEBSOCKET, 2)?;
        let handle = checked(unsafe {
            (api.start)(url.as_ptr(), length(url.len())?, ca.as_ptr(), length(ca.len())?, timeout_ms)
        })?;
        if handle == 0 {
            return Err(Error::INVALID);
        }
        Ok(AsyncTextWebSocket { api, handle: handle as u32 })
    }

    /// The named slot remains reserved until the OS worker and socket destructor exit.
    pub fn exclusive_async_text_websocket(
        &self,
        key: &str,
        url: &str,
        ca: &[u8],
        timeout_ms: u32,
    ) -> Result<AsyncTextWebSocket<'_>> {
        let api: &raw::TextWebSocketV3 = interface(self.api, CAP_TEXT_WEBSOCKET, 3)?;
        let handle = checked(unsafe {
            (api.start_exclusive)(
                key.as_ptr(),
                length(key.len())?,
                url.as_ptr(),
                length(url.len())?,
                ca.as_ptr(),
                length(ca.len())?,
                timeout_ms,
            )
        })?;
        if handle == 0 {
            return Err(Error::INVALID);
        }
        Ok(AsyncTextWebSocket { api: &api.base, handle: handle as u32 })
    }

    /// Experimental exclusive socket with a bounded host-owned receive buffer.
    pub fn bounded_async_text_websocket(
        &self,
        key: &str,
        url: &str,
        ca: &[u8],
        timeout_ms: u32,
        capacity: u32,
    ) -> Result<BoundedAsyncTextWebSocket<'_>> {
        if !(32 * 1024..=1024 * 1024).contains(&capacity) {
            return Err(Error::INVALID);
        }
        let api: &raw::TextWebSocketV4 = interface(self.api, CAP_TEXT_WEBSOCKET, 4)?;
        let handle = checked(unsafe {
            (api.start_bounded)(
                key.as_ptr(),
                length(key.len())?,
                url.as_ptr(),
                length(url.len())?,
                ca.as_ptr(),
                length(ca.len())?,
                timeout_ms,
                capacity,
            )
        })?;
        if handle == 0 {
            return Err(Error::INVALID);
        }
        Ok(BoundedAsyncTextWebSocket {
            socket: AsyncTextWebSocket { api: &api.base.base, handle: handle as u32 },
            api,
            capacity,
            resize: None,
        })
    }

    /// Experimental exclusive socket whose host receive buffer can be resized.
    pub fn resizable_async_text_websocket(
        &self,
        key: &str,
        url: &str,
        ca: &[u8],
        timeout_ms: u32,
        capacity: u32,
    ) -> Result<BoundedAsyncTextWebSocket<'_>> {
        if !(32 * 1024..=1024 * 1024).contains(&capacity) {
            return Err(Error::INVALID);
        }
        let api: &raw::TextWebSocketV5 = interface(self.api, CAP_TEXT_WEBSOCKET, 5)?;
        let handle = checked(unsafe {
            (api.base.start_bounded)(
                key.as_ptr(),
                length(key.len())?,
                url.as_ptr(),
                length(url.len())?,
                ca.as_ptr(),
                length(ca.len())?,
                timeout_ms,
                capacity,
            )
        })?;
        if handle == 0 {
            return Err(Error::INVALID);
        }
        Ok(BoundedAsyncTextWebSocket {
            socket: AsyncTextWebSocket { api: &api.base.base.base, handle: handle as u32 },
            api: &api.base,
            capacity: 1024 * 1024,
            resize: Some(api),
        })
    }

    /// Exclusive WebSocket receiving text messages in bounded chunks.
    pub fn streaming_async_text_websocket(
        &self, key: &str, url: &str, ca: &[u8], timeout_ms: u32,
    ) -> Result<StreamingAsyncTextWebSocket<'_>> {
        let api: &raw::TextWebSocketV6 = interface(self.api, CAP_TEXT_WEBSOCKET, 6)?;
        let handle = checked(unsafe {
            (api.start_stream)(
                key.as_ptr(), length(key.len())?, url.as_ptr(), length(url.len())?,
                ca.as_ptr(), length(ca.len())?, timeout_ms,
            )
        })?;
        if handle == 0 { return Err(Error::INVALID); }
        Ok(StreamingAsyncTextWebSocket {
            socket: AsyncTextWebSocket { api: &api.base.base.base.base, handle: handle as u32 },
            api,
        })
    }

    /// Exclusive socket that can switch between complete messages and chunks.
    pub fn switchable_async_text_websocket(
        &self, key: &str, url: &str, ca: &[u8], timeout_ms: u32,
    ) -> Result<SwitchableAsyncTextWebSocket<'_>> {
        let api: &raw::TextWebSocketV6 = interface(self.api, CAP_TEXT_WEBSOCKET, 6)?;
        let handle = checked(unsafe {
            (api.base.base.start_bounded)(
                key.as_ptr(), length(key.len())?, url.as_ptr(), length(url.len())?,
                ca.as_ptr(), length(ca.len())?, timeout_ms, 32 * 1024,
            )
        })?;
        if handle == 0 { return Err(Error::INVALID); }
        Ok(SwitchableAsyncTextWebSocket {
            socket: BoundedAsyncTextWebSocket {
                socket: AsyncTextWebSocket { api: &api.base.base.base.base, handle: handle as u32 },
                api: &api.base.base,
                capacity: 1024 * 1024,
                resize: Some(&api.base),
            },
            api,
        })
    }

    /// Header names are encoded as a response-header block with empty values.
    pub fn https_listener(&self, headers: &[u8]) -> Result<HttpsListener<'_>> {
        let api: &raw::HttpsListenerV1 = interface(self.api, CAP_HTTPS_LISTENER, 1)?;
        let handle = checked(unsafe { (api.start)(headers.as_ptr(), length(headers.len())?) })?;
        if handle == 0 {
            return Err(Error::INVALID);
        }
        Ok(HttpsListener { api, handle: handle as u32, accept_body: None, stream: None })
    }

    /// Starts an experimental listener whose request bodies are received only
    /// after explicit acceptance. Body reads are sequential and may return EMPTY.
    pub fn streaming_https_listener(&self, headers: &[u8]) -> Result<HttpsListener<'_>> {
        let api: &raw::HttpsListenerV2 = interface(self.api, CAP_HTTPS_LISTENER, 2)?;
        let handle = checked(unsafe { (api.base.start)(headers.as_ptr(), length(headers.len())?) })?;
        if handle == 0 {
            return Err(Error::INVALID);
        }
        Ok(HttpsListener { api: &api.base, handle: handle as u32, accept_body: Some(api.accept_body), stream: None })
    }

    pub fn response_streaming_https_listener(&self, headers: &[u8]) -> Result<HttpsListener<'_>> {
        let api: &raw::HttpsListenerV3 = interface(self.api, CAP_HTTPS_LISTENER, 3)?;
        let handle = checked(unsafe { (api.base.base.start)(headers.as_ptr(), length(headers.len())?) })?;
        if handle == 0 { return Err(Error::INVALID); }
        Ok(HttpsListener {
            api: &api.base.base, handle: handle as u32, accept_body: Some(api.base.accept_body), stream: Some(api),
        })
    }

    /// Performs a bounded authenticated GET; `output` reserves one trailing
    /// byte for the host, so the returned body is at most `output.len() - 1`.
    pub fn authenticated_get(
        &self,
        url: &str,
        token: &str,
        ca: &[u8],
        image: bool,
        output: &mut [u8],
    ) -> Result<(u16, usize)> {
        let api: &raw::AuthenticatedGetV1 = interface(self.api, CAP_AUTHENTICATED_GET, 1)?;
        let mut status = 0;
        let size = checked(unsafe {
            (api.get)(
                url.as_ptr(),
                length(url.len())?,
                token.as_ptr(),
                length(token.len())?,
                ca.as_ptr(),
                length(ca.len())?,
                u32::from(image),
                output.as_mut_ptr(),
                length(output.len())?,
                &mut status,
            )
        })?;
        if size >= output.len() || !(100..=599).contains(&status) {
            return Err(Error::INVALID);
        }
        Ok((status as u16, size))
    }

    /// Experimental asynchronous GET. Timeout and cancellation do not
    /// guarantee that the backend worker has stopped.
    pub fn async_authenticated_get(
        &self,
        url: &str,
        token: &str,
        ca: &[u8],
        image: bool,
        max_bytes: u32,
        timeout_ms: u32,
    ) -> Result<AsyncAuthenticatedGet<'_>> {
        let api: &raw::AuthenticatedGetV2 = interface(self.api, CAP_AUTHENTICATED_GET, 2)?;
        let handle = checked(unsafe {
            (api.start)(
                url.as_ptr(),
                length(url.len())?,
                token.as_ptr(),
                length(token.len())?,
                ca.as_ptr(),
                length(ca.len())?,
                u32::from(image),
                max_bytes,
                timeout_ms,
            )
        })?;
        if handle == 0 {
            return Err(Error::INVALID);
        }
        Ok(AsyncAuthenticatedGet { api, handle: handle as u32 })
    }

    /// Experimental streaming GET. Discard partial data unless it completes.
    pub fn streaming_authenticated_get(
        &self,
        url: &str,
        token: &str,
        ca: &[u8],
        image: bool,
        max_bytes: u32,
        timeout_ms: u32,
    ) -> Result<StreamingAuthenticatedGet<'_>> {
        let api: &raw::AuthenticatedGetV3 = interface(self.api, CAP_AUTHENTICATED_GET, 3)?;
        let handle = checked(unsafe {
            (api.start)(
                url.as_ptr(),
                length(url.len())?,
                token.as_ptr(),
                length(token.len())?,
                ca.as_ptr(),
                length(ca.len())?,
                u32::from(image),
                max_bytes,
                timeout_ms,
            )
        })?;
        if handle == 0 {
            return Err(Error::INVALID);
        }
        Ok(StreamingAuthenticatedGet { api, handle: handle as u32, max_chunk: 8192 })
    }

    /// Streaming authenticated GET with a 32 KiB broker buffer (interface v5).
    pub fn streaming_authenticated_get_large(
        &self,
        url: &str,
        token: &str,
        ca: &[u8],
        image: bool,
        max_bytes: u32,
        timeout_ms: u32,
    ) -> Result<StreamingAuthenticatedGet<'_>> {
        let api: &raw::AuthenticatedGetV4 = interface(self.api, CAP_AUTHENTICATED_GET, 5)?;
        let handle = checked(unsafe {
            (api.base.start)(
                url.as_ptr(), length(url.len())?, token.as_ptr(), length(token.len())?,
                ca.as_ptr(), length(ca.len())?, u32::from(image), max_bytes, timeout_ms,
            )
        })?;
        if handle == 0 { return Err(Error::INVALID); }
        Ok(StreamingAuthenticatedGet { api: &api.base, handle: handle as u32, max_chunk: 32 * 1024 })
    }

    /// Experimental streaming GET without an Authorization header.
    /// Discard partial data unless it completes.
    pub fn streaming_public_get(
        &self,
        url: &str,
        ca: &[u8],
        image: bool,
        max_bytes: u32,
        timeout_ms: u32,
    ) -> Result<StreamingGet<'_>> {
        let api: &raw::AuthenticatedGetV4 = interface(self.api, CAP_AUTHENTICATED_GET, 4)?;
        let handle = checked(unsafe {
            (api.start_public)(
                url.as_ptr(),
                length(url.len())?,
                ca.as_ptr(),
                length(ca.len())?,
                u32::from(image),
                max_bytes,
                timeout_ms,
            )
        })?;
        if handle == 0 {
            return Err(Error::INVALID);
        }
        Ok(StreamingAuthenticatedGet { api: &api.base, handle: handle as u32, max_chunk: 8192 })
    }

    pub fn ipc(&self) -> Result<Ipc<'_>> {
        Ok(Ipc { api: interface(self.api, CAP_IPC, 1)?, watch: None, event_wake: None, headless_wait: None })
    }

    pub fn ipc_with_peer_watch(&self) -> Result<Ipc<'_>> {
        let api: &raw::IpcV2 = interface(self.api, CAP_IPC, 2)?;
        Ok(Ipc { api: &api.base, watch: Some(api), event_wake: None, headless_wait: None })
    }

    pub fn ipc_with_event_wake(&self) -> Result<Ipc<'_>> {
        let api: &raw::IpcV3 = interface(self.api, CAP_IPC, 3)?;
        Ok(Ipc { api: &api.base.base, watch: Some(&api.base), event_wake: Some(api), headless_wait: None })
    }

    /// Obtain IPC v4, including peer watches, event wake and headless waiting.
    pub fn ipc_with_headless_wait(&self) -> Result<Ipc<'_>> {
        let api: &raw::IpcV4 = interface(self.api, CAP_IPC, 4)?;
        Ok(Ipc {
            api: &api.base.base.base,
            watch: Some(&api.base.base),
            event_wake: Some(&api.base),
            headless_wait: Some(api),
        })
    }
}

/// Process-owned opaque font handle. Updated kernels share bitmap data in a
/// kernel cache and evict it after 10 idle seconds or under memory pressure.
/// Handles survive eviction; subsequent operations reload the file and may
/// return storage, format or memory errors even after a successful load.
pub struct Font<'a> {
    api: &'a raw::FontExtension,
    handle: *mut core::ffi::c_void,
}

impl Font<'_> {
    pub fn draw(&self, x: i32, y: i32, color: u32, text: &str) -> Result<usize> {
        checked(unsafe { (self.api.font_draw)(self.handle, x, y, color, text.as_ptr(), length(text.len())?) })
    }

    pub fn measure(&self, text: &str) -> Result<usize> {
        let metrics: &raw::FontMetricsV1 = interface(&self.api.base, CAP_FONT_METRICS, 1)?;
        checked(unsafe { (metrics.measure)(self.handle, text.as_ptr(), length(text.len())?) })
    }

    pub fn info(&self) -> Result<FontInfo> {
        let metrics: &raw::FontMetricsV1 = interface(&self.api.base, CAP_FONT_METRICS, 1)?;
        let mut info = FontInfo::default();
        checked(unsafe { (metrics.info)(self.handle, &mut info) })?;
        if info.size == 0 || info.height == 0 || !matches!(info.format, 1 | 2) {
            return Err(Error::INVALID);
        }
        Ok(info)
    }

    pub fn draw_clipped(&self, x: i32, y: i32, color: u32, text: &str, clip: (i32, i32, u32, u32)) -> Result<usize> {
        let metrics: &raw::FontMetricsV1 = interface(&self.api.base, CAP_FONT_METRICS, 1)?;
        checked(unsafe {
            (metrics.draw_clipped)(
                self.handle,
                x,
                y,
                color,
                text.as_ptr(),
                length(text.len())?,
                clip.0,
                clip.1,
                clip.2,
                clip.3,
            )
        })
    }
}

impl Drop for Font<'_> {
    fn drop(&mut self) {
        unsafe { (self.api.font_free)(self.handle) };
    }
}

pub struct Clock<'a> {
    api: &'a raw::ClockV1,
}

impl Clock<'_> {
    pub fn monotonic_ns(&self) -> u64 {
        unsafe { (self.api.monotonic_ns)() }
    }
}

pub struct ClockWithSleep<'a> {
    api: &'a raw::ClockV2,
}

impl ClockWithSleep<'_> {
    pub fn monotonic_ns(&self) -> u64 {
        unsafe { (self.api.monotonic_ns)() }
    }

    pub fn sleep_ms(&self, ms: u32) -> Result<()> {
        checked(unsafe { (self.api.sleep_ms)(ms) }).map(|_| ())
    }
}

pub struct WallClock<'a> {
    api: &'a raw::WallClockV1,
}

impl WallClock<'_> {
    pub fn unix_seconds(&self) -> i64 {
        unsafe { (self.api.unix_seconds)() }
    }

    pub fn local_seconds(&self, utc: i64) -> Result<i64> {
        let mut local = 0;
        checked(unsafe { (self.api.local_seconds)(utc, &mut local) })?;
        Ok(local)
    }
}

pub struct AtomicStorage<'a> {
    api: &'a raw::AtomicStorageV1,
}

pub struct HatiCache<'a> {
    api: &'a raw::HatiCacheV1,
    handle: u32,
}

pub struct HatiExport<'a> {
    api: &'a raw::HatiExportV1,
    handle: u32,
    offset: u32,
}

impl HatiExport<'_> {
    pub fn append(&mut self, data: &[u8]) -> Result<()> {
        let size = length(data.len())?;
        let next = self.offset.checked_add(size).ok_or(Error::MEDIA_TOO_LARGE)?;
        checked(unsafe { (self.api.append)(self.handle, self.offset, data.as_ptr(), size) })?;
        self.offset = next;
        Ok(())
    }

    pub fn finish(&mut self) -> Result<()> {
        checked(unsafe { (self.api.finish)(self.handle) })?;
        self.handle = 0;
        Ok(())
    }

    pub fn abort(&mut self) -> Result<()> {
        checked(unsafe { (self.api.abort)(self.handle) })?;
        self.handle = 0;
        Ok(())
    }
}

impl Drop for HatiExport<'_> {
    fn drop(&mut self) {
        if self.handle != 0 { unsafe { (self.api.abort)(self.handle) }; }
    }
}

impl HatiCache<'_> {
    pub fn read(&self, name: &str, offset: u32, output: &mut [u8]) -> Result<usize> {
        let count = checked(unsafe {
            (self.api.read)(self.handle, name.as_ptr(), length(name.len())?, offset, output.as_mut_ptr(), length(output.len())?)
        })?;
        if count > output.len() { return Err(Error::INVALID); }
        Ok(count)
    }

    pub fn reset(&self, name: &str) -> Result<()> {
        checked(unsafe { (self.api.reset)(self.handle, name.as_ptr(), length(name.len())?) }).map(|_| ())
    }

    pub fn append(&self, name: &str, offset: u32, data: &[u8]) -> Result<()> {
        checked(unsafe {
            (self.api.append)(self.handle, name.as_ptr(), length(name.len())?, offset, data.as_ptr(), length(data.len())?)
        }).map(|_| ())
    }

    pub fn publish_manifest(&self, data: &[u8]) -> Result<()> {
        checked(unsafe { (self.api.manifest)(self.handle, data.as_ptr(), length(data.len())?) }).map(|_| ())
    }

    pub fn close(mut self) -> Result<()> {
        checked(unsafe { (self.api.release)(self.handle) })?;
        self.handle = 0;
        Ok(())
    }
}

impl Drop for HatiCache<'_> {
    fn drop(&mut self) {
        if self.handle != 0 { unsafe { (self.api.release)(self.handle) }; }
    }
}

pub struct SdMediaFolder<'a> {
    api: &'a raw::SdMediaV1,
    handle: u32,
}

pub struct TempMedia<'a> {
    api: &'a raw::TempMediaV1,
    handle: u32,
    offset: u32,
}

impl TempMedia<'_> {
    pub fn append(&mut self, data: &[u8]) -> Result<()> {
        let size = length(data.len())?;
        let next = self.offset.checked_add(size).ok_or(Error::MEDIA_TOO_LARGE)?;
        if checked(unsafe { (self.api.append)(self.handle, self.offset, data.as_ptr(), size) })? != 0 {
            return Err(Error::INVALID);
        }
        self.offset = next;
        Ok(())
    }

    pub fn seal(&mut self) -> Result<()> {
        if checked(unsafe { (self.api.seal)(self.handle) })? != 0 {
            return Err(Error::INVALID);
        }
        Ok(())
    }

    pub fn read(&self, offset: u32, output: &mut [u8]) -> Result<usize> {
        let count =
            checked(unsafe { (self.api.read)(self.handle, offset, output.as_mut_ptr(), length(output.len())?) })?;
        if count > output.len() {
            return Err(Error::INVALID);
        }
        Ok(count)
    }

    pub fn close(mut self) -> Result<()> {
        if checked(unsafe { (self.api.close)(self.handle) })? != 0 {
            return Err(Error::INVALID);
        }
        self.handle = 0;
        Ok(())
    }
}

impl Drop for TempMedia<'_> {
    fn drop(&mut self) {
        if self.handle != 0 {
            unsafe { (self.api.close)(self.handle) };
        }
    }
}

impl SdMediaFolder<'_> {
    pub fn count(&self) -> Result<usize> {
        let count = checked(unsafe { (self.api.count)(self.handle) })?;
        if count > 128 {
            return Err(Error::INVALID);
        }
        Ok(count)
    }

    pub fn name<'a>(&self, index: u32, output: &'a mut [u8]) -> Result<&'a str> {
        let count =
            checked(unsafe { (self.api.name)(self.handle, index, output.as_mut_ptr(), length(output.len())?) })?;
        let bytes = output.get(..count).ok_or(Error::INVALID)?;
        core::str::from_utf8(bytes).map_err(|_| Error::INVALID)
    }

    pub fn read(&self, index: u32, offset: u32, output: &mut [u8]) -> Result<usize> {
        let count = checked(unsafe {
            (self.api.read)(self.handle, index, offset, output.as_mut_ptr(), length(output.len())?)
        })?;
        if count > output.len() {
            return Err(Error::INVALID);
        }
        Ok(count)
    }

    pub fn close(mut self) -> Result<()> {
        if checked(unsafe { (self.api.close)(self.handle) })? != 0 {
            return Err(Error::INVALID);
        }
        self.handle = 0;
        Ok(())
    }
}

impl Drop for SdMediaFolder<'_> {
    fn drop(&mut self) {
        if self.handle != 0 {
            unsafe { (self.api.close)(self.handle) };
        }
    }
}

impl AtomicStorage<'_> {
    pub fn read(&self, name: &str, offset: u32, buffer: &mut [u8]) -> Result<usize> {
        let count = checked(unsafe {
            (self.api.read)(name.as_ptr(), length(name.len())?, offset, buffer.as_mut_ptr(), length(buffer.len())?)
        })?;
        if count > buffer.len() {
            return Err(Error::INVALID);
        }
        Ok(count)
    }

    pub fn replace(&self, name: &str, data: &[u8]) -> Result<()> {
        checked(unsafe { (self.api.replace)(name.as_ptr(), length(name.len())?, data.as_ptr(), length(data.len())?) })
            .map(|_| ())
    }
}

pub struct NamedStorage<'a> {
    api: &'a raw::NamedStorageV1,
    base: &'a raw::Api,
    handle: u32,
}

impl NamedStorage<'_> {
    pub fn settings(&self) -> Result<NamedSettings<'_>> {
        Ok(NamedSettings { api: interface(self.base, CAP_NAMED_SETTINGS, 1)?, storage: self })
    }

    pub fn read(&self, name: &str, offset: u32, buffer: &mut [u8]) -> Result<usize> {
        let count = checked(unsafe {
            (self.api.read)(
                self.handle,
                name.as_ptr(),
                length(name.len())?,
                offset,
                buffer.as_mut_ptr(),
                length(buffer.len())?,
            )
        })?;
        if count > buffer.len() {
            return Err(Error::INVALID);
        }
        Ok(count)
    }

    pub fn replace(&self, name: &str, data: &[u8]) -> Result<()> {
        checked(unsafe {
            (self.api.replace)(self.handle, name.as_ptr(), length(name.len())?, data.as_ptr(), length(data.len())?)
        })
        .map(|_| ())
    }

    pub fn close(mut self) -> Result<()> {
        checked(unsafe { (self.api.release)(self.handle) })?;
        self.handle = 0;
        Ok(())
    }
}

impl Drop for NamedStorage<'_> {
    fn drop(&mut self) {
        if self.handle != 0 {
            unsafe { (self.api.release)(self.handle) };
        }
    }
}

pub struct NamedSettings<'a> {
    api: &'a raw::NamedSettingsV1,
    storage: &'a NamedStorage<'a>,
}

impl NamedSettings<'_> {
    pub fn read(&self, name: &str, output: &mut [u8]) -> Result<usize> {
        let count = checked(unsafe {
            (self.api.read)(
                self.storage.handle,
                name.as_ptr(),
                length(name.len())?,
                output.as_mut_ptr(),
                length(output.len())?,
            )
        })?;
        if count > output.len() {
            return Err(Error::INVALID);
        }
        Ok(count)
    }

    pub fn write(&self, name: &str, value: &[u8]) -> Result<()> {
        checked(unsafe {
            (self.api.write)(
                self.storage.handle,
                name.as_ptr(),
                length(name.len())?,
                value.as_ptr(),
                length(value.len())?,
            )
        })
        .and_then(|result| if result == 0 { Ok(()) } else { Err(Error::INVALID) })
    }
}

#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceProperty {
    Language = 1,
    WifiConnected = 2,
    BatteryPercent = 3,
    Brightness = 4,
    ScreenTimeout = 5,
    WifiIpv4 = 6,
    WifiRssi = 7,
    WifiChannel = 8,
    InternalFreeKib = 9,
    InternalTotalKib = 10,
    PsramFreeKib = 11,
    PsramTotalKib = 12,
    Reboot = 13,
    HatiAutostart = 14,
    HatiAdminAutostart = 15,
    HatiAdminPin = 16,
    PoolFreeKib = 17,
    PoolTotalKib = 18,
}

pub struct Device<'a> {
    api: &'a raw::DeviceV1,
}

impl Device<'_> {
    pub fn read(&self, property: DeviceProperty) -> Result<i32> {
        let mut value = 0;
        if checked(unsafe { (self.api.read)(property as u32, &mut value) })? != 0 {
            return Err(Error::INVALID);
        }
        Ok(value)
    }

    pub fn write(&self, property: DeviceProperty, value: i32) -> Result<()> {
        if checked(unsafe { (self.api.write)(property as u32, value) })? != 0 {
            return Err(Error::INVALID);
        }
        Ok(())
    }
}

pub struct Audio<'a> {
    api: &'a raw::AudioV2,
    switch: Option<&'a raw::AudioV3>,
    knock: Option<&'a raw::AudioV4>,
}

impl Audio<'_> {
    pub fn click(&self) -> Result<()> {
        if checked(unsafe { (self.api.click)() })? != 0 {
            return Err(Error::INVALID);
        }
        Ok(())
    }

    /// Play a mechanical switch effect; requires native audio version 3.
    pub fn switch_click(&self) -> Result<()> {
        let api = self.switch.ok_or(Error::UNSUPPORTED)?;
        if checked(unsafe { (api.switch_click)() })? != 0 {
            return Err(Error::INVALID);
        }
        Ok(())
    }

    /// Play a short navigation knock; requires native audio version 4.
    pub fn knock(&self) -> Result<()> {
        let api = self.knock.ok_or(Error::UNSUPPORTED)?;
        if checked(unsafe { (api.knock)() })? != 0 {
            return Err(Error::INVALID);
        }
        Ok(())
    }
}

pub struct Ipc<'a> {
    api: &'a raw::IpcV1,
    watch: Option<&'a raw::IpcV2>,
    event_wake: Option<&'a raw::IpcV3>,
    headless_wait: Option<&'a raw::IpcV4>,
}

pub struct TextWebSocket<'a> {
    api: &'a raw::TextWebSocketV1,
    handle: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AsyncWebSocketStatus {
    Connecting,
    Connected,
    Closed,
    TimedOut,
    Failed(Error),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AsyncWebSocketSend {
    Idle,
    Pending,
    Complete(Result<()>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AsyncWebSocketObservation {
    pub status: AsyncWebSocketStatus,
    pub send: AsyncWebSocketSend,
    pub receive_length: u32,
    pub worker_running: bool,
}

pub struct AsyncTextWebSocket<'a> {
    api: &'a raw::TextWebSocketV2,
    handle: u32,
}

impl AsyncTextWebSocket<'_> {
    pub fn poll(&self) -> Result<AsyncWebSocketObservation> {
        self.poll_bounded(32 * 1024)
    }

    fn poll_bounded(&self, capacity: u32) -> Result<AsyncWebSocketObservation> {
        let mut info = raw::AsyncWebSocketInfo::default();
        if checked(unsafe { (self.api.poll)(self.handle, &mut info) })? != 0
            || info.worker_running > 1
            || info.receive_length > capacity
        {
            return Err(Error::INVALID);
        }
        let status = match info.phase {
            0 if info.error == 0 && info.worker_running == 1 => AsyncWebSocketStatus::Connecting,
            1 if info.error == 0 && info.worker_running == 1 => AsyncWebSocketStatus::Connected,
            2 if info.error == 0 => AsyncWebSocketStatus::Closed,
            3 if info.error == 0 => AsyncWebSocketStatus::TimedOut,
            4 if info.error < 0 => AsyncWebSocketStatus::Failed(Error(info.error)),
            _ => return Err(Error::INVALID),
        };
        let send = match info.send_phase {
            0 if info.send_error == 0 => AsyncWebSocketSend::Idle,
            1 if info.send_error == 0 && status == AsyncWebSocketStatus::Connected => AsyncWebSocketSend::Pending,
            2 if info.send_error == 0 && status != AsyncWebSocketStatus::Connecting => {
                AsyncWebSocketSend::Complete(Ok(()))
            }
            2 if info.send_error < 0 && status != AsyncWebSocketStatus::Connecting => {
                AsyncWebSocketSend::Complete(Err(Error(info.send_error)))
            }
            _ => return Err(Error::INVALID),
        };
        if status != AsyncWebSocketStatus::Connected && info.receive_length != 0 {
            return Err(Error::INVALID);
        }
        Ok(AsyncWebSocketObservation {
            status,
            send,
            receive_length: info.receive_length,
            worker_running: info.worker_running == 1,
        })
    }

    pub fn send(&self, text: &str, timeout_ms: u32) -> Result<()> {
        if checked(unsafe { (self.api.send)(self.handle, text.as_ptr(), length(text.len())?, timeout_ms) })? != 0 {
            return Err(Error::INVALID);
        }
        Ok(())
    }

    pub fn take_send_result(&self) -> Result<()> {
        if checked(unsafe { (self.api.take_send_result)(self.handle) })? != 0 {
            return Err(Error::INVALID);
        }
        Ok(())
    }

    pub fn receive(&self, output: &mut [u8]) -> Result<usize> {
        let size = checked(unsafe { (self.api.receive)(self.handle, output.as_mut_ptr(), length(output.len())?) })?;
        if size > output.len() {
            return Err(Error::INVALID);
        }
        Ok(size)
    }

    pub fn close(&self) -> Result<()> {
        if checked(unsafe { (self.api.close)(self.handle) })? != 0 {
            return Err(Error::INVALID);
        }
        Ok(())
    }

    pub fn release(mut self) -> Result<()> {
        if checked(unsafe { (self.api.release)(self.handle) })? != 0 {
            return Err(Error::INVALID);
        }
        self.handle = 0;
        Ok(())
    }
}

pub struct BoundedAsyncTextWebSocket<'a> {
    socket: AsyncTextWebSocket<'a>,
    api: &'a raw::TextWebSocketV4,
    capacity: u32,
    resize: Option<&'a raw::TextWebSocketV5>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WebSocketChunk {
    pub length: usize,
    pub start: bool,
    pub end: bool,
}

pub struct StreamingAsyncTextWebSocket<'a> {
    socket: AsyncTextWebSocket<'a>,
    api: &'a raw::TextWebSocketV6,
}

impl StreamingAsyncTextWebSocket<'_> {
    pub fn poll(&self) -> Result<AsyncWebSocketObservation> { self.socket.poll_bounded(4096) }
    pub fn send(&self, text: &str, timeout_ms: u32) -> Result<()> { self.socket.send(text, timeout_ms) }
    pub fn take_send_result(&self) -> Result<()> { self.socket.take_send_result() }
    pub fn close(&self) -> Result<()> { self.socket.close() }
    pub fn release(self) -> Result<()> { self.socket.release() }

    /// Consumes one chunk, including empty messages; returns `EMPTY` if none is ready.
    pub fn receive_chunk(&self, output: &mut [u8]) -> Result<WebSocketChunk> {
        receive_websocket_chunk(self.api, self.socket.handle, output)
    }
}

pub struct SwitchableAsyncTextWebSocket<'a> {
    socket: BoundedAsyncTextWebSocket<'a>,
    api: &'a raw::TextWebSocketV6,
}

impl SwitchableAsyncTextWebSocket<'_> {
    pub fn poll(&self) -> Result<AsyncWebSocketObservation> { self.socket.poll() }
    pub fn send(&self, text: &str, timeout_ms: u32) -> Result<()> { self.socket.send(text, timeout_ms) }
    pub fn take_send_result(&self) -> Result<()> { self.socket.take_send_result() }
    pub fn receive(&self, output: &mut [u8]) -> Result<usize> { self.socket.socket.receive(output) }
    pub fn receive_part(&self, offset: u32, output: &mut [u8]) -> Result<usize> { self.socket.receive_part(offset, output) }
    pub fn acknowledge(&self) -> Result<()> { self.socket.acknowledge() }
    pub fn resize_receive(&self, capacity: u32) -> Result<()> { self.socket.resize_receive(capacity) }
    pub fn receive_chunk(&self, output: &mut [u8]) -> Result<WebSocketChunk> {
        receive_websocket_chunk(self.api, self.socket.socket.handle, output)
    }
    /// Retry after `BUSY`, draining pending messages or chunks between attempts.
    pub fn set_streaming(&self, enabled: bool) -> Result<()> {
        if checked(unsafe { (self.api.set_streaming)(self.socket.socket.handle, u32::from(enabled)) })? != 0 {
            return Err(Error::INVALID);
        }
        Ok(())
    }
    pub fn close(&self) -> Result<()> { self.socket.close() }
    pub fn release(self) -> Result<()> { self.socket.release() }
}

fn receive_websocket_chunk(api: &raw::TextWebSocketV6, handle: u32, output: &mut [u8]) -> Result<WebSocketChunk> {
    if output.is_empty() || output.len() > 4096 { return Err(Error::INVALID); }
    let mut flags = 0;
    let count = checked(unsafe {
        (api.receive_chunk)(handle, output.as_mut_ptr(), length(output.len())?, &mut flags)
    })?;
    if count > output.len() || flags & !3 != 0 { return Err(Error::INVALID); }
    Ok(WebSocketChunk { length: count, start: flags & 1 != 0, end: flags & 2 != 0 })
}

impl BoundedAsyncTextWebSocket<'_> {
    pub fn poll(&self) -> Result<AsyncWebSocketObservation> {
        self.socket.poll_bounded(self.capacity)
    }
    pub fn send(&self, text: &str, timeout_ms: u32) -> Result<()> {
        self.socket.send(text, timeout_ms)
    }
    pub fn take_send_result(&self) -> Result<()> {
        self.socket.take_send_result()
    }
    pub fn close(&self) -> Result<()> {
        self.socket.close()
    }
    pub fn release(self) -> Result<()> {
        self.socket.release()
    }

    /// Reading does not consume the message; call `acknowledge` when finished.
    pub fn receive_part(&self, offset: u32, output: &mut [u8]) -> Result<usize> {
        let size = checked(unsafe {
            (self.api.receive_part)(self.socket.handle, offset, output.as_mut_ptr(), length(output.len())?)
        })?;
        if size > output.len() {
            return Err(Error::INVALID);
        }
        Ok(size)
    }

    pub fn acknowledge(&self) -> Result<()> {
        if checked(unsafe { (self.api.acknowledge)(self.socket.handle) })? != 0 {
            return Err(Error::INVALID);
        }
        Ok(())
    }

    /// Retry after BUSY; consume any held message before a resize can finish.
    pub fn resize_receive(&self, capacity: u32) -> Result<()> {
        if !(32 * 1024..=1024 * 1024).contains(&capacity) {
            return Err(Error::INVALID);
        }
        let api = self.resize.ok_or(Error::UNSUPPORTED)?;
        if checked(unsafe { (api.resize_receive)(self.socket.handle, capacity) })? != 0 {
            return Err(Error::INVALID);
        }
        Ok(())
    }
}

impl Drop for AsyncTextWebSocket<'_> {
    fn drop(&mut self) {
        if self.handle != 0 {
            unsafe { (self.api.release)(self.handle) };
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AsyncHttpStatus {
    Pending,
    Ready { http_status: u16, length: u32 },
    Failed(Error),
    Cancelled,
    TimedOut,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AsyncHttpObservation {
    pub status: AsyncHttpStatus,
    pub worker_running: bool,
}

pub struct AsyncAuthenticatedGet<'a> {
    api: &'a raw::AuthenticatedGetV2,
    handle: u32,
}

impl AsyncAuthenticatedGet<'_> {
    pub fn poll(&self) -> Result<AsyncHttpObservation> {
        let mut info = raw::AsyncHttpInfo::default();
        if checked(unsafe { (self.api.poll)(self.handle, &mut info) })? != 0 {
            return Err(Error::INVALID);
        }
        if info.worker_running > 1 {
            return Err(Error::INVALID);
        }
        let status = match info.phase {
            0 if info.http_status == 0 && info.length == 0 && info.error == 0 && info.worker_running == 1 => {
                AsyncHttpStatus::Pending
            }
            1 if (100..=599).contains(&info.http_status)
                && info.length <= 256 * 1024
                && info.error == 0
                && info.worker_running == 0 =>
            {
                AsyncHttpStatus::Ready { http_status: info.http_status as u16, length: info.length }
            }
            2 if info.http_status == 0 && info.length == 0 && info.error < 0 && info.worker_running == 0 => {
                AsyncHttpStatus::Failed(Error(info.error))
            }
            3 if info.http_status == 0 && info.length == 0 && info.error == 0 => AsyncHttpStatus::Cancelled,
            4 if info.http_status == 0 && info.length == 0 && info.error == 0 => AsyncHttpStatus::TimedOut,
            _ => return Err(Error::INVALID),
        };
        Ok(AsyncHttpObservation { status, worker_running: info.worker_running == 1 })
    }

    pub fn read(&self, offset: u32, output: &mut [u8]) -> Result<usize> {
        let count =
            checked(unsafe { (self.api.read)(self.handle, offset, output.as_mut_ptr(), length(output.len())?) })?;
        if count > output.len() {
            return Err(Error::INVALID);
        }
        Ok(count)
    }

    pub fn cancel(&self) -> Result<()> {
        if checked(unsafe { (self.api.cancel)(self.handle) })? != 0 {
            return Err(Error::INVALID);
        }
        Ok(())
    }

    pub fn release(mut self) -> Result<()> {
        if checked(unsafe { (self.api.release)(self.handle) })? != 0 {
            return Err(Error::INVALID);
        }
        self.handle = 0;
        Ok(())
    }
}

impl Drop for AsyncAuthenticatedGet<'_> {
    fn drop(&mut self) {
        if self.handle != 0 {
            unsafe { (self.api.release)(self.handle) };
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamingHttpStatus {
    Pending,
    Complete,
    Failed(Error),
    Cancelled,
    TimedOut,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StreamingHttpObservation {
    pub status: StreamingHttpStatus,
    pub http_status: Option<u16>,
    pub available: u32,
    pub worker_running: bool,
}

pub struct StreamingAuthenticatedGet<'a> {
    api: &'a raw::AuthenticatedGetV3,
    handle: u32,
    max_chunk: usize,
}

pub type StreamingGet<'a> = StreamingAuthenticatedGet<'a>;

impl StreamingAuthenticatedGet<'_> {
    pub fn poll(&self) -> Result<StreamingHttpObservation> {
        let mut info = raw::StreamHttpInfo::default();
        if checked(unsafe { (self.api.poll)(self.handle, &mut info) })? != 0
            || info.worker_running > 1
            || info.available as usize > self.max_chunk
        {
            return Err(Error::INVALID);
        }
        let http_status = match info.http_status {
            0 => None,
            100..=599 => Some(info.http_status as u16),
            _ => return Err(Error::INVALID),
        };
        if info.available != 0 && http_status.is_none() {
            return Err(Error::INVALID);
        }
        let status = match info.phase {
            0 if info.error == 0 && info.worker_running == 1 => StreamingHttpStatus::Pending,
            1 if info.error == 0 && info.worker_running == 0 && http_status.is_some() => StreamingHttpStatus::Complete,
            2 if info.error < 0 && info.worker_running == 0 && info.available == 0 => {
                StreamingHttpStatus::Failed(Error(info.error))
            }
            3 if info.error == 0 && info.available == 0 => StreamingHttpStatus::Cancelled,
            4 if info.error == 0 && info.available == 0 => StreamingHttpStatus::TimedOut,
            _ => return Err(Error::INVALID),
        };
        Ok(StreamingHttpObservation {
            status,
            http_status,
            available: info.available,
            worker_running: info.worker_running == 1,
        })
    }

    /// Reads sequentially; BUSY means no data yet, and zero means successful EOF.
    pub fn read(&self, output: &mut [u8]) -> Result<usize> {
        if output.is_empty() || output.len() > self.max_chunk {
            return Err(Error::INVALID);
        }
        let count = checked(unsafe { (self.api.read)(self.handle, output.as_mut_ptr(), length(output.len())?) })?;
        if count > output.len() {
            return Err(Error::INVALID);
        }
        Ok(count)
    }

    pub fn cancel(&self) -> Result<()> {
        if checked(unsafe { (self.api.cancel)(self.handle) })? != 0 {
            return Err(Error::INVALID);
        }
        Ok(())
    }

    pub fn release(mut self) -> Result<()> {
        if checked(unsafe { (self.api.release)(self.handle) })? != 0 {
            return Err(Error::INVALID);
        }
        self.handle = 0;
        Ok(())
    }
}

impl Drop for StreamingAuthenticatedGet<'_> {
    fn drop(&mut self) {
        if self.handle != 0 {
            unsafe { (self.api.release)(self.handle) };
        }
    }
}

pub struct HttpsListener<'a> {
    api: &'a raw::HttpsListenerV1,
    handle: u32,
    accept_body: Option<unsafe extern "C" fn(u32, u32) -> i32>,
    stream: Option<&'a raw::HttpsListenerV3>,
}

impl HttpsListener<'_> {
    pub fn claim(&self) -> Result<HttpsRequest> {
        let mut request = HttpsRequest::default();
        checked(unsafe { (self.api.claim)(self.handle, &mut request) })?;
        if request.id == 0 {
            return Err(Error::INVALID);
        }
        Ok(request)
    }

    pub fn read(&self, request: u32, offset: u32, output: &mut [u8]) -> Result<usize> {
        let count = checked(unsafe {
            (self.api.read)(self.handle, request, offset, output.as_mut_ptr(), length(output.len())?)
        })?;
        if count > output.len() {
            return Err(Error::INVALID);
        }
        Ok(count)
    }

    pub fn accept_body(&self, request: u32) -> Result<()> {
        let accept = self.accept_body.ok_or(Error::UNSUPPORTED)?;
        checked(unsafe { accept(self.handle, request) }).map(|_| ())
    }

    pub fn begin_response(&self, request: u32, status: u16, headers: &[u8], body_len: usize) -> Result<()> {
        checked(unsafe {
            (self.api.begin_response)(
                self.handle,
                request,
                u32::from(status),
                headers.as_ptr(),
                length(headers.len())?,
                length(body_len)?,
            )
        })
        .map(|_| ())
    }

    pub fn write_response(&self, request: u32, offset: u32, data: &[u8]) -> Result<()> {
        checked(unsafe { (self.api.write_response)(self.handle, request, offset, data.as_ptr(), length(data.len())?) })
            .map(|_| ())
    }

    pub fn finish_response(&self, request: u32) -> Result<()> {
        checked(unsafe { (self.api.finish_response)(self.handle, request) }).map(|_| ())
    }

    pub fn begin_stream(&self, request: u32, status: u16, headers: &[u8], body_len: usize) -> Result<()> {
        let api = self.stream.ok_or(Error::UNSUPPORTED)?;
        checked(unsafe { (api.begin_stream)(self.handle, request, u32::from(status), headers.as_ptr(),
            length(headers.len())?, length(body_len)?) }).map(|_| ())
    }

    pub fn write_stream(&self, request: u32, offset: u32, data: &[u8]) -> Result<()> {
        let api = self.stream.ok_or(Error::UNSUPPORTED)?;
        checked(unsafe { (api.write_stream)(self.handle, request, offset, data.as_ptr(), length(data.len())?) })
            .map(|_| ())
    }

    pub fn finish_stream(&self, request: u32) -> Result<()> {
        let api = self.stream.ok_or(Error::UNSUPPORTED)?;
        checked(unsafe { (api.finish_stream)(self.handle, request) }).map(|_| ())
    }

    pub fn abort_stream(&self, request: u32) -> Result<()> {
        let api = self.stream.ok_or(Error::UNSUPPORTED)?;
        checked(unsafe { (api.abort_stream)(self.handle, request) }).map(|_| ())
    }

    /// Closing invalidates the handle even if the transport reports an error.
    pub fn close(mut self) -> Result<()> {
        let handle = core::mem::replace(&mut self.handle, 0);
        checked(unsafe { (self.api.stop)(handle) }).map(|_| ())
    }
}

impl Drop for HttpsListener<'_> {
    fn drop(&mut self) {
        if self.handle != 0 {
            unsafe { (self.api.stop)(self.handle) };
        }
    }
}

impl TextWebSocket<'_> {
    pub fn send(&self, text: &str) -> Result<()> {
        checked(unsafe { (self.api.send)(self.handle, text.as_ptr(), length(text.len())?) }).map(|_| ())
    }

    pub fn receive(&self, output: &mut [u8]) -> Result<usize> {
        let size = checked(unsafe { (self.api.receive)(self.handle, output.as_mut_ptr(), length(output.len())?) })?;
        if size > output.len() {
            return Err(Error::INVALID);
        }
        Ok(size)
    }

    pub fn close(mut self) -> Result<()> {
        checked(unsafe { (self.api.close)(self.handle) })?;
        self.handle = 0;
        Ok(())
    }
}

impl Drop for TextWebSocket<'_> {
    fn drop(&mut self) {
        if self.handle != 0 {
            unsafe { (self.api.close)(self.handle) };
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessState {
    Running,
    Normal,
    Terminated,
    Crashed,
    OutOfMemory,
}

pub struct Process<'a> {
    api: &'a raw::ProcessV1,
    base: &'a raw::Api,
}

impl Process<'_> {
    pub fn launch(&self, path: &str, arguments: &str) -> Result<u32> {
        let pid = checked(unsafe {
            (self.api.launch)(path.as_ptr(), length(path.len())?, arguments.as_ptr(), length(arguments.len())?)
        })?;
        if pid == 0 { Err(Error::INVALID) } else { Ok(pid as u32) }
    }

    pub fn status(&self, pid: u32) -> Result<ProcessState> {
        match checked(unsafe { (self.api.status)(pid) })? {
            0 => Ok(ProcessState::Running),
            1 => Ok(ProcessState::Normal),
            2 => Ok(ProcessState::Terminated),
            3 => Ok(ProcessState::Crashed),
            4 => Ok(ProcessState::OutOfMemory),
            _ => Err(Error::INVALID),
        }
    }

    pub fn window_layer(&self, foreground: bool) -> Result<()> {
        checked(unsafe { (self.api.window_layer)(u32::from(foreground)) }).map(|_| ())
    }

    pub fn close_window(&self) -> Result<()> {
        let api: &raw::ProcessV2 = interface(self.base, CAP_PROCESS, 2)?;
        checked(unsafe { (api.close_window)() }).map(|_| ())
    }

    /// Process-owned heap accounting includes stack allocations. With a global heap,
    /// the peak is an upper bound combining separately observed peaks and excludes
    /// the platform allocator's metadata. Private-heap fields exclude stack
    /// blocks, but do not include allocations from the global heap. System
    /// free-byte fields are global snapshots, not network attribution; `u32::MAX`
    /// means the platform cannot report a value in this ABI. A nonzero
    /// `private_heap_reserve_uses` invalidates a private-heap peak measurement.
    /// WebSocket receive counters cover buffer capacity across all broker
    /// sockets, excluding allocator metadata, transport and TLS allocations.
    pub fn memory(&self) -> Result<raw::ProcessMemory> {
        let api: &raw::ProcessV3 = interface(self.base, CAP_PROCESS, 3)?;
        let mut memory = raw::ProcessMemory::default();
        checked(unsafe { (api.memory)(&mut memory) })?;
        Ok(memory)
    }
}

impl Ipc<'_> {
    /// Wait for IPC readiness or a kernel-worker hint without consuming UI events.
    /// Publish and enable event wake first. Zero polls; `WAIT_FOREVER` has no deadline.
    /// Returns false on timeout. A worker hint may leave `receive` empty.
    pub fn wait_ready(&self, timeout_ms: u32) -> Result<bool> {
        let api = self.headless_wait.ok_or(Error::UNSUPPORTED)?;
        match checked(unsafe { (api.wait_ready)(timeout_ms) })? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(Error::INVALID),
        }
    }

    /// Opt in after publishing this process's endpoint.
    pub fn enable_event_wake(&self) -> Result<()> {
        let api = self.event_wake.ok_or(Error::UNSUPPORTED)?;
        checked(unsafe { (api.enable_event_wake)() }).map(|_| ())
    }

    pub fn publish(&self, name: &str, version: u32) -> Result<()> {
        checked(unsafe { (self.api.publish)(name.as_ptr(), length(name.len())?, version) }).map(|_| ())
    }

    pub fn unpublish(&self) -> Result<()> {
        checked(unsafe { (self.api.unpublish)() }).map(|_| ())
    }

    pub fn discover(&self, name: &str, version: u32) -> Result<u32> {
        let mut peer = 0;
        checked(unsafe { (self.api.discover)(name.as_ptr(), length(name.len())?, version, &mut peer) })?;
        if peer == 0 { Err(Error::INVALID) } else { Ok(peer) }
    }

    pub fn request(&self, peer: u32, id: u32, timeout_ms: u32, data: &[u8]) -> Result<()> {
        checked(unsafe { (self.api.request)(peer, id, timeout_ms, data.as_ptr(), length(data.len())?) }).map(|_| ())
    }

    pub fn reply(&self, peer: u32, id: u32, data: &[u8]) -> Result<()> {
        checked(unsafe { (self.api.reply)(peer, id, data.as_ptr(), length(data.len())?) }).map(|_| ())
    }

    pub fn event(&self, peer: u32, data: &[u8]) -> Result<()> {
        checked(unsafe { (self.api.event)(peer, data.as_ptr(), length(data.len())?) }).map(|_| ())
    }

    pub fn receive(&self, output: &mut [u8]) -> Result<IpcMessage> {
        let mut message = IpcMessage::default();
        checked(unsafe { (self.api.receive)(&mut message, output.as_mut_ptr(), length(output.len())?) })?;
        if message.length as usize > output.len()
            || !matches!(message.kind, IPC_REQUEST | IPC_REPLY | IPC_EVENT | IPC_FAILURE | IPC_PEER_EXIT)
        {
            return Err(Error::INVALID);
        }
        Ok(message)
    }

    pub fn cancel(&self, id: u32) -> Result<()> {
        checked(unsafe { (self.api.cancel)(id) }).map(|_| ())
    }

    pub fn watch_peer(&self, peer: u32) -> Result<()> {
        let api = self.watch.ok_or(Error::UNSUPPORTED)?;
        checked(unsafe { (api.watch)(peer) }).map(|_| ())
    }

    pub fn unwatch_peer(&self, peer: u32) -> Result<()> {
        let api = self.watch.ok_or(Error::UNSUPPORTED)?;
        checked(unsafe { (api.unwatch)(peer) }).map(|_| ())
    }
}

#[doc(hidden)]
#[repr(C, align(4))]
pub struct Note {
    name_size: u32,
    desc_size: u32,
    kind: u32,
    name: [u8; 8],
    abi: u32,
}

#[doc(hidden)]
pub const NOTE: Note = Note { name_size: 8, desc_size: 4, kind: 1, name: *b"ESP32OS\0", abi: ABI_VERSION };

/// # Safety
/// The interface must satisfy `App::from_raw`; arguments must be readable for
/// their length and remain valid until the entry returns.
#[doc(hidden)]
pub unsafe fn start(
    api: *const raw::Api,
    arguments: *const u8,
    arguments_len: u32,
    run: fn(&App<'_>, &str) -> Result<()>,
) -> i32 {
    let app = match unsafe { App::from_raw(api) } {
        Ok(app) => app,
        Err(error) => return error.0,
    };
    let bytes = if arguments_len == 0 {
        &[]
    } else if arguments.is_null() || arguments_len as usize > isize::MAX as usize {
        return Error::INVALID.0;
    } else {
        unsafe { core::slice::from_raw_parts(arguments, arguments_len as usize) }
    };
    let arguments = match core::str::from_utf8(bytes) {
        Ok(arguments) => arguments,
        Err(_) => return Error::INVALID.0,
    };
    #[cfg(all(target_os = "none", target_arch = "riscv32"))]
    PANIC_API.store(api.cast_mut(), Ordering::Release);
    match run(&app, arguments) {
        Ok(()) => 0,
        Err(error) => error.0,
    }
}

/// Emit the ELF note, exported entry and RV32 panic-abort handler.
/// The entry function takes `(&App, &str)` and returns `Result<()>`.
/// Allocation panics terminate the process as out-of-memory when Process v4
/// is available; other panics trap and may reset the device.
#[macro_export]
macro_rules! entry {
    ($run:path) => {
        #[used]
        #[unsafe(link_section = ".note.esp32os")]
        static ESP32OS_APP_NOTE: $crate::Note = $crate::NOTE;

        /// # Safety
        /// The loader must supply a valid ABI table and readable arguments.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn esp32os_app_main(
            api: *const $crate::raw::Api,
            arguments: *const u8,
            arguments_len: u32,
        ) -> i32 {
            unsafe { $crate::start(api, arguments, arguments_len, $run) }
        }

        #[cfg(all(target_os = "none", target_arch = "riscv32"))]
        #[panic_handler]
        fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
            $crate::panic_abort(info)
        }
    };
}

#[cfg(all(target_os = "none", target_arch = "riscv32"))]
#[doc(hidden)]
pub fn panic_abort(info: &core::panic::PanicInfo<'_>) -> ! {
    struct Prefix {
        bytes: [u8; 64],
        length: usize,
    }
    impl core::fmt::Write for Prefix {
        fn write_str(&mut self, value: &str) -> core::fmt::Result {
            let count = value.len().min(self.bytes.len() - self.length);
            self.bytes[self.length..self.length + count].copy_from_slice(&value.as_bytes()[..count]);
            self.length += count;
            Ok(())
        }
    }

    let mut message = Prefix { bytes: [0; 64], length: 0 };
    let _ = core::fmt::write(&mut message, format_args!("{}", info.message()));
    let text = &message.bytes[..message.length];
    if text.starts_with(b"memory allocation of ") && text.ends_with(b" bytes failed") {
        let api = PANIC_API.load(Ordering::Acquire);
        if !api.is_null() && unsafe { (*api).struct_size } >= core::mem::size_of::<raw::DiscoveryExtension>() as u32 {
            let discovery = unsafe { &*api.cast::<raw::DiscoveryExtension>() };
            let mut pointer = core::ptr::null();
            if unsafe { (discovery.get_interface)(CAP_PROCESS, 4, &mut pointer) } == 0
                && !pointer.is_null()
                && pointer.is_aligned()
            {
                let process = unsafe { &*pointer.cast::<raw::ProcessV4>() };
                let header = core::ptr::from_ref(&process.base.base).cast::<u32>();
                if unsafe { header.read() } == 4
                    && unsafe { header.add(1).read() } >= core::mem::size_of::<raw::ProcessV4>() as u32
                {
                    unsafe { (process.terminate_out_of_memory)() }
                }
            }
        }
    }
    unsafe { core::arch::asm!("unimp", options(noreturn)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::ffi::c_void;
    use core::sync::atomic::{AtomicU32, Ordering};

    static SD_CLOSES: AtomicU32 = AtomicU32::new(0);
    unsafe extern "C" fn sd_open(_: *const u8, _: u32) -> i32 {
        4
    }
    unsafe extern "C" fn sd_count(_: u32) -> i32 {
        1
    }
    unsafe extern "C" fn sd_name(_: u32, _: u32, output: *mut u8, capacity: u32) -> i32 {
        if capacity < 5 {
            return Error::TOO_SMALL.0;
        }
        unsafe {
            core::ptr::copy_nonoverlapping(b"a.jpg".as_ptr(), output, 5);
        }
        5
    }
    unsafe extern "C" fn sd_read(_: u32, _: u32, offset: u32, output: *mut u8, capacity: u32) -> i32 {
        if offset != 0 || capacity < 2 {
            return 0;
        }
        unsafe {
            core::ptr::copy_nonoverlapping([0xff, 0xd8].as_ptr(), output, 2);
        }
        2
    }
    unsafe extern "C" fn sd_close(_: u32) -> i32 {
        SD_CLOSES.fetch_add(1, Ordering::SeqCst);
        0
    }
    static SD_MEDIA: raw::SdMediaV1 = raw::SdMediaV1 {
        version: 1,
        struct_size: core::mem::size_of::<raw::SdMediaV1>() as u32,
        open: sd_open,
        count: sd_count,
        name: sd_name,
        read: sd_read,
        close: sd_close,
    };

    #[test]
    fn sd_folder_reads_names_and_closes_once() {
        SD_CLOSES.store(0, Ordering::SeqCst);
        let folder = SdMediaFolder { api: &SD_MEDIA, handle: 4 };
        assert_eq!(folder.count(), Ok(1));
        assert_eq!(folder.name(0, &mut [0; 5]), Ok("a.jpg"));
        assert_eq!(folder.name(0, &mut [0; 4]), Err(Error::TOO_SMALL));
        let mut bytes = [0; 4];
        assert_eq!(folder.read(0, 0, &mut bytes), Ok(2));
        assert_eq!(&bytes[..2], &[0xff, 0xd8]);
        assert_eq!(folder.close(), Ok(()));
        assert_eq!(SD_CLOSES.load(Ordering::SeqCst), 1);
        drop(SdMediaFolder { api: &SD_MEDIA, handle: 5 });
        assert_eq!(SD_CLOSES.load(Ordering::SeqCst), 2);
    }

    static TEMP_OFFSET: AtomicU32 = AtomicU32::new(0);
    static TEMP_SEALED: AtomicU32 = AtomicU32::new(0);
    static TEMP_CLOSES: AtomicU32 = AtomicU32::new(0);

    unsafe extern "C" fn temp_create(_: u32) -> i32 {
        4
    }
    unsafe extern "C" fn temp_append(_: u32, offset: u32, _: *const u8, size: u32) -> i32 {
        if offset != TEMP_OFFSET.load(Ordering::SeqCst) || TEMP_SEALED.load(Ordering::SeqCst) != 0 {
            return Error::INVALID.0;
        }
        TEMP_OFFSET.fetch_add(size, Ordering::SeqCst);
        0
    }
    unsafe extern "C" fn temp_seal(_: u32) -> i32 {
        TEMP_SEALED.store(1, Ordering::SeqCst);
        0
    }
    unsafe extern "C" fn temp_read(_: u32, offset: u32, out: *mut u8, size: u32) -> i32 {
        if TEMP_SEALED.load(Ordering::SeqCst) == 0 {
            return Error::INVALID.0;
        }
        let count = size.min(TEMP_OFFSET.load(Ordering::SeqCst).saturating_sub(offset));
        unsafe {
            core::ptr::write_bytes(out, 42, count as usize);
        }
        count as i32
    }
    unsafe extern "C" fn temp_close(_: u32) -> i32 {
        TEMP_CLOSES.fetch_add(1, Ordering::SeqCst);
        0
    }
    static TEMP_MEDIA: raw::TempMediaV1 = raw::TempMediaV1 {
        version: 1,
        struct_size: core::mem::size_of::<raw::TempMediaV1>() as u32,
        create: temp_create,
        append: temp_append,
        seal: temp_seal,
        read: temp_read,
        close: temp_close,
    };

    #[test]
    fn temporary_media_appends_seals_reads_and_closes() {
        TEMP_OFFSET.store(0, Ordering::SeqCst);
        TEMP_SEALED.store(0, Ordering::SeqCst);
        TEMP_CLOSES.store(0, Ordering::SeqCst);
        let mut media = TempMedia { api: &TEMP_MEDIA, handle: 4, offset: 0 };
        assert_eq!(media.read(0, &mut [0; 2]), Err(Error::INVALID));
        assert_eq!(media.append(&[1, 2]), Ok(()));
        assert_eq!(media.append(&[3]), Ok(()));
        assert_eq!(media.seal(), Ok(()));
        assert_eq!(media.append(&[4]), Err(Error::INVALID));
        let mut output = [0; 3];
        assert_eq!(media.read(1, &mut output), Ok(2));
        assert_eq!(output, [42, 42, 0]);
        assert_eq!(media.close(), Ok(()));
        assert_eq!(TEMP_CLOSES.load(Ordering::SeqCst), 1);
    }

    static MODE: AtomicU32 = AtomicU32::new(0);
    static RELEASE_CALLS: AtomicU32 = AtomicU32::new(0);
    static RELEASE_FIRST_STATUS: AtomicU32 = AtomicU32::new(0);
    static STREAM_MODE: AtomicU32 = AtomicU32::new(0);

    unsafe extern "C" fn start(_: *const u8, _: u32, _: *const u8, _: u32, _: u32) -> i32 {
        1
    }
    unsafe extern "C" fn poll(_: u32, output: *mut raw::AsyncWebSocketInfo) -> i32 {
        let info = match MODE.load(Ordering::Acquire) {
            0 => raw::AsyncWebSocketInfo {
                phase: 1,
                send_phase: 1,
                receive_length: 4,
                worker_running: 1,
                ..Default::default()
            },
            1 => raw::AsyncWebSocketInfo { phase: 1, worker_running: 2, ..Default::default() },
            2 => raw::AsyncWebSocketInfo { phase: 2, receive_length: 1, ..Default::default() },
            3 => raw::AsyncWebSocketInfo { phase: 1, send_phase: 7, worker_running: 1, ..Default::default() },
            4 => raw::AsyncWebSocketInfo { phase: 4, error: -9, send_phase: 2, send_error: -9, ..Default::default() },
            _ => raw::AsyncWebSocketInfo { phase: 0, send_phase: 2, worker_running: 1, ..Default::default() },
        };
        unsafe { output.write(info) };
        0
    }
    unsafe extern "C" fn send(_: u32, _: *const u8, _: u32, _: u32) -> i32 {
        0
    }
    unsafe extern "C" fn result(_: u32) -> i32 {
        0
    }
    unsafe extern "C" fn receive(_: u32, _: *mut u8, _: u32) -> i32 {
        0
    }

    static WEBSOCKET: raw::TextWebSocketV2 = raw::TextWebSocketV2 {
        version: 2,
        struct_size: core::mem::size_of::<raw::TextWebSocketV2>() as u32,
        start,
        poll,
        send,
        take_send_result: result,
        receive,
        close: result,
        release: result,
    };

    unsafe extern "C" fn retry_release(_: u32) -> i32 {
        let previous = RELEASE_CALLS.fetch_add(1, Ordering::AcqRel);
        if previous == 0 {
            match RELEASE_FIRST_STATUS.load(Ordering::Acquire) {
                1 => -9,
                2 => 1,
                _ => 0,
            }
        } else {
            0
        }
    }

    static RETRY_WEBSOCKET: raw::TextWebSocketV2 = raw::TextWebSocketV2 {
        version: 2,
        struct_size: core::mem::size_of::<raw::TextWebSocketV2>() as u32,
        start,
        poll,
        send,
        take_send_result: result,
        receive,
        close: result,
        release: retry_release,
    };

    static LARGE_ACKS: AtomicU32 = AtomicU32::new(0);
    unsafe extern "C" fn large_start(
        _: *const u8,
        _: u32,
        _: *const u8,
        _: u32,
        _: *const u8,
        _: u32,
        _: u32,
        _: u32,
    ) -> i32 {
        1
    }
    unsafe extern "C" fn large_exclusive(
        _: *const u8,
        _: u32,
        _: *const u8,
        _: u32,
        _: *const u8,
        _: u32,
        _: u32,
    ) -> i32 {
        1
    }
    unsafe extern "C" fn large_poll(_: u32, output: *mut raw::AsyncWebSocketInfo) -> i32 {
        unsafe {
            output.write(raw::AsyncWebSocketInfo {
                phase: 1,
                receive_length: 1_048_576,
                worker_running: 1,
                ..Default::default()
            })
        };
        0
    }
    unsafe extern "C" fn large_read(_: u32, offset: u32, output: *mut u8, capacity: u32) -> i32 {
        if offset != 12 || capacity < 2 {
            return Error::INVALID.0;
        }
        unsafe { core::ptr::copy_nonoverlapping(b"ok".as_ptr(), output, 2) };
        2
    }
    unsafe extern "C" fn large_ack(_: u32) -> i32 {
        LARGE_ACKS.fetch_add(1, Ordering::SeqCst);
        0
    }
    static LARGE_WEBSOCKET: raw::TextWebSocketV4 = raw::TextWebSocketV4 {
        base: raw::TextWebSocketV3 {
            base: raw::TextWebSocketV2 {
                version: 4,
                struct_size: core::mem::size_of::<raw::TextWebSocketV4>() as u32,
                start,
                poll: large_poll,
                send,
                take_send_result: result,
                receive,
                close: result,
                release: result,
            },
            start_exclusive: large_exclusive,
        },
        start_bounded: large_start,
        receive_part: large_read,
        acknowledge: large_ack,
    };

    #[test]
    fn bounded_websocket_reads_without_implicit_acknowledgement() {
        LARGE_ACKS.store(0, Ordering::SeqCst);
        let socket = BoundedAsyncTextWebSocket {
            socket: AsyncTextWebSocket { api: &LARGE_WEBSOCKET.base.base, handle: 1 },
            api: &LARGE_WEBSOCKET,
            capacity: 1_048_576,
            resize: None,
        };
        assert_eq!(socket.poll().unwrap().receive_length, 1_048_576);
        let mut bytes = [0; 4];
        assert_eq!(socket.receive_part(12, &mut bytes), Ok(2));
        assert_eq!(&bytes[..2], b"ok");
        assert_eq!(LARGE_ACKS.load(Ordering::SeqCst), 0);
        socket.acknowledge().unwrap();
        assert_eq!(LARGE_ACKS.load(Ordering::SeqCst), 1);
        socket.release().unwrap();
    }

    unsafe extern "C" fn http_start(
        _: *const u8,
        _: u32,
        _: *const u8,
        _: u32,
        _: *const u8,
        _: u32,
        _: u32,
        _: u32,
        _: u32,
    ) -> i32 {
        1
    }
    unsafe extern "C" fn http_poll(_: u32, output: *mut raw::AsyncHttpInfo) -> i32 {
        unsafe { output.write(raw::AsyncHttpInfo { worker_running: 1, ..Default::default() }) };
        1
    }
    unsafe extern "C" fn http_read(_: u32, _: u32, _: *mut u8, _: u32) -> i32 {
        0
    }
    unsafe extern "C" fn positive_status(_: u32) -> i32 {
        1
    }
    static HTTP: raw::AuthenticatedGetV2 = raw::AuthenticatedGetV2 {
        version: 2,
        struct_size: core::mem::size_of::<raw::AuthenticatedGetV2>() as u32,
        start: http_start,
        poll: http_poll,
        read: http_read,
        cancel: positive_status,
        release: retry_release,
    };

    unsafe extern "C" fn stream_poll(_: u32, output: *mut raw::StreamHttpInfo) -> i32 {
        let info = match STREAM_MODE.load(Ordering::Acquire) {
            0 => raw::StreamHttpInfo { http_status: 200, available: 4, worker_running: 1, ..Default::default() },
            1 => raw::StreamHttpInfo { available: 4, worker_running: 1, ..Default::default() },
            2 => raw::StreamHttpInfo { phase: 1, ..Default::default() },
            3 => raw::StreamHttpInfo { phase: 2, http_status: 200, available: 4, error: -9, ..Default::default() },
            4 => raw::StreamHttpInfo { phase: 1, http_status: 200, available: 4, ..Default::default() },
            _ => raw::StreamHttpInfo { worker_running: 1, ..Default::default() },
        };
        unsafe { output.write(info) };
        if STREAM_MODE.load(Ordering::Acquire) == 5 { 1 } else { 0 }
    }

    static STREAM_HTTP: raw::AuthenticatedGetV3 = raw::AuthenticatedGetV3 {
        version: 3,
        struct_size: core::mem::size_of::<raw::AuthenticatedGetV3>() as u32,
        start: http_start,
        poll: stream_poll,
        read: receive,
        cancel: result,
        release: result,
    };

    unsafe extern "C" fn public_start(
        url: *const u8,
        url_len: u32,
        ca: *const u8,
        ca_len: u32,
        image: u32,
        limit: u32,
        timeout: u32,
    ) -> i32 {
        assert_eq!(unsafe { core::slice::from_raw_parts(url, url_len as usize) }, b"https://media.test/image");
        assert_eq!(unsafe { core::slice::from_raw_parts(ca, ca_len as usize) }, b"ca");
        assert_eq!((image, limit, timeout), (1, 10_000, 500));
        5
    }
    static PUBLIC_HTTP: raw::AuthenticatedGetV4 = raw::AuthenticatedGetV4 {
        base: raw::AuthenticatedGetV3 {
            version: 4,
            struct_size: core::mem::size_of::<raw::AuthenticatedGetV4>() as u32,
            start: http_start,
            poll: stream_poll,
            read: receive,
            cancel: result,
            release: result,
        },
        start_public: public_start,
    };
    unsafe extern "C" fn public_interface(id: u32, version: u32, output: *mut *const c_void) -> i32 {
        if (id, version) != (CAP_AUTHENTICATED_GET, 4) {
            return Error::UNSUPPORTED.0;
        }
        unsafe { output.write(core::ptr::from_ref(&PUBLIC_HTTP).cast()) };
        0
    }
    unsafe extern "C" fn unused_window(_: i32, _: i32, _: u32, _: u32, _: *const u8, _: u32) -> i32 {
        0
    }
    unsafe extern "C" fn unused_rectangle(_: i32, _: i32, _: u32, _: u32, _: u32) -> i32 {
        0
    }
    unsafe extern "C" fn unused_text(_: i32, _: i32, _: u32, _: *const u8, _: u32) -> i32 {
        0
    }
    unsafe extern "C" fn unused_button(_: i32, _: i32, _: u32, _: u32, _: u32, _: u32) -> i32 {
        0
    }
    unsafe extern "C" fn unused_event(_: u32, _: *mut raw::Event) -> i32 {
        0
    }
    unsafe extern "C" fn unused_file_read(_: *const u8, _: u32, _: u32, _: *mut u8, _: u32) -> i32 {
        0
    }
    unsafe extern "C" fn unused_file_write(_: *const u8, _: u32, _: *const u8, _: u32) -> i32 {
        0
    }
    unsafe extern "C" fn unused_alloc(_: u32) -> *mut c_void {
        core::ptr::null_mut()
    }
    unsafe extern "C" fn unused_free(_: *mut c_void) -> i32 {
        0
    }
    unsafe extern "C" fn unused_log(_: *const u8, _: u32) -> i32 {
        0
    }
    unsafe extern "C" fn unused_font_load(_: *const u8, _: u32, _: *mut *mut c_void) -> i32 {
        0
    }
    unsafe extern "C" fn unused_font_draw(_: *const c_void, _: i32, _: i32, _: u32, _: *const u8, _: u32) -> i32 {
        0
    }
    unsafe extern "C" fn unused_font_free(_: *mut c_void) {}

    fn test_api(get_interface: unsafe extern "C" fn(u32, u32, *mut *const c_void) -> i32) -> raw::DiscoveryExtension {
        raw::DiscoveryExtension {
            font: raw::FontExtension {
                base: raw::Api {
                    abi_version: ABI_VERSION,
                    struct_size: core::mem::size_of::<raw::DiscoveryExtension>() as u32,
                    window: unused_window,
                    redraw: result,
                    rectangle: unused_rectangle,
                    text: unused_text,
                    button: unused_button,
                    event: unused_event,
                    file_read: unused_file_read,
                    file_write: unused_file_write,
                    alloc: unused_alloc,
                    free: unused_free,
                    log: unused_log,
                },
                font_load: unused_font_load,
                font_draw: unused_font_draw,
                font_free: unused_font_free,
            },
            get_interface,
        }
    }

    static SCANOUT_ADDRESS: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);
    static SCANOUT_MODE: AtomicU32 = AtomicU32::new(0);
    static SCANOUT_QUERIES: AtomicU32 = AtomicU32::new(0);
    static SCANOUT_ENTERS: AtomicU32 = AtomicU32::new(0);
    static SCANOUT_PRESENTS: AtomicU32 = AtomicU32::new(0);
    static SCANOUT_CANCELS: AtomicU32 = AtomicU32::new(0);
    static SCANOUT_LEAVES: AtomicU32 = AtomicU32::new(0);

    unsafe extern "C" fn scanout_query(output: *mut raw::ScanoutInfo) -> i32 {
        let query = SCANOUT_QUERIES.fetch_add(1, Ordering::SeqCst);
        let mode = SCANOUT_MODE.load(Ordering::SeqCst);
        unsafe { output.write(raw::ScanoutInfo {
            width: 3, height: 2, physical_width: 2, physical_height: 3,
            stride: if mode == 4 && query == 1 { 6 } else { 4 }, bytes: 12,
            alignment: 2, buffers: if mode == 1 { 1 } else { 2 }, format: 1, orientation: 1,
        }) };
        0
    }
    unsafe extern "C" fn scanout_enter() -> i32 {
        SCANOUT_ENTERS.fetch_add(1, Ordering::SeqCst);
        0
    }
    unsafe extern "C" fn scanout_acquire(output: *mut raw::ScanoutLease) -> i32 {
        unsafe { output.write(raw::ScanoutLease {
            address: if SCANOUT_MODE.load(Ordering::SeqCst) == 2 { 3 } else { SCANOUT_ADDRESS.load(Ordering::SeqCst) },
            id: 7, generation: 3,
        }) };
        0
    }
    unsafe extern "C" fn scanout_present(id: u32, generation: u32, metrics: *mut raw::ScanoutMetrics) -> i32 {
        assert_eq!((id, generation), (7, 3));
        SCANOUT_PRESENTS.fetch_add(1, Ordering::SeqCst);
        unsafe { metrics.write(raw::ScanoutMetrics { cache_us: 11, submit_us: 17, confirmed_us: 23 }) };
        if SCANOUT_MODE.load(Ordering::SeqCst) == 3 { -38 } else { 0 }
    }
    unsafe extern "C" fn scanout_cancel(id: u32, generation: u32) -> i32 {
        assert_eq!((id, generation), (7, 3));
        SCANOUT_CANCELS.fetch_add(1, Ordering::SeqCst);
        0
    }
    unsafe extern "C" fn scanout_leave() -> i32 {
        SCANOUT_LEAVES.fetch_add(1, Ordering::SeqCst);
        0
    }
    static SCANOUT: raw::ScanoutV1 = raw::ScanoutV1 {
        version: 1, struct_size: core::mem::size_of::<raw::ScanoutV1>() as u32,
        query: scanout_query, enter: scanout_enter, acquire: scanout_acquire,
        present: scanout_present, cancel: scanout_cancel, leave: scanout_leave, pointer: unused_event_pointer,
    };
    unsafe extern "C" fn unused_event_pointer(_: *mut raw::Event) -> i32 { 0 }
    unsafe extern "C" fn scanout_interface(id: u32, version: u32, output: *mut *const c_void) -> i32 {
        if (id, version) != (22, 1) { return -34; }
        unsafe { output.write(core::ptr::from_ref(&SCANOUT).cast()) };
        0
    }

    #[test]
    fn scanout_guards_submit_cancel_validate_and_leave_without_freeing_pixels() {
        let extension = test_api(scanout_interface);
        let app = App { api: &extension.font.base };
        let mut pixels = [0u16; 6];
        SCANOUT_ADDRESS.store(pixels.as_mut_ptr() as usize, Ordering::SeqCst);
        SCANOUT_MODE.store(1, Ordering::SeqCst);
        assert_eq!(app.enter_scanout().err(), Some(Error::INVALID));
        assert_eq!(SCANOUT_ENTERS.load(Ordering::SeqCst), 0);
        SCANOUT_MODE.store(0, Ordering::SeqCst);
        let mut display = app.enter_scanout().unwrap();
        let mut frame = display.acquire().unwrap();
        frame.pixels()[5] = 0x07e0;
        assert_eq!(frame.present().unwrap(),
            raw::ScanoutMetrics { cache_us: 11, submit_us: 17, confirmed_us: 23 });
        drop(display.acquire().unwrap());
        display.acquire().unwrap().cancel().unwrap();
        SCANOUT_MODE.store(2, Ordering::SeqCst);
        assert_eq!(display.acquire().err(), Some(Error::INVALID));
        display.leave().unwrap();
        assert_eq!(pixels[5], 0x07e0);
        assert_eq!(SCANOUT_PRESENTS.load(Ordering::SeqCst), 1);
        assert_eq!(SCANOUT_CANCELS.load(Ordering::SeqCst), 3);
        assert_eq!(SCANOUT_LEAVES.load(Ordering::SeqCst), 1);
        SCANOUT_MODE.store(3, Ordering::SeqCst);
        {
            let mut display = app.enter_scanout().unwrap();
            assert_eq!(display.acquire().unwrap().present(), Err(Error::TIMEOUT));
        }
        assert_eq!(SCANOUT_CANCELS.load(Ordering::SeqCst), 4);
        assert_eq!(SCANOUT_LEAVES.load(Ordering::SeqCst), 2);
        SCANOUT_QUERIES.store(0, Ordering::SeqCst);
        SCANOUT_MODE.store(4, Ordering::SeqCst);
        assert_eq!(app.enter_scanout().err(), Some(Error::INVALID));
        assert_eq!(SCANOUT_LEAVES.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn public_stream_uses_version_four_without_a_token() {
        let extension = test_api(public_interface);
        let app = App { api: &extension.font.base };
        let stream = app.streaming_public_get("https://media.test/image", b"ca", true, 10_000, 500).unwrap();
        assert_eq!(stream.handle, 5);
        stream.release().unwrap();
    }

    #[test]
    fn streaming_http_validates_status_shapes() {
        let request = StreamingAuthenticatedGet { api: &STREAM_HTTP, handle: 1, max_chunk: 8192 };
        STREAM_MODE.store(0, Ordering::Release);
        assert_eq!(
            request.poll(),
            Ok(StreamingHttpObservation {
                status: StreamingHttpStatus::Pending,
                http_status: Some(200),
                available: 4,
                worker_running: true,
            })
        );
        for mode in [1, 2, 3, 5] {
            STREAM_MODE.store(mode, Ordering::Release);
            assert_eq!(request.poll(), Err(Error::INVALID));
        }
        STREAM_MODE.store(4, Ordering::Release);
        assert_eq!(
            request.poll(),
            Ok(StreamingHttpObservation {
                status: StreamingHttpStatus::Complete,
                http_status: Some(200),
                available: 4,
                worker_running: false,
            })
        );
        assert_eq!(request.read(&mut []), Err(Error::INVALID));
        request.release().unwrap();
    }

    #[test]
    fn async_network_handles_reject_positive_statuses_and_retry_failed_release() {
        RELEASE_CALLS.store(0, Ordering::Release);
        RELEASE_FIRST_STATUS.store(1, Ordering::Release);
        let socket = AsyncTextWebSocket { api: &RETRY_WEBSOCKET, handle: 1 };
        assert_eq!(socket.release(), Err(Error::IO));
        assert_eq!(RELEASE_CALLS.load(Ordering::Acquire), 2);

        RELEASE_CALLS.store(0, Ordering::Release);
        let http = AsyncAuthenticatedGet { api: &HTTP, handle: 1 };
        assert_eq!(http.poll(), Err(Error::INVALID));
        assert_eq!(http.cancel(), Err(Error::INVALID));
        assert_eq!(http.release(), Err(Error::IO));
        assert_eq!(RELEASE_CALLS.load(Ordering::Acquire), 2);

        RELEASE_CALLS.store(0, Ordering::Release);
        RELEASE_FIRST_STATUS.store(2, Ordering::Release);
        let http = AsyncAuthenticatedGet { api: &HTTP, handle: 1 };
        assert_eq!(http.release(), Err(Error::INVALID));
        assert_eq!(RELEASE_CALLS.load(Ordering::Acquire), 2);

        RELEASE_CALLS.store(0, Ordering::Release);
        RELEASE_FIRST_STATUS.store(0, Ordering::Release);
        let http = AsyncAuthenticatedGet { api: &HTTP, handle: 1 };
        assert_eq!(http.release(), Ok(()));
        assert_eq!(RELEASE_CALLS.load(Ordering::Acquire), 1);
    }

    #[test]
    fn async_websocket_rejects_malformed_status_shapes() {
        let socket = AsyncTextWebSocket { api: &WEBSOCKET, handle: 1 };
        MODE.store(0, Ordering::Release);
        assert_eq!(
            socket.poll(),
            Ok(AsyncWebSocketObservation {
                status: AsyncWebSocketStatus::Connected,
                send: AsyncWebSocketSend::Pending,
                receive_length: 4,
                worker_running: true,
            })
        );
        for mode in [1, 2, 3, 5] {
            MODE.store(mode, Ordering::Release);
            assert_eq!(socket.poll(), Err(Error::INVALID));
        }
        MODE.store(4, Ordering::Release);
        assert_eq!(
            socket.poll(),
            Ok(AsyncWebSocketObservation {
                status: AsyncWebSocketStatus::Failed(Error::IO),
                send: AsyncWebSocketSend::Complete(Err(Error::IO)),
                receive_length: 0,
                worker_running: false,
            })
        );
    }
}
