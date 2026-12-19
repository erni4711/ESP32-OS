//! Native RV32IMAC apps from mounted storage. The C interface is versioned;
//! loaded code is trusted and shares the firmware's address space.

use crate::{datei, native_image::Image, prozess, sys};
use core::ffi::c_void;

pub const ABI_VERSION: u32 = 1;
pub const INVALID_APP: i32 = -33;
pub const UNSUPPORTED: i32 = -34;
const MAX_IO: usize = 64 * 1024;
const MAX_TEXT: usize = 4096;

static RUNNER: crate::ProgrammEintrag =
    crate::ProgrammEintrag { name: "native-app", heap_kb: 512, stapel_kb: 64, start: programm };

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
}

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
};

pub fn ist_app(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("eapp"))
}

fn read_image(path: &str) -> Result<Vec<u8>, i32> {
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
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(size as usize).map_err(|_| -30)?;
    bytes.resize(size as usize, 0);
    let (status, count) = datei::lesen(path, 0, &mut bytes);
    if status != datei::OK || count as usize != bytes.len() {
        sys::debug_text(&format!("Native app {path}: incomplete read ({status}, {count}/{size})"));
        return Err(-(datei::FS_FEHLER as i32));
    }
    Ok(bytes)
}

fn validate(bytes: &[u8], path: &str) -> Result<(), i32> {
    Image::parse(bytes).map(|_| ()).map_err(|error| {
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
    let result = prozess::geschuetzt(|| {
        let bytes = read_image(&path)?;
        validate(&bytes, &path)
    });
    if let Err(code) = result {
        return code;
    }
    if !cfg!(all(target_os = "espidf", target_arch = "riscv32")) {
        sys::debug_text("Native app: execution requires an ESP32-P4 firmware build");
        return UNSUPPORTED;
    }
    #[cfg(all(target_os = "espidf", target_arch = "riscv32"))]
    // SAFETY: queries the firmware's fixed memory protection configuration.
    if unsafe { esp32os_app_supported() } == 0 {
        return UNSUPPORTED;
    }
    match prozess::starte_mit(&RUNNER, &request) {
        Ok(pid) => pid as i32,
        Err(crate::StartFehler::KeinSpeicher) => -30,
        Err(crate::StartFehler::ZuVieleProgramme) => -32,
        Err(_) => -31,
    }
}

// Owned by the process table, not a local Drop guard: ESP-IDF task termination
// does not unwind Rust/C stacks. It is freed only after every task has stopped.
pub(crate) struct Executable {
    pointer: usize,
    size: usize,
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
            let bytes = read_image(path).map_err(|code| format!("read failed ({code})"))?;
            let image = Image::parse(&bytes).map_err(|error| error.to_string())?;
            // SAFETY: C helper returns aligned, byte-addressable executable RAM.
            let pointer = unsafe { esp32os_app_alloc(image.memory_size()) };
            if pointer.is_null() {
                return Err("not enough PSRAM for executable image".into());
            }
            let executable = Executable { pointer: pointer as usize, size: image.memory_size() };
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
        if status != 0 {
            panic!("Native app {path} returned {status}");
        }
    }
}

fn invalid(message: &str) -> i32 {
    sys::debug_text(&format!("Native app: {message}"));
    INVALID_APP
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
    let kind = match timeout_ms {
        u32::MAX => sys::warte_ereignis(),
        0 => sys::pruefe_ereignis(),
        ms => sys::warte_ereignis_max(ms.div_ceil(10)),
    };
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
        sys::debug_text(&format!("Native app: read {name} failed ({status})"));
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
        sys::debug_text(&format!("Native app: could not create data directory ({status})"));
        return -(status as i32);
    }
    // SAFETY: caller provides len readable bytes; null is allowed only for zero.
    let bytes = if len == 0 { &[] } else { unsafe { core::slice::from_raw_parts(buffer, len as usize) } };
    let (status, count) = datei::erstellen(name, bytes);
    if status == datei::OK && count == len {
        count as i32
    } else {
        sys::debug_text(&format!("Native app: write {name} failed ({status}, {count}/{len})"));
        -(if status == datei::OK { datei::FS_FEHLER } else { status } as i32)
    }
}

extern "C" fn alloc(size: u32) -> *mut c_void {
    let pointer = sys::speicher_holen(size as usize).cast::<c_void>();
    if pointer.is_null() {
        sys::debug_text("Native app: allocation failed");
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

#[cfg(test)]
mod tests {
    use super::*;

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
