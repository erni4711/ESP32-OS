//! Optional platform-backed framebuffer copy measurements.

use std::sync::{Mutex, OnceLock};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Timings {
    pub width: u32,
    pub height: u32,
    pub bytes: u32,
    pub samples: u32,
    pub verified_copies: u32,
    pub copy_us: [u32; 3],
    pub cache_us: [u32; 3],
    pub ready_us: [u32; 3],
}

pub type Runner = fn(u32) -> Result<Timings, i32>;
static RUNNER: OnceLock<Runner> = OnceLock::new();
static RUNNING: Mutex<()> = Mutex::new(());

pub fn register(runner: Runner) -> bool { RUNNER.set(runner).is_ok() }
pub(crate) fn available() -> bool { RUNNER.get().is_some() }

pub(crate) fn measure(method: u32) -> Result<Timings, i32> {
    if method >= 4 { return Err(crate::native::INVALID_APP); }
    let _guard = RUNNING.try_lock().map_err(|error| match error {
        std::sync::TryLockError::WouldBlock => -35,
        std::sync::TryLockError::Poisoned(_) => crate::native::INVALID_APP,
    })?;
    RUNNER.get().ok_or(crate::native::UNSUPPORTED)?(method)
}

#[cfg(test)]
mod tests {
    use super::*;
    static BARRIER: std::sync::Barrier = std::sync::Barrier::new(2);

    fn runner(method: u32) -> Result<Timings, i32> {
        if method == 1 { return Err(-9); }
        if method == 3 {
            BARRIER.wait();
            BARRIER.wait();
        }
        Ok(Timings { samples: 32, ..Timings::default() })
    }

    #[test]
    fn optional_measurements_validate_serialize_and_propagate_results() {
        assert_eq!(measure(0), Err(crate::native::UNSUPPORTED));
        assert!(register(runner));
        assert!(!register(runner));
        assert_eq!(measure(4), Err(crate::native::INVALID_APP));
        assert_eq!(measure(1), Err(-9));
        assert_eq!(measure(0).unwrap().samples, 32);
        let thread = std::thread::spawn(|| measure(3));
        BARRIER.wait();
        let busy = measure(0);
        BARRIER.wait();
        assert_eq!(thread.join().unwrap().unwrap().samples, 32);
        assert_eq!(busy, Err(-35));
        assert!(measure(0).is_ok(), "lock released after completion");
    }
}
