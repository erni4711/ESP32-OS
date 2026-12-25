use crate::board::{LCD_H, LCD_W};
use esp_idf_svc::sys::{self, EspError, esp};

pub(super) struct FrameCopy(sys::esp32os_frame_copy_handle_t);

// The display's metadata mutex serializes all access; completion state and
// callbacks are owned by the C handle, including after a timeout.
unsafe impl Send for FrameCopy {}

impl FrameCopy {
    pub(super) fn new() -> Result<Self, EspError> {
        let mut handle = core::ptr::null_mut();
        unsafe { esp!(sys::esp32os_frame_copy_new(&mut handle))? };
        Ok(Self(handle))
    }

    pub(super) fn copy(&mut self, source: &[u16], target: &mut [u16]) -> Result<(), EspError> {
        if source.len() != LCD_W * LCD_H || target.len() != source.len() {
            return Err(EspError::from_infallible::<{ sys::ESP_ERR_INVALID_SIZE }>());
        }
        unsafe {
            esp!(sys::esp32os_frame_copy_wait(
                self.0, source.as_ptr(), target.as_mut_ptr(), LCD_W, LCD_H, 2000,
            ))
        }
    }
}

impl Drop for FrameCopy {
    fn drop(&mut self) {
        if let Err(error) = unsafe { esp!(sys::esp32os_frame_copy_delete(self.0)) } {
            log::error!("LCD framebuffer copy cleanup failed; DMA context retained: {error}");
        }
    }
}
