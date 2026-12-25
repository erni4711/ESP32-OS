use super::{FB_BYTES, FB_COUNT, refreshes};
use crate::board::{LCD_H, LCD_W};
use crate::hw::{now_us, zeroed};
use core::ffi::c_void;
use core::sync::atomic::{AtomicBool, Ordering};
use esp_idf_svc::sys::{self, EspError, esp};

const SAMPLES: usize = 32;
const WARMUP: usize = 2;
static DONE: AtomicBool = AtomicBool::new(false);

enum Copier {
    Cpu,
    Ppa(sys::ppa_client_handle_t),
    Axi(sys::async_memcpy_handle_t),
    Dma2d(sys::esp32os_frame_copy_handle_t),
}

unsafe extern "C" fn ppa_done(
    _: sys::ppa_client_handle_t,
    _: *mut sys::ppa_event_data_t,
    _: *mut c_void,
) -> bool {
    DONE.store(true, Ordering::Release);
    false
}

unsafe extern "C" fn axi_done(
    _: sys::async_memcpy_handle_t,
    _: *mut sys::async_memcpy_event_t,
    _: *mut c_void,
) -> bool {
    DONE.store(true, Ordering::Release);
    false
}

unsafe extern "C" fn dma2d_done(_: *mut c_void) -> bool {
    DONE.store(true, Ordering::Release);
    false
}

impl Copier {
    fn new(name: &str) -> Result<Self, EspError> {
        unsafe {
            match name {
                "cpu-memcpy" => Ok(Self::Cpu),
                "ppa-srm" => {
                    let mut config: sys::ppa_client_config_t = zeroed();
                    config.oper_type = sys::ppa_operation_t_PPA_OPERATION_SRM;
                    config.max_pending_trans_num = 1;
                    config.data_burst_length = sys::ppa_data_burst_length_t_PPA_DATA_BURST_LENGTH_128;
                    let mut handle = core::ptr::null_mut();
                    esp!(sys::ppa_register_client(&config, &mut handle))?;
                    let callbacks = sys::ppa_event_callbacks_t { on_trans_done: Some(ppa_done) };
                    if let Err(error) = esp!(sys::ppa_client_register_event_callbacks(handle, &callbacks)) {
                        if let Err(cleanup) = esp!(sys::ppa_unregister_client(handle)) {
                            log::error!("Framebuffer copy benchmark PPA cleanup: {cleanup}");
                        }
                        return Err(error);
                    }
                    Ok(Self::Ppa(handle))
                }
                "axi-gdma" => {
                    let mut config: sys::async_memcpy_config_t = zeroed();
                    config.backlog = 1;
                    config.__bindgen_anon_1.dma_burst_size = 128;
                    let mut handle = core::ptr::null_mut();
                    esp!(sys::esp_async_memcpy_install_gdma_axi(&config, &mut handle))?;
                    Ok(Self::Axi(handle))
                }
                "dma2d-fbcpy" => {
                    let mut handle = core::ptr::null_mut();
                    esp!(sys::esp32os_frame_copy_new(&mut handle))?;
                    Ok(Self::Dma2d(handle))
                }
                _ => Err(EspError::from_infallible::<{ sys::ESP_ERR_INVALID_ARG }>()),
            }
        }
    }

    unsafe fn copy(&self, source: *mut u16, target: *mut u16, w: usize, h: usize) -> Result<(), EspError> {
        unsafe {
            DONE.store(false, Ordering::Release);
            match self {
                Self::Cpu => {
                    core::ptr::copy_nonoverlapping(source, target, w * h);
                    return Ok(());
                }
                Self::Ppa(handle) => {
                    let mut op: sys::ppa_srm_oper_config_t = zeroed();
                    op.in_.buffer = source.cast();
                    op.in_.pic_w = w as u32;
                    op.in_.pic_h = h as u32;
                    op.in_.block_w = w as u32;
                    op.in_.block_h = h as u32;
                    op.in_.__bindgen_anon_1.srm_cm = sys::ppa_srm_color_mode_t_PPA_SRM_COLOR_MODE_RGB565;
                    op.out.buffer = target.cast();
                    op.out.buffer_size = (w * h * 2) as u32;
                    op.out.pic_w = w as u32;
                    op.out.pic_h = h as u32;
                    op.out.__bindgen_anon_1.srm_cm = sys::ppa_srm_color_mode_t_PPA_SRM_COLOR_MODE_RGB565;
                    op.rotation_angle = sys::ppa_srm_rotation_angle_t_PPA_SRM_ROTATION_ANGLE_0;
                    op.scale_x = 1.0;
                    op.scale_y = 1.0;
                    op.mode = sys::ppa_trans_mode_t_PPA_TRANS_MODE_NON_BLOCKING;
                    esp!(sys::ppa_do_scale_rotate_mirror(*handle, &op))?;
                }
                Self::Axi(handle) => {
                    esp!(sys::esp_async_memcpy(
                        *handle, target.cast(), source.cast(), w * h * 2,
                        Some(axi_done), core::ptr::null_mut(),
                    ))?;
                }
                Self::Dma2d(handle) => {
                    esp!(sys::esp32os_frame_copy_submit(
                        *handle, source, target, w, h,
                        Some(dma2d_done), core::ptr::null_mut(),
                    ))?;
                }
            }
            let deadline = now_us() + 2_000_000;
            while !DONE.load(Ordering::Acquire) {
                if now_us() >= deadline {
                    // Continuing would publish a buffer which DMA might still write.
                    log::error!("Framebuffer copy benchmark DMA timed out; restarting before rendering");
                    sys::esp_restart();
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            Ok(())
        }
    }

    fn cache_direction(&self) -> i32 {
        match self {
            Self::Cpu => crate::hw::CACHE_MSYNC_DIR_C2M,
            Self::Ppa(_) | Self::Axi(_) | Self::Dma2d(_) => crate::hw::CACHE_MSYNC_DIR_M2C,
        }
    }

    fn close(self) -> Result<(), EspError> {
        unsafe {
            match self {
                Self::Cpu => Ok(()),
                Self::Ppa(handle) => esp!(sys::ppa_unregister_client(handle)),
                Self::Axi(handle) => esp!(sys::esp_async_memcpy_uninstall(handle)),
                Self::Dma2d(handle) => esp!(sys::esp32os_frame_copy_delete(handle)),
            }
        }
    }
}

fn stats(mut samples: [i64; SAMPLES]) -> [i64; 3] {
    samples.sort_unstable();
    [samples[0], (samples[SAMPLES / 2 - 1] + samples[SAMPLES / 2]) / 2, samples[SAMPLES - 1]]
}

struct Measurement {
    copy_us: [i64; SAMPLES],
    cache_us: [i64; SAMPLES],
    total_us: [i64; SAMPLES],
}

unsafe fn measure_method(
    copier: &Copier, source: *mut u16, target: *mut u16,
) -> Result<Measurement, EspError> {
    let mut copy_us = [0i64; SAMPLES];
    let mut cache_us = [0i64; SAMPLES];
    let mut total_us = [0i64; SAMPLES];
    unsafe {
        // A nonuniform tile catches color conversion, rotation and short-copy errors
        // which the unchanged, solid-color scanout source cannot expose.
        #[repr(align(128))]
        struct Pattern([u16; 256]);
        let mut pattern = Pattern([0; 256]);
        for (i, pixel) in pattern.0.iter_mut().enumerate() {
            *pixel = (i as u16).wrapping_mul(40503).rotate_left(5);
        }
        pattern.0[1..5].copy_from_slice(&[0xffff, 0xf800, 0x07e0, 0x001f]);
        core::ptr::write_bytes(target.cast::<u8>(), 0xa5, FB_BYTES);
        esp!(sys::esp_cache_msync(target.cast(), FB_BYTES, crate::hw::CACHE_MSYNC_DIR_C2M as _))?;
        copier.copy(pattern.0.as_mut_ptr(), target, 16, 16)?;
        esp!(sys::esp_cache_msync(target.cast(), 512, copier.cache_direction()))?;
        let output = core::slice::from_raw_parts(target, LCD_W * LCD_H);
        if output[..256] != pattern.0 || output[256..].iter().any(|&pixel| pixel != 0xa5a5) {
            return Err(EspError::from_infallible::<{ sys::ESP_FAIL }>());
        }

        for sample in 0..SAMPLES + WARMUP {
            core::ptr::write_bytes(target.cast::<u8>(), 0xa5 ^ sample as u8, FB_BYTES);
            esp!(sys::esp_cache_msync(target.cast(), FB_BYTES, crate::hw::CACHE_MSYNC_DIR_C2M as _))?;
            let begin = now_us();
            copier.copy(source, target, LCD_W, LCD_H)?;
            let copied = now_us();
            esp!(sys::esp_cache_msync(target.cast(), FB_BYTES, copier.cache_direction()))?;
            let ready = now_us();
            if core::slice::from_raw_parts(source, LCD_W * LCD_H)
                != core::slice::from_raw_parts(target, LCD_W * LCD_H)
            {
                return Err(EspError::from_infallible::<{ sys::ESP_FAIL }>());
            }
            if sample >= WARMUP {
                copy_us[sample - WARMUP] = copied - begin;
                cache_us[sample - WARMUP] = ready - copied;
                total_us[sample - WARMUP] = ready - begin;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
    Ok(Measurement { copy_us, cache_us, total_us })
}

impl Measurement {
    fn json(&self, name: &str) -> String {
        format!(
        concat!(
            "{{\"name\":\"{}\",\"copy_us\":{:?},\"cache_sync_us\":{:?},",
            "\"copy_and_cache_sync_us\":{:?},\"copy_samples_us\":{:?},\"cache_sync_samples_us\":{:?},",
            "\"cache_sync_direction\":\"{}\",\"completion_wait\":\"{}\",\"pattern_verified\":true}}"
        ),
        name, stats(self.copy_us), stats(self.cache_us), stats(self.total_us), self.copy_us, self.cache_us,
        if name == "cpu-memcpy" { "C2M" } else { "M2C" },
        if name == "cpu-memcpy" { "synchronous" } else { "1ms-sleep-poll" },
        )
    }

    fn timings(&self) -> Result<kern::native_frame_copy::Timings, EspError> {
        let convert = |samples| {
            let values = stats(samples);
            let mut output = [0; 3];
            for (target, value) in output.iter_mut().zip(values) {
                *target = u32::try_from(value)
                    .map_err(|_| EspError::from_infallible::<{ sys::ESP_ERR_INVALID_SIZE }>())?;
            }
            Ok::<_, EspError>(output)
        };
        Ok(kern::native_frame_copy::Timings {
            width: LCD_W as u32, height: LCD_H as u32, bytes: FB_BYTES as u32,
            samples: SAMPLES as u32, verified_copies: (SAMPLES + WARMUP) as u32,
            copy_us: convert(self.copy_us)?, cache_us: convert(self.cache_us)?, ready_us: convert(self.total_us)?,
        })
    }
}

struct Scratch(*mut u16);

impl Scratch {
    fn new() -> Result<Self, EspError> {
        let pointer = unsafe {
            sys::heap_caps_aligned_alloc(128, FB_BYTES, sys::MALLOC_CAP_SPIRAM | sys::MALLOC_CAP_8BIT)
        }.cast::<u16>();
        if pointer.is_null() {
            return Err(EspError::from_infallible::<{ sys::ESP_ERR_NO_MEM }>());
        }
        Ok(Self(pointer))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        unsafe { sys::heap_caps_free(self.0.cast()) };
    }
}

pub(super) fn measure_app(method: u32) -> Result<kern::native_frame_copy::Timings, i32> {
    let names = ["cpu-memcpy", "ppa-srm", "axi-gdma", "dma2d-fbcpy"];
    let name = *names.get(method as usize).ok_or(kern::native::INVALID_APP)?;
    let result = (|| {
        let free = unsafe { sys::heap_caps_get_free_size(sys::MALLOC_CAP_SPIRAM | sys::MALLOC_CAP_8BIT) };
        if free < 2 * FB_BYTES + 2 * 1024 * 1024 {
            return Err(EspError::from_infallible::<{ sys::ESP_ERR_NO_MEM }>());
        }
        let source = Scratch::new()?;
        let target = Scratch::new()?;
        for (i, pixel) in unsafe { core::slice::from_raw_parts_mut(source.0, LCD_W * LCD_H) }.iter_mut().enumerate() {
            *pixel = (i as u16).wrapping_mul(40503).rotate_left(5);
        }
        // Exclude rendering across the complete driver lifecycle, including
        // the strip renderer; LCD scanout keeps reading untouched memory.
        kern::fenster::mit_welt(|_| {
            let copier = Copier::new(name)?;
            let result = unsafe { measure_method(&copier, source.0, target.0) };
            let cleanup = copier.close();
            if let Err(error) = &cleanup {
                log::error!("Framebuffer timing EApp {name} cleanup: {error}");
            }
            cleanup?;
            result?.timings()
        })
    })();
    result.map_err(|error| {
        log::error!("Framebuffer timing EApp {name}: {error}");
        if error.code() == sys::ESP_ERR_NO_MEM { -30 } else { -9 }
    })
}

/// # Safety
/// Both complete DMA buffers must be valid and distinct. The target must not
/// be scanned, queued, pinned, or accessible to any other CPU framebuffer user.
pub(super) unsafe fn measure(source: *mut u16, target: *mut u16) -> Result<String, EspError> {
    let started_us = now_us();
    let refresh_start = refreshes();
    let mut results = Vec::new();
    for name in ["cpu-memcpy", "ppa-srm", "axi-gdma", "dma2d-fbcpy"] {
        let copier = Copier::new(name)?;
        let result = unsafe { measure_method(&copier, source, target) };
        let cleanup = copier.close();
        if let Err(error) = &result {
            log::error!("Framebuffer copy benchmark {name}: {error}");
        }
        if let Err(error) = &cleanup {
            log::error!("Framebuffer copy benchmark {name} cleanup: {error}");
        }
        cleanup?;
        results.push(result?.json(name));
    }
    Ok(format!(
        concat!(
            "{{\"schema_version\":2,\"mode\":\"startup-copy-comparison\",\"bytes\":{},\"buffers\":{},",
            "\"physical_width\":{},\"physical_height\":{},\"samples\":{},\"warmup_copies\":{},",
            "\"verified_copies\":{},\"summary_order\":[\"min\",\"median\",\"max\"],\"methods\":[{}],",
            "\"mmu_page_bytes\":{},\"buffer_page_offsets\":[{},{}],",
            "\"started_us\":{},\"finished_us\":{},\"lcd_refreshes_during_test\":{}}}"
        ),
        FB_BYTES, FB_COUNT, LCD_W, LCD_H, SAMPLES, WARMUP, (SAMPLES + WARMUP) * results.len(),
        results.join(","), sys::CONFIG_MMU_PAGE_SIZE,
        source as usize % sys::CONFIG_MMU_PAGE_SIZE as usize,
        target as usize % sys::CONFIG_MMU_PAGE_SIZE as usize,
        started_us, now_us(), refreshes().wrapping_sub(refresh_start),
    ))
}
