use crate::{App, Error, Result, checked, interface, raw};
use core::marker::PhantomData;

pub struct Scanout<'a> {
    api: &'a raw::ScanoutV1,
    base: &'a raw::Api,
    info: raw::ScanoutInfo,
    active: bool,
    _thread: PhantomData<*mut ()>,
}

pub struct ScanoutFrame<'frame, 'app> {
    display: &'frame mut Scanout<'app>,
    lease: raw::ScanoutLease,
    active: bool,
}

fn complete(code: i32) -> Result<()> {
    match code {
        0 => Ok(()),
        code if code < 0 => Err(Error(code)),
        _ => Err(Error::INVALID),
    }
}

fn validate(info: raw::ScanoutInfo) -> Result<()> {
    if info.width == 0 || info.height == 0 || info.buffers < 2 || info.format != 1 ||
        info.width != info.physical_height || info.height != info.physical_width ||
        info.physical_width.checked_mul(2) != Some(info.stride) ||
        info.stride.checked_mul(info.physical_height) != Some(info.bytes) ||
        info.bytes as usize > isize::MAX as usize ||
        info.alignment < 2 || !info.alignment.is_power_of_two() ||
        !(1..=2).contains(&info.orientation)
    {
        return Err(Error::INVALID);
    }
    Ok(())
}

impl App<'_> {
    pub fn enter_scanout(&self) -> Result<Scanout<'_>> {
        let api: &raw::ScanoutV1 = interface(self.raw_api(), 22, 1)?;
        let mut info = raw::ScanoutInfo::default();
        complete(unsafe { (api.query)(&mut info) })?;
        validate(info)?;
        complete(unsafe { (api.enter)() })?;
        let mut display = Scanout { api, base: self.raw_api(), info, active: true, _thread: PhantomData };
        complete(unsafe { (api.query)(&mut display.info) })?;
        validate(display.info)?;
        Ok(display)
    }
}

impl<'app> Scanout<'app> {
    pub fn geometry(&self) -> raw::ScanoutInfo { self.info }

    pub fn acquire(&mut self) -> Result<ScanoutFrame<'_, 'app>> {
        let mut lease = raw::ScanoutLease::default();
        complete(unsafe { (self.api.acquire)(&mut lease) })?;
        let frame = ScanoutFrame { display: self, lease, active: true };
        if lease.id == 0 || lease.generation == 0 || lease.address == 0 ||
            !lease.address.is_multiple_of(frame.display.info.alignment as usize) ||
            lease.address.checked_add(frame.display.info.bytes as usize).is_none()
        {
            return Err(Error::INVALID);
        }
        Ok(frame)
    }

    pub fn leave(mut self) -> Result<()> {
        complete(unsafe { (self.api.leave)() })?;
        self.active = false;
        Ok(())
    }

    fn log(&self, text: &str) {
        let _ = checked(unsafe { (self.base.log)(text.as_ptr(), text.len() as u32) });
    }
}

impl ScanoutFrame<'_, '_> {
    pub fn pixels(&mut self) -> &mut [u16] {
        // The firmware owns storage; this borrow ends before submission/cancellation.
        unsafe { core::slice::from_raw_parts_mut(self.lease.address as *mut u16, self.display.info.bytes as usize / 2) }
    }

    pub fn present(mut self) -> Result<raw::ScanoutMetrics> {
        let mut metrics = raw::ScanoutMetrics::default();
        complete(unsafe { (self.display.api.present)(self.lease.id, self.lease.generation, &mut metrics) })?;
        self.active = false;
        Ok(metrics)
    }

    pub fn cancel(mut self) -> Result<()> {
        complete(unsafe { (self.display.api.cancel)(self.lease.id, self.lease.generation) })?;
        self.active = false;
        Ok(())
    }
}

impl Drop for ScanoutFrame<'_, '_> {
    fn drop(&mut self) {
        if self.active && unsafe { (self.display.api.cancel)(self.lease.id, self.lease.generation) } != 0 {
            self.display.log("Native scanout lease cancellation failed; ownership retained for recovery");
        }
    }
}

impl Drop for Scanout<'_> {
    fn drop(&mut self) {
        if self.active && unsafe { (self.api.leave)() } != 0 {
            self.log("Native scanout fullscreen exit failed; ownership retained for recovery");
        }
    }
}
