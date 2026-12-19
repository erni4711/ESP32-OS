//! Freestanding Rust apps for ESP32-OS's ABI-1 native loader.
#![no_std]

pub mod raw;
pub use raw::Event;

pub const ABI_VERSION: u32 = 1;
pub const WAIT_FOREVER: u32 = u32::MAX;
pub const EVENT_TIMEOUT: u32 = 0;
pub const EVENT_REDRAW: u32 = 1;
pub const EVENT_KEY: u32 = 2;
pub const EVENT_BUTTON: u32 = 3;
pub const EVENT_POINTER: u32 = 6;
pub const BUTTON_CLOSE: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Error(pub i32);

impl Error {
    pub const NOT_FOUND: Self = Self(-5);
    pub const IO: Self = Self(-9);
    pub const INVALID: Self = Self(-33);
}

pub type Result<T> = core::result::Result<T, Error>;

fn checked(status: i32) -> Result<usize> {
    if status < 0 { Err(Error(status)) } else { Ok(status as usize) }
}

fn length(len: usize) -> Result<u32> {
    u32::try_from(len).map_err(|_| Error::INVALID)
}

pub struct App<'a> {
    api: &'a raw::Api,
}

impl<'a> App<'a> {
    /// Validate the loader's interface before borrowing the full table.
    ///
    /// # Safety
    /// A non-null pointer must point to a readable, aligned ABI header. If its
    /// version and size match, it must point to a fully initialized `raw::Api`
    /// that stays alive and immutable for `'a`. Its callbacks must use ABI-1
    /// semantics and only access supplied buffers during their calls.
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
    match run(&app, arguments) {
        Ok(()) => 0,
        Err(error) => error.0,
    }
}

/// Emit the ELF note, exported entry and RV32 panic-abort handler.
/// The entry function takes `(&App, &str)` and returns `Result<()>`.
/// Panics trap and may reset the device; use returned errors for recovery.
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
        fn panic(_info: &core::panic::PanicInfo<'_>) -> ! {
            unsafe {
                core::arch::asm!("unimp", options(noreturn));
            }
        }
    };
}
