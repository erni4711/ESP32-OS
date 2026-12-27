//! Portrait display on MIPI-DSI (2 lanes), video mode; for the panel see
//! [`crate::board`].
//!
//! Der DSI-Controller liest das Bild selbstständig aus einem Bildspeicher im
//! PSRAM (bei den Waveshare-Zeitwerten rechnerisch 55-mal pro Sekunde; der
//! Zähler [`refreshes`] misst den echten Wert). Zwei Bildspeicher beim LCD-X
//! (einer im HATi-Single-Framebuffer-Profil),
//! drei bei den anderen Boards, jeweils im Wechsel:
//!
//! * [`Display::acquire`] liefert den ältesten, sobald das Display ihn nicht
//!   mehr ausliest – dorthin schreibt der PPA das neue Bild (streifenweise).
//! * [`Display::present`] schaltet um; wirksam wird das mit dem nächsten
//!   Bildanfang (VSync) – kein Zerreissen. Damit ist die Bildrate auch auf die
//!   Bildwiederholrate des Panels begrenzt.
//!
//! The LCD-X path retains the composed screen in its scanout buffers.
//! Application drawing is staged separately by the kernel.

use crate::board::*;
#[cfg(not(feature = "waveshare-lcd-x"))]
use crate::hw::zeroed;
use core::ffi::c_void;
use core::sync::atomic::{AtomicPtr, AtomicU32, AtomicUsize, Ordering};
use esp_idf_svc::sys::{self, EspError, esp};
use pudding_core::present::{FrameOwnershipError, FramePin, ScanoutFrames};
use std::sync::{Arc, Mutex, OnceLock};

mod copy_benchmark;
mod frame_copy;

pub const FB_COUNT: usize = if cfg!(feature = "waveshare-lcd-x") {
    if option_env!("ESP32OS_HATI_SINGLE_FRAME").is_some() { 1 } else { 2 }
} else { 3 };
pub const FB_BYTES: usize = LCD_W * LCD_H * 2;
pub const COPY_BENCHMARK: bool =
    cfg!(feature = "waveshare-lcd-x") && option_env!("ESP32OS_FRAME_COPY_BENCH").is_some();
static COPY_BENCHMARK_REPORT: OnceLock<Result<String, String>> = OnceLock::new();

pub fn copy_benchmark_report() -> Option<&'static Result<String, String>> {
    COPY_BENCHMARK_REPORT.get()
}

pub fn measure_app_copy(method: u32) -> Result<kern::native_frame_copy::Timings, i32> {
    copy_benchmark::measure_app(method)
}

static PSRAM_FRAMEBUFFER_BYTES: AtomicUsize = AtomicUsize::new(0);
#[cfg(feature = "waveshare-lcd-x")]
static FRAMEBUFFER_ADDRESSES: [AtomicUsize; 2] = [AtomicUsize::new(0), AtomicUsize::new(0)];

#[cfg(feature = "waveshare-lcd-x")]
pub fn framebuffer_addresses() -> [usize; 2] {
    std::array::from_fn(|i| FRAMEBUFFER_ADDRESSES[i].load(Ordering::Acquire))
}

/// Pixel bytes in successfully initialized PSRAM display buffers.
pub fn psram_framebuffer_bytes() -> usize {
    PSRAM_FRAMEBUFFER_BYTES.load(Ordering::Acquire)
}

/// Fertig ausgelesene Bilder seit dem Start (Interrupt „refresh done“).
static REFRESHES: AtomicU32 = AtomicU32::new(0);
pub const BUFFERLESS_TRACE: bool =
    cfg!(feature = "waveshare-lcd-x") && option_env!("ESP32OS_BUFFERLOS_TRACE").is_some();
static TRACE_LAST_REFRESH_US: AtomicU32 = AtomicU32::new(0);
static TRACE_MAX_REFRESH_GAP_US: AtomicU32 = AtomicU32::new(0);
static TRACE_MAX_COPY_US: AtomicU32 = AtomicU32::new(0);
static TRACE_MAX_FLUSH_US: AtomicU32 = AtomicU32::new(0);
static TRACE_MAX_SUBMIT_US: AtomicU32 = AtomicU32::new(0);
/// Zeit des letzten Bildwechsels (µs, die unteren 32 Bit).
static BILD_UM: AtomicU32 = AtomicU32::new(0);

#[cfg(not(feature = "waveshare-lcd-x"))]
unsafe extern "C" {
    /// Quelle des Pixeltakts: 480 MHz / Teiler (komponenten/esp32os/dsi_takt.c).
    fn esp32os_dsi_takt(teiler: u32) -> u32;
}
/// Zähler der Bildwechsel des Panels (zum Messen der Wiederholrate).
pub fn refreshes() -> u32 {
    REFRESHES.load(Ordering::Acquire)
}

/// Task, die auf den nächsten Bildwechsel wartet (sonst null).
static WARTET: AtomicPtr<sys::tskTaskControlBlock> = AtomicPtr::new(core::ptr::null_mut());

unsafe extern "C" fn on_refresh_done(
    _panel: sys::esp_lcd_panel_handle_t,
    _edata: *mut sys::esp_lcd_dpi_panel_event_data_t,
    _ctx: *mut c_void,
) -> bool {
    // SAFETY: liest nur die Uhr, auch aus einem Interrupt.
    let now = unsafe { sys::esp_timer_get_time() } as u32;
    BILD_UM.store(now, Ordering::Relaxed);
    if BUFFERLESS_TRACE {
        let previous = TRACE_LAST_REFRESH_US.swap(now, Ordering::Relaxed);
        if previous != 0 {
            TRACE_MAX_REFRESH_GAP_US.fetch_max(now.wrapping_sub(previous), Ordering::Relaxed);
        }
    }
    REFRESHES.fetch_add(1, Ordering::Release);
    // Wartende Task sofort wecken (statt 1-ms-Abfrage).
    let t = WARTET.swap(core::ptr::null_mut(), Ordering::AcqRel);
    let mut geweckt: sys::BaseType_t = 0;
    if !t.is_null() {
        // SAFETY: gültiger Task-Handle (die Task wartet gerade); aus der ISR.
        unsafe { sys::vTaskGenericNotifyGiveFromISR(t, 0, &mut geweckt) };
    }
    geweckt != 0
}

/// Wartet, bis `fertig()` gilt – geweckt vom Bildwechsel-Interrupt.
fn warte_auf_bildwechsel(mut fertig: impl FnMut() -> bool) {
    while !fertig() {
        // SAFETY: eigener Task-Handle; die Benachrichtigung zählt, auch wenn
        // der Interrupt zwischen Eintragen und Warten kommt. Höchstens 2 ms
        // warten (Sicherheitsnetz, falls ein Interrupt verloren ginge).
        unsafe {
            WARTET.store(sys::xTaskGetCurrentTaskHandle(), Ordering::Release);
            if fertig() {
                WARTET.store(core::ptr::null_mut(), Ordering::Release);
                break;
            }
            sys::ulTaskGenericNotifyTake(0, 1, 2);
        }
    }
}

pub struct DirectTrace {
    since_us: i64,
    refreshes: u32,
    frames: u32,
    discarded: u32,
    acquire_us: i64,
    redraw_us: i64,
    present_us: i64,
    last_handoff_us: Option<i64>,
    handoff_gaps: u32,
    handoff_min_us: i64,
    handoff_total_us: i64,
    handoff_max_us: i64,
}

impl DirectTrace {
    pub fn clock() -> i64 {
        if BUFFERLESS_TRACE { crate::hw::now_us() } else { 0 }
    }

    pub fn new() -> Self {
        if BUFFERLESS_TRACE {
            log::warn!("[DEBUG-cyan] bufferless timing diagnostics enabled");
        }
        Self { since_us: Self::clock(), refreshes: refreshes(), frames: 0, discarded: 0,
            acquire_us: 0, redraw_us: 0, present_us: 0, last_handoff_us: None,
            handoff_gaps: 0, handoff_min_us: i64::MAX, handoff_total_us: 0, handoff_max_us: 0 }
    }

    pub fn record(&mut self, acquire_us: i64, redraw_us: i64, present_us: i64, submitted: bool) {
        if !BUFFERLESS_TRACE { return; }
        if submitted {
            self.frames += 1;
            let now = Self::clock();
            if let Some(previous) = self.last_handoff_us {
                let gap = now - previous;
                self.handoff_gaps += 1;
                self.handoff_min_us = self.handoff_min_us.min(gap);
                self.handoff_total_us += gap;
                self.handoff_max_us = self.handoff_max_us.max(gap);
            }
            self.last_handoff_us = Some(now);
        } else {
            self.discarded += 1;
        }
        self.acquire_us = self.acquire_us.max(acquire_us);
        self.redraw_us = self.redraw_us.max(redraw_us);
        self.present_us = self.present_us.max(present_us);
    }

    pub fn report(&mut self) {
        if !BUFFERLESS_TRACE { return; }
        let now = Self::clock();
        let elapsed = now - self.since_us;
        if elapsed < 10_000_000 { return; }
        let counter = refreshes();
        log::info!(
            "[DEBUG-cyan] interval_us={} frames={} discarded={} refreshes={} acquire_max_us={} redraw_max_us={} present_max_us={} seed_copy_max_us={} flush_max_us={} submit_max_us={} refresh_gap_max_us={} handoff_gaps={} handoff_gap_min_us={} handoff_gap_avg_us={} handoff_gap_max_us={}",
            elapsed, self.frames, self.discarded, counter.wrapping_sub(self.refreshes),
            self.acquire_us, self.redraw_us, self.present_us,
            TRACE_MAX_COPY_US.swap(0, Ordering::Relaxed),
            TRACE_MAX_FLUSH_US.swap(0, Ordering::Relaxed),
            TRACE_MAX_SUBMIT_US.swap(0, Ordering::Relaxed),
            TRACE_MAX_REFRESH_GAP_US.swap(0, Ordering::Relaxed),
            self.handoff_gaps,
            if self.handoff_gaps == 0 { 0 } else { self.handoff_min_us },
            self.handoff_total_us.checked_div(i64::from(self.handoff_gaps)).unwrap_or(0),
            self.handoff_max_us,
        );
        *self = Self { since_us: now, refreshes: counter, frames: 0, discarded: 0,
            acquire_us: 0, redraw_us: 0, present_us: 0, last_handoff_us: self.last_handoff_us,
            handoff_gaps: 0, handoff_min_us: i64::MAX, handoff_total_us: 0, handoff_max_us: 0 };
    }
}

fn trace_elapsed_us(start: i64) -> u32 {
    u32::try_from(DirectTrace::clock().saturating_sub(start)).unwrap_or(u32::MAX)
}

/// Die Bildspeicher der Anzeige; sie liegen fest, sobald es `panel` gibt.
fn bildspeicher(panel: sys::esp_lcd_panel_handle_t) -> Result<[*mut u16; FB_COUNT], EspError> {
    // The variadic driver call needs three valid argument slots even when
    // the LCD-X profile requests only one or two framebuffers.
    let mut fb: [*mut c_void; 3] = [core::ptr::null_mut(); 3];
    // SAFETY: gültiges Panel mit FB_COUNT Bildspeichern, je ein Platz dafür.
    esp!(unsafe {
        sys::esp_lcd_dpi_panel_get_frame_buffer(
            panel,
            FB_COUNT as u32,
            &mut fb[0] as *mut *mut c_void,
            &mut fb[1] as *mut *mut c_void,
            &mut fb[2] as *mut *mut c_void,
        )
    })?;
    Ok(core::array::from_fn(|i| fb[i].cast()))
}

/// Bildspeicher mit einer Farbe füllen, bis in den PSRAM.
///
/// # Safety
/// `p` ist einer aus [`bildspeicher`], und niemand sonst schreibt darin.
unsafe fn fuellen(p: *mut u16, farbe: u16) -> Result<(), EspError> {
    // SAFETY: siehe oben; so gross ist jeder.
    unsafe {
        core::slice::from_raw_parts_mut(p, LCD_W * LCD_H).fill(farbe);
        esp!(sys::esp_cache_msync(p.cast(), FB_BYTES, crate::hw::CACHE_MSYNC_DIR_C2M as _))
    }
}

pub struct Display {
    panel: sys::esp_lcd_panel_handle_t,
    /// DBI-Befehlskanal (DCS-Befehle wie Sleep-In, die der HX8394-Treiber
    /// nicht anbietet).
    io: sys::esp_lcd_panel_io_handle_t,
    fbs: [*mut u16; FB_COUNT],
    /// Angezeigter (bzw. ab dem nächsten Bild angezeigter) Bildspeicher.
    shown: usize,
    /// Bildspeicher, in den gerade geschrieben wird.
    target: usize,
    /// `REFRESHES` beim letzten und vorletzten Umschalten.
    last_switch: u32,
    prev_switch: u32,
    brightness: u8,
    legacy_used: bool,
    direct: Option<Arc<DirectShared>>,
    strip_copier: Option<frame_copy::FrameCopy>,
    strip_scanout: Option<Arc<StripScanout>>,
    strip_failed: bool,
}

struct StripScanout {
    state: Mutex<StripScanoutState>,
}

struct StripScanoutState {
    address: usize,
    flip: bool,
    generation: u32,
    strips: [u32; LCD_W.div_ceil(kern::sys::FERN_STREIFEN_H)],
}

impl kern::sys::FernScanout for StripScanout {
    fn streifen(&self, ziel: &mut kern::grafik::Puffer, y: usize, hoehe: usize, gesehen: Option<u32>) -> Result<Option<u32>, String> {
        let state = self.state.lock().map_err(|_| "scanout tracking lock poisoned".to_string())?;
        if ziel.w != LCD_H || hoehe != LCD_W || !y.is_multiple_of(kern::sys::FERN_STREIFEN_H)
            || ziel.h == 0 || y.checked_add(ziel.h).is_none_or(|end| end > hoehe)
            || ziel.h > kern::sys::FERN_STREIFEN_H
        {
            return Err("scanout dimensions do not match the remote screen".to_string());
        }
        let revision = state.strips[y / kern::sys::FERN_STREIFEN_H];
        if gesehen == Some(revision) { return Ok(None); }
        // The same mutex excludes a handoff and reuse of the confirmed buffer.
        let pixel = unsafe { core::slice::from_raw_parts(state.address as *const u16, LCD_W * LCD_H) };
        kern::sys::panel_streifen(pixel, state.flip, ziel, y, hoehe).map_err(str::to_string)?;
        Ok(Some(revision))
    }
}

#[derive(Debug)]
pub enum DirectDisplayError {
    MixedMode,
    Poisoned,
    InvalidFramebuffer,
    Ownership(FrameOwnershipError),
    Driver(EspError),
    Cursor(kern::fenster::DirektZeichenfehler),
    CursorNotReady,
    Target(kern::fenster::DirektZielFehler),
}

struct DirectTracking {
    frames: ScanoutFrames<FB_COUNT>,
    generation: u32,
    flip: [bool; FB_COUNT],
    zeiger: [Option<Arc<kern::fenster::DirektZeiger>>; FB_COUNT],
    failed: bool,
    seeded: Option<usize>,
    copier: frame_copy::FrameCopy,
}

struct DirectShared {
    frames: Mutex<DirectTracking>,
    fbs: [usize; FB_COUNT],
}

/// Shared scanout metadata; pixel storage belongs to the panel driver.
#[derive(Clone)]
pub struct DirectDisplay {
    shared: Arc<DirectShared>,
}

pub struct DirectFrame {
    shared: Arc<DirectShared>,
    index: usize,
    active: bool,
    zeiger: Option<Arc<kern::fenster::DirektZeiger>>,
    zeiger_flip: Option<bool>,
}

pub struct DirectSnapshot {
    shared: Arc<DirectShared>,
    pin: FramePin,
    flip: bool,
    generation: u32,
}

impl DirectDisplay {
    /// Borrow the seeded draw framebuffer; only initialization or cancellation
    /// needs another copy. All handoffs use the kernel's framebuffer exclusion.
    pub fn acquire(&self) -> Result<DirectFrame, DirectDisplayError> {
        kern::fenster::mit_direkt_wechsel(|| {
            let mut state = self.shared.frames.lock().map_err(|_| DirectDisplayError::Poisoned)?;
            if state.failed { return Err(DirectDisplayError::Poisoned); }
            if state.seeded.is_none() {
                self.shared.seed_next(&mut state)?;
            }
            let target = state.seeded.take().expect("draw buffer seeded");
            Ok(DirectFrame {
                shared: Arc::clone(&self.shared), index: target, active: true, zeiger: None, zeiger_flip: None,
            })
        }).map_err(DirectDisplayError::Target)?
    }

    /// Pin the most recently confirmed complete frame until the returned lease is dropped.
    pub fn snapshot(&self) -> Result<DirectSnapshot, DirectDisplayError> {
        let mut state = self.shared.frames.lock().map_err(|_| DirectDisplayError::Poisoned)?;
        if state.failed { return Err(DirectDisplayError::Poisoned); }
        state.frames.frame_complete(refreshes());
        let pin = state.frames.pin_confirmed().map_err(DirectDisplayError::Ownership)?;
        let flip = state.flip[pin.index()];
        Ok(DirectSnapshot { shared: Arc::clone(&self.shared), pin, flip, generation: state.generation })
    }
}

impl DirectShared {
    fn seed_next(&self, state: &mut DirectTracking) -> Result<(), DirectDisplayError> {
        let (target, source) = state.frames.acquire_for_submission().map_err(DirectDisplayError::Ownership)?;
        if let Err(error) = state.frames.ready_to_handoff(target) {
            state.frames.cancel(target).map_err(DirectDisplayError::Ownership)?;
            return Err(DirectDisplayError::Ownership(error));
        }
        let started = DirectTrace::clock();
        // SAFETY: the tracker owns the distinct target exclusively. Readers
        // have drained, and both the world and metadata mutexes remain held.
        let source_pixels = unsafe { core::slice::from_raw_parts(self.fbs[source] as *const u16, LCD_W * LCD_H) };
        let target_pixels = unsafe { core::slice::from_raw_parts_mut(self.fbs[target] as *mut u16, LCD_W * LCD_H) };
        if let Err(error) = state.copier.copy(source_pixels, target_pixels) {
            state.failed = true;
            return Err(DirectDisplayError::Driver(error));
        }
        if BUFFERLESS_TRACE {
            TRACE_MAX_COPY_US.fetch_max(trace_elapsed_us(started), Ordering::Relaxed);
        }
        if let Some(zeiger) = state.zeiger[source].as_ref()
            && let Err(error) = zeiger.wiederherstellen(target_pixels)
        {
            state.failed = true;
            return Err(DirectDisplayError::Cursor(error));
        }
        state.seeded = Some(target);
        Ok(())
    }
}

impl DirectFrame {
    pub fn pixels(&mut self) -> &mut [u16] {
        assert!(self.active, "direct framebuffer lease already submitted");
        assert!(self.zeiger_flip.is_none(), "direct framebuffer cursor already drawn");
        // SAFETY: active leases exclusively own this free framebuffer, and
        // the mutable borrow cannot outlive this lease.
        unsafe { core::slice::from_raw_parts_mut(self.shared.fbs[self.index] as *mut u16, LCD_W * LCD_H) }
    }

    pub fn zeiger_zeichnen(&mut self, flip: bool) -> Result<(), DirectDisplayError> {
        if !self.active || self.zeiger_flip.is_some() {
            return Err(DirectDisplayError::CursorNotReady);
        }
        let zeiger = kern::kern_abschnitt(|| {
            kern::fenster::mit_welt(|w| w.direkt_zeiger_zeichnen(self.pixels(), flip))
        }).map_err(DirectDisplayError::Cursor)?;
        self.zeiger = zeiger.map(Arc::new);
        self.zeiger_flip = Some(flip);
        Ok(())
    }

    /// Submit only after all users of the mutable pixel slice have finished.
    pub fn present(&mut self, display: &mut Display, flip: bool) -> Result<(), DirectDisplayError> {
        if !self.active || !display.direct.as_ref().is_some_and(|s| Arc::ptr_eq(s, &self.shared)) {
            return Err(DirectDisplayError::MixedMode);
        }
        if self.zeiger_flip != Some(flip) {
            return Err(DirectDisplayError::CursorNotReady);
        }
        kern::fenster::mit_direkt_wechsel(|| self.present_locked(display, flip))
            .map_err(DirectDisplayError::Target)?
    }

    fn present_locked(&mut self, display: &mut Display, flip: bool) -> Result<(), DirectDisplayError> {
        let mut state = self.shared.frames.lock().map_err(|_| DirectDisplayError::Poisoned)?;
        if state.failed { return Err(DirectDisplayError::Poisoned); }
        state.frames.ready_to_handoff(self.index).map_err(DirectDisplayError::Ownership)?;
        let fb = self.shared.fbs[self.index] as *mut u16;
        let flush_start = DirectTrace::clock();
        // SAFETY: the tracker reserves this driver framebuffer exclusively.
        unsafe {
            if let Err(e) = esp!(sys::esp_cache_msync(fb.cast(), FB_BYTES, crate::hw::CACHE_MSYNC_DIR_C2M as _)) {
                return Err(DirectDisplayError::Driver(e));
            }
            if BUFFERLESS_TRACE {
                TRACE_MAX_FLUSH_US.fetch_max(trace_elapsed_us(flush_start), Ordering::Relaxed);
            }
            let submit_start = DirectTrace::clock();
            if let Err(e) = esp!(sys::esp_lcd_panel_draw_bitmap(display.panel, 0, 0, LCD_W as i32, LCD_H as i32, fb.cast())) {
                // The driver may have accepted the switch before failing.
                state.failed = true;
                return Err(DirectDisplayError::Driver(e));
            }
            if BUFFERLESS_TRACE {
                TRACE_MAX_SUBMIT_US.fetch_max(trace_elapsed_us(submit_start), Ordering::Relaxed);
            }
        }
        if let Err(e) = state.frames.submitted(self.index, refreshes()) {
            state.failed = true;
            return Err(DirectDisplayError::Ownership(e));
        }
        state.flip[self.index] = flip;
        state.zeiger[self.index] = self.zeiger.take();
        self.active = false;
        let deadline = crate::hw::now_us() + 250_000;
        let mut timed_out = false;
        warte_auf_bildwechsel(|| {
            if state.frames.frame_complete(refreshes()) { return true; }
            timed_out = crate::hw::now_us() >= deadline;
            timed_out
        });
        if timed_out {
            state.failed = true;
            return Err(DirectDisplayError::Driver(EspError::from_infallible::<{ sys::ESP_ERR_TIMEOUT }>()));
        }
        state.generation = state.generation.wrapping_add(1);
        self.shared.seed_next(&mut state)?;
        Ok(())
    }
}

impl Drop for DirectFrame {
    fn drop(&mut self) {
        if !self.active { return; }
        match self.shared.frames.lock() {
            Ok(mut state) if !state.failed => {
                if let Err(e) = state.frames.cancel(self.index) {
                    state.failed = true;
                    log::error!("LCD direct framebuffer cancellation failed: {e:?}");
                }
            }
            _ => log::error!("LCD direct framebuffer tracking failed; restart required"),
        }
    }
}

impl DirectSnapshot {
    pub fn pixels(&self) -> &[u16] {
        // SAFETY: the snapshot pin prevents this framebuffer being rendered
        // into until this lease is dropped.
        unsafe { core::slice::from_raw_parts(self.shared.fbs[self.pin.index()] as *const u16, LCD_W * LCD_H) }
    }

    pub fn flip(&self) -> bool {
        self.flip
    }
}

impl kern::sys::DirektFoto for DirectSnapshot {
    fn pixel(&self) -> &[u16] {
        self.pixels()
    }

    fn flip(&self) -> bool {
        self.flip
    }

    fn revision(&self) -> Option<u32> {
        Some(self.generation)
    }
}

impl kern::sys::DirektFotoQuelle for DirectDisplay {
    fn aufnehmen(&self) -> Result<Box<dyn kern::sys::DirektFoto>, String> {
        self.snapshot().map(|bild| Box::new(bild) as Box<dyn kern::sys::DirektFoto>)
            .map_err(|e| format!("{e:?}"))
    }
}

impl Drop for DirectSnapshot {
    fn drop(&mut self) {
        match self.shared.frames.lock() {
            Ok(mut state) => {
                if let Err(e) = state.frames.unpin(self.pin) {
                    state.failed = true;
                    log::error!("LCD direct snapshot release failed: {e:?}");
                }
            }
            Err(_) => log::error!("LCD direct snapshot tracking failed; restart required"),
        }
    }
}

impl Display {
    pub fn benchmark_copy(&mut self) {
        let report = self.measure_copy().map_err(|error| error.to_string());
        match &report {
            Ok(report) => log::info!("LCD framebuffer copy benchmark: {report}"),
            Err(error) => log::error!("LCD framebuffer copy benchmark failed: {error}"),
        }
        if COPY_BENCHMARK_REPORT.set(report).is_err() {
            log::error!("LCD framebuffer copy benchmark already recorded");
        }
    }

    fn measure_copy(&mut self) -> Result<String, EspError> {
        if FB_COUNT < 2 || self.legacy_used || self.direct.is_some() {
            return Err(EspError::from_infallible::<{ sys::ESP_ERR_INVALID_STATE }>());
        }
        // The DPI driver starts on fb0. Before first acquire, fb1 is private
        // to this startup measurement; only LCD DMA reads fb0.
        unsafe { copy_benchmark::measure(self.fbs[0], self.fbs[1]) }
    }

    pub fn new(fill: u16) -> Result<Self, EspError> {
        // SAFETY: Reihenfolge und Werte wie im Board-Support-Paket von
        // Waveshare; Konfigurationen leben bis zum Ende der Aufrufe, Handles
        // bis zum Programmende.
        unsafe {
            #[cfg(feature = "waveshare-lcd-x")]
            let (panel, io) = {
                const _: () = assert!(sys::CONFIG_BSP_LCD_DPI_BUFFER_NUMS == FB_COUNT as u32);
                const _: () = assert!(sys::CONFIG_BSP_LCD_COLOR_FORMAT_RGB565 == 1);
                const _: () = assert!(sys::CONFIG_BSP_DISPLAY_BRIGHTNESS_LEDC_CH == 1);
                let mut panel = core::ptr::null_mut();
                let mut io = core::ptr::null_mut();
                esp!(sys::bsp_display_new(core::ptr::null(), &mut panel, &mut io))?;
                (panel, io)
            };
            #[cfg(not(feature = "waveshare-lcd-x"))]
            let (panel, io) = {
                // 1) Versorgung der MIPI-D-PHY (LDO-Kanal 3, 2,5 V).
                let mut ldo_cfg: sys::esp_ldo_channel_config_t = zeroed();
                ldo_cfg.chan_id = DSI_PHY_LDO_CHAN;
                ldo_cfg.voltage_mv = DSI_PHY_LDO_MV;
                let mut ldo = core::ptr::null_mut();
                esp!(sys::esp_ldo_acquire_channel(&ldo_cfg, &mut ldo))?;

                // 2) DSI-Bus und Befehlskanal (DBI) für die Initialisierung.
                let mut bus_cfg: sys::esp_lcd_dsi_bus_config_t = zeroed();
                bus_cfg.bus_id = 0;
                bus_cfg.num_data_lanes = DSI_LANES;
                bus_cfg.lane_bit_rate_mbps = DSI_LANE_MBPS as _; // ESP-IDF 5.5: f32
                let mut bus = core::ptr::null_mut();
                esp!(sys::esp_lcd_new_dsi_bus(&bus_cfg, &mut bus))?;
                let mut io_cfg: sys::esp_lcd_dbi_io_config_t = zeroed();
                io_cfg.virtual_channel = 0;
                io_cfg.lcd_cmd_bits = 8;
                io_cfg.lcd_param_bits = 8;
                let mut io = core::ptr::null_mut();
                esp!(sys::esp_lcd_new_panel_io_dbi(bus, &io_cfg, &mut io))?;

                // 3) Videotakt und Bildspeicher (DPI), RGB565, drei Puffer.
                let mut dpi: sys::esp_lcd_dpi_panel_config_t = zeroed();
                dpi.virtual_channel = 0;
                dpi.dpi_clk_src = sys::soc_periph_mipi_dsi_dpi_clk_src_t_MIPI_DSI_DPI_CLK_SRC_DEFAULT;
                dpi.dpi_clock_freq_mhz = DPI_CLOCK_MHZ as _;
                if let Some(t) = DPI_PLL_TEILER {
                    esp32os_dsi_takt(t);
                }
                dpi.pixel_format = sys::lcd_color_rgb_pixel_format_t_LCD_COLOR_PIXEL_FORMAT_RGB565;
                dpi.num_fbs = FB_COUNT as u8;
                dpi.video_timing.h_size = LCD_W as u32;
                dpi.video_timing.v_size = LCD_H as u32;
                dpi.video_timing.hsync_pulse_width = HSYNC_PULSE;
                dpi.video_timing.hsync_back_porch = HSYNC_BACK;
                dpi.video_timing.hsync_front_porch = HSYNC_FRONT;
                dpi.video_timing.vsync_pulse_width = VSYNC_PULSE;
                dpi.video_timing.vsync_back_porch = VSYNC_BACK;
                dpi.video_timing.vsync_front_porch = VSYNC_FRONT;

                // 4) Panel driver (sends the init sequence).
                let panel = create_panel(bus, io, &dpi)?;
                // Dabei wartet er fast nur (0,3 s): solange füllt der andere
                // Kern die Bildspeicher (5,5 MB, danach wären es 0,1 s mehr).
                // Gelesen werden sie erst ab `init`, das Licht ist noch aus.
                let adressen = bildspeicher(panel)?.map(|p| p as usize);
                let fuellt = crate::hw::spawn_pinned(c"fuellen", 1, 3, 4096, move || {
                    let t0 = crate::hw::now_us();
                    adressen.iter().try_for_each(|&p| fuellen(p as *mut u16, fill)).expect("Bildspeicher");
                    log::info!("Panel: Bildspeicher gefüllt in {} ms", (crate::hw::now_us() - t0) / 1000);
                });
                esp!(sys::esp_lcd_panel_reset(panel))?;
                esp!(sys::esp_lcd_panel_init(panel))?;
                // Nicht jeder Treiber kennt An/Aus – ein Fehler hier ist egal.
                let _ = sys::esp_lcd_panel_disp_on_off(panel, true);
                fuellt.join().expect("Bildspeicher");
                (panel, io)
            };

            // 5) Bildspeicher mit der Hintergrundfarbe
            let fbs = bildspeicher(panel)?;
            #[cfg(feature = "waveshare-lcd-x")]
            fbs.iter().try_for_each(|&p| fuellen(p, fill))?;
            // ESP-IDF 5.5: `on_refresh_done` ist veraltet und teilt sich eine
            // Union mit dem Nachfolger `on_frame_buf_complete` (gleiche
            // Bedeutung: Bildspeicher wird nicht mehr gelesen).
            let cbs = sys::esp_lcd_dpi_panel_event_callbacks_t {
                on_color_trans_done: None,
                __bindgen_anon_1: sys::esp_lcd_dpi_panel_event_callbacks_t__bindgen_ty_1 {
                    on_frame_buf_complete: Some(on_refresh_done),
                },
                on_vsync: None,
            };
            esp!(sys::esp_lcd_dpi_panel_register_event_callbacks(panel, &cbs, core::ptr::null_mut()))?;

            let d = Self {
                panel, io, fbs, shown: 0, target: 0, last_switch: 0, prev_switch: 0, brightness: 0,
                legacy_used: false, direct: None, strip_copier: None, strip_scanout: None, strip_failed: false,
            };
            #[cfg(not(feature = "waveshare-lcd-x"))]
            let d = {
                let mut d = d;
                d.backlight_init()?;
                d
            };
            #[cfg(feature = "waveshare-lcd-x")]
            for (slot, &p) in FRAMEBUFFER_ADDRESSES.iter().zip(fbs.iter()) {
                slot.store(p as usize, Ordering::Release);
            }
            PSRAM_FRAMEBUFFER_BYTES.store(FB_COUNT * FB_BYTES, Ordering::Release);
            Ok(d)
        }
    }

    /// Register des Panels lesen (DCS), z. B. 0x05 Fehlerzähler der
    /// DSI-Strecke, 0x0A Betriebszustand, 0x45 aktuelle Zeile.
    pub fn lesen<const N: usize>(&self, cmd: i32) -> Result<[u8; N], i32> {
        let mut b = [0u8; N];
        // SAFETY: gültiger DBI-Kanal aus `new`; der Puffer hat N Byte.
        match unsafe { sys::esp_lcd_panel_io_rx_param(self.io, cmd, b.as_mut_ptr().cast(), N) } {
            0 => Ok(b),
            e => Err(e),
        }
    }

    /// Hintergrundlicht per PWM (LEDC, 5 kHz, 10 Bit, Timer 1, Kanal 1) –
    /// wie im Board-Support-Paket.
    #[cfg(not(feature = "waveshare-lcd-x"))]
    fn backlight_init(&mut self) -> Result<(), EspError> {
        let mut timer: sys::ledc_timer_config_t = zeroed();
        timer.speed_mode = sys::ledc_mode_t_LEDC_LOW_SPEED_MODE;
        timer.duty_resolution = sys::ledc_timer_bit_t_LEDC_TIMER_10_BIT;
        timer.timer_num = sys::ledc_timer_t_LEDC_TIMER_1;
        timer.freq_hz = 5000;
        let mut ch: sys::ledc_channel_config_t = zeroed();
        ch.gpio_num = LCD_BACKLIGHT;
        ch.speed_mode = sys::ledc_mode_t_LEDC_LOW_SPEED_MODE;
        ch.channel = sys::ledc_channel_t_LEDC_CHANNEL_1;
        ch.timer_sel = sys::ledc_timer_t_LEDC_TIMER_1;
        ch.duty = 0;
        // SAFETY: gültige Konfigurationen.
        unsafe {
            esp!(sys::ledc_timer_config(&timer))?;
            esp!(sys::ledc_channel_config(&ch))?;
        }
        Ok(())
    }

    /// Helligkeit 1..=10 (quadratisch, damit die Stufen gleichmässig wirken).
    /// Helligkeit 1..=10; 0 = Hintergrundlicht aus (Bildschirmschoner).
    pub fn set_brightness(&mut self, level: u8) {
        let level = level.min(10);
        if level == self.brightness {
            return;
        }
        self.brightness = level;
        let duty = if level == 0 { 0 } else { (1023 * level as u32 * level as u32 / 100).max(40) };
        // SAFETY: Kanal wurde in `backlight_init` eingerichtet.
        unsafe {
            sys::ledc_set_duty(sys::ledc_mode_t_LEDC_LOW_SPEED_MODE, sys::ledc_channel_t_LEDC_CHANNEL_1, duty);
            sys::ledc_update_duty(sys::ledc_mode_t_LEDC_LOW_SPEED_MODE, sys::ledc_channel_t_LEDC_CHANNEL_1);
        }
    }

    /// Nächster Bildspeicher zum Beschreiben. Wartet, bis das Display ihn
    /// nicht mehr ausliest: Er war bis zum vorletzten Umschalten zu sehen und
    /// ist frei, sobald danach ein Bild fertig ausgelesen wurde.
    /// Panel schlafen legen (DCS Display-Off 0x28 + Sleep-In 0x10) bzw.
    /// wecken (Sleep-Out 0x11, 120 ms laut HX8394-Datenblatt, Display-On
    /// 0x29). Der HX8394-Treiber kennt `disp_sleep` nicht (0x106), daher
    /// direkt über den DBI-Kanal. Ergebnis: ESP-Fehlercodes (0 = ok).
    pub fn schlafen(&mut self, an: bool) -> (i32, i32) {
        // SAFETY: gültiger DBI-Kanal aus `new`, Befehle ohne Parameter.
        unsafe {
            let dcs = |c: i32| sys::esp_lcd_panel_io_tx_param(self.io, c, core::ptr::null(), 0);
            if an {
                let a = dcs(0x28);
                std::thread::sleep(std::time::Duration::from_millis(20));
                let b = dcs(0x10);
                (a, b)
            } else {
                let b = dcs(0x11);
                std::thread::sleep(std::time::Duration::from_millis(120));
                let a = dcs(0x29);
                (a, b)
            }
        }
    }

    pub fn acquire(&mut self) -> *mut u16 {
        assert!(self.direct.is_none(), "legacy acquire after direct mode");
        assert!(!self.strip_failed, "seeded strip display failed; restart required");
        self.legacy_used = true;
        self.target = (self.shown + 1) % FB_COUNT;
        // With two buffers the next target was the front buffer until the
        // most recent switch, not the previous one.
        let ab = if FB_COUNT == 2 { self.last_switch } else { self.prev_switch };
        warte_auf_bildwechsel(|| refreshes().wrapping_sub(ab) != 0);
        self.fbs[self.target]
    }

    /// Wartet, bis das vorige Bild `n` Bildwechsel lang dran war; liefert die
    /// Wartezeit in µs. Auch bei `n` = 1: Früher umzuschalten hiesse, dass
    /// manche Bilder nie zu sehen sind – die Bewegung springt dann, und das
    /// Spiel rechnet mehr Bilder, als das Display zeigt.
    pub fn abwarten(&self, n: u32) -> u32 {
        let t0 = crate::hw::now_us();
        let last = self.last_switch;
        warte_auf_bildwechsel(|| refreshes().wrapping_sub(last) >= n.max(1));
        (crate::hw::now_us() - t0) as u32
    }

    /// Zeigt den mit [`Display::acquire`] geholten Bildspeicher ab dem
    /// nächsten Bildanfang an, aber frühestens `n` Bildwechsel nach dem
    /// vorigen Bild. Liefert den Bildwechsel-Zähler, ab dem er zu sehen ist
    /// (für gleichmässigen Spieltakt, siehe `FramePacer`).
    pub fn present_nach(&mut self, n: u32) -> u32 {
        self.abwarten(n);
        self.present()
    }

    /// H5: Wartet, bis ein Bildspeicher frei ist, und liefert seine Nummer
    /// und den Zeiger. `gleich`: erst, wenn das vorige Bild zu sehen ist –
    /// so beginnt die Arbeit kurz nach dem Bildwechsel, mit der neuesten
    /// Berührung, und das Bild ist beim nächsten Wechsel zu sehen. Sonst
    /// schon vorher (dritter Bildspeicher, wenn die Arbeit länger dauert).
    pub fn frei(&mut self, gleich: bool) -> (usize, *mut u16) {
        assert!(FB_COUNT >= 2 && self.direct.is_none() && self.strip_copier.is_none(), "tile framebuffer mode unavailable");
        self.legacy_used = true;
        // With only two buffers the retired front is not free until the
        // last submitted switch completes, even when starting early.
        let ab = if gleich || FB_COUNT == 2 { self.last_switch } else { self.prev_switch };
        warte_auf_bildwechsel(|| refreshes().wrapping_sub(ab) != 0);
        self.target = (self.shown + 1) % FB_COUNT;
        (self.target, self.fbs[self.target])
    }

    /// H5: Um wie viele µs ein Bild, das jetzt beginnt, dem Takt voraus ist:
    /// Wartet das vorige noch auf seinen Bildwechsel, ist es erst einen
    /// später dran.
    pub fn voraus(&self, periode_us: u32) -> u32 {
        if refreshes() != self.last_switch {
            return 0;
        }
        periode_us.saturating_sub((crate::hw::now_us() as u32).wrapping_sub(BILD_UM.load(Ordering::Relaxed)))
    }

    /// H5: Den Bildspeicher aus [`Display::frei`] zeigen. Die 2D-DMA hat ihn
    /// geschrieben, im Cache steht nichts davon: Eine Zeile Abgleich genügt
    /// zum Umschalten (das ganze Bild kostete bis zu 1 ms).
    pub fn zeigen(&mut self) -> u32 {
        let last = self.last_switch;
        // das vorige Bild kommt auf jeden Fall dran
        warte_auf_bildwechsel(|| refreshes().wrapping_sub(last) != 0);
        self.umschalten(1)
    }

    /// Bis zum nächsten Bildwechsel warten.
    pub fn bildwechsel_abwarten(&self) {
        let ab = refreshes();
        warte_auf_bildwechsel(|| refreshes() != ab);
    }

    /// H5: Ist das letzte Bild zu sehen und nichts unterwegs? Dann der
    /// gezeigte Bildspeicher und die beiden freien, der nächste zuerst.
    pub fn ruhig(&self) -> Option<[(usize, *mut u16); FB_COUNT]> {
        (refreshes().wrapping_sub(self.last_switch) != 0).then(|| core::array::from_fn(|i| (self.shown + i) % FB_COUNT).map(|i| (i, self.fbs[i])))
    }

    /// Der gerade angezeigte Bildspeicher (für Bildschirmfotos).
    pub fn gezeigt(&self) -> *const u16 {
        assert!(self.direct.is_none(), "legacy snapshot after direct mode");
        self.fbs[self.shown]
    }

    /// … und seine Nummer.
    pub fn gezeigt_nr(&self) -> usize {
        self.shown
    }

    pub fn present(&mut self) -> u32 {
        self.umschalten(LCD_H as i32)
    }

    /// Dasselbe, wenn im Cache nichts mehr von diesem Bild steht: Eine Zeile
    /// Abgleich genügt wie bei [`Display::zeigen`].
    pub fn present_sauber(&mut self) -> u32 {
        self.umschalten(1)
    }

    fn umschalten(&mut self, zeilen: i32) -> u32 {
        assert!(self.direct.is_none(), "legacy present after direct mode");
        assert!(self.strip_copier.is_none(), "seeded strips require confirmed handoff");
        self.legacy_used = true;
        // SAFETY: Der Zeiger ist ein Bildspeicher des Treibers → er schaltet
        // nur um (kein Kopieren, nur Cache-Abgleich).
        unsafe {
            sys::esp_lcd_panel_draw_bitmap(
                self.panel,
                0,
                0,
                LCD_W as i32,
                zeilen,
                self.fbs[self.target] as *const c_void,
            );
        }
        self.shown = self.target;
        self.prev_switch = self.last_switch;
        self.last_switch = refreshes();
        // Umgeschaltet wird am Ende des laufenden Bildes.
        self.last_switch.wrapping_add(1)
    }

    pub fn enable_seeded_strips(&mut self) -> Result<(), EspError> {
        if FB_COUNT != 2 || self.direct.is_some() || self.legacy_used || self.strip_copier.is_some() {
            return Err(EspError::from_infallible::<{ sys::ESP_ERR_INVALID_STATE }>());
        }
        let copier = frame_copy::FrameCopy::new()?;
        let source = Arc::new(StripScanout {
            state: Mutex::new(StripScanoutState {
                address: self.fbs[self.shown] as usize, flip: false, generation: 0,
                strips: [0; LCD_W.div_ceil(kern::sys::FERN_STREIFEN_H)],
            }),
        });
        if kern::sys::fern_scanout_setzen(source.clone()).is_err() {
            return Err(EspError::from_infallible::<{ sys::ESP_ERR_INVALID_STATE }>());
        }
        self.strip_copier = Some(copier);
        self.strip_scanout = Some(source);
        Ok(())
    }

    /// Confirm scanout before copying into the retired front buffer. Drawing
    /// and benchmark DMA stay excluded until the next backbuffer is initialized.
    pub fn present_seeded_strips_nach(
        &mut self, n: u32, flip: bool, dirty: &[bool; LCD_W.div_ceil(kern::sys::FERN_STREIFEN_H)],
    ) -> Result<u32, EspError> {
        if self.strip_failed || self.strip_copier.is_none() || self.direct.is_some() {
            return Err(EspError::from_infallible::<{ sys::ESP_ERR_INVALID_STATE }>());
        }
        let result = kern::kern_abschnitt(|| kern::fenster::mit_welt(|_| {
            let mut scanout = self.strip_scanout.as_ref()
                .expect("seeded strip scanout registered").state.lock()
                .map_err(|_| EspError::from_infallible::<{ sys::ESP_ERR_INVALID_STATE }>())?;
            if n > 1 {
                let last = self.last_switch;
                warte_auf_bildwechsel(|| refreshes().wrapping_sub(last) >= n);
            }
            let retired = self.shown;
            if retired == self.target {
                return Err(EspError::from_infallible::<{ sys::ESP_ERR_INVALID_STATE }>());
            }
            // SAFETY: acquire reserved this complete driver-owned framebuffer.
            unsafe {
                esp!(sys::esp_lcd_panel_draw_bitmap(
                    self.panel, 0, 0, LCD_W as i32, LCD_H as i32,
                    self.fbs[self.target].cast(),
                ))?;
            }
            let submitted = refreshes();
            let deadline = std::time::Instant::now() + std::time::Duration::from_millis(250);
            warte_auf_bildwechsel(|| refreshes().wrapping_sub(submitted) >= 2
                || std::time::Instant::now() >= deadline);
            if refreshes().wrapping_sub(submitted) < 2 {
                return Err(EspError::from_infallible::<{ sys::ESP_ERR_TIMEOUT }>());
            }
            self.shown = self.target;
            self.prev_switch = self.last_switch;
            self.last_switch = submitted;
            // SAFETY: two completion callbacks retired the distinct old front.
            // The main thread owns physical writes; the world lock excludes
            // rendering and benchmark submission across the complete handoff.
            let source = unsafe { core::slice::from_raw_parts(self.fbs[self.shown], LCD_W * LCD_H) };
            let target = unsafe { core::slice::from_raw_parts_mut(self.fbs[retired], LCD_W * LCD_H) };
            self.strip_copier.as_mut().expect("strip copier enabled").copy(source, target)?;
            scanout.generation = scanout.generation.wrapping_add(1);
            let generation = scanout.generation;
            let flip_changed = scanout.flip != flip;
            for (revision, changed) in scanout.strips.iter_mut().zip(dirty) {
                if *changed || flip_changed { *revision = generation; }
            }
            scanout.address = self.fbs[self.shown] as usize;
            scanout.flip = flip;
            Ok(submitted.wrapping_add(1))
        }));
        if result.is_err() { self.strip_failed = true; }
        result
    }

    /// Direct rendering must be selected before any legacy frame is acquired.
    pub fn enable_direct(&mut self) -> Result<DirectDisplay, DirectDisplayError> {
        if FB_COUNT < 2 {
            return Err(DirectDisplayError::InvalidFramebuffer);
        }
        if self.legacy_used || self.strip_copier.is_some() {
            return Err(DirectDisplayError::MixedMode);
        }
        if let Some(shared) = self.direct.as_ref() {
            return Ok(DirectDisplay { shared: Arc::clone(shared) });
        }
        let addresses = self.fbs.map(|p| p as usize);
        for (i, &start) in addresses.iter().enumerate() {
            let Some(end) = start.checked_add(FB_BYTES) else { return Err(DirectDisplayError::InvalidFramebuffer) };
            if start == 0 || !start.is_multiple_of(core::mem::align_of::<u16>()) {
                return Err(DirectDisplayError::InvalidFramebuffer);
            }
            if addresses[..i].iter().any(|&other| {
                other.checked_add(FB_BYTES).is_none_or(|other_end| start < other_end && other < end)
            }) {
                return Err(DirectDisplayError::InvalidFramebuffer);
            }
        }
        let shared = Arc::new(DirectShared {
            frames: Mutex::new(DirectTracking {
                frames: ScanoutFrames::default(), generation: 0, flip: [false; FB_COUNT],
                zeiger: std::array::from_fn(|_| None), failed: false, seeded: None,
                copier: frame_copy::FrameCopy::new().map_err(DirectDisplayError::Driver)?,
            }),
            fbs: addresses,
        });
        self.direct = Some(Arc::clone(&shared));
        log::info!("LCD-X: {} scanout framebuffers; no display backbuffer", FB_COUNT);
        Ok(DirectDisplay { shared })
    }
}
