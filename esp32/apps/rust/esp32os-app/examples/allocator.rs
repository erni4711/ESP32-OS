#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(target_os = "none", no_main)]

#[cfg(target_os = "none")]
extern crate alloc;

#[cfg(target_os = "none")]
use esp32os_app::{App, AppAllocator, Error, Result};

#[cfg(target_os = "none")]
#[global_allocator]
static ALLOCATOR: AppAllocator = AppAllocator::new();

#[cfg(target_os = "none")]
esp32os_app::entry!(run);

#[cfg(target_os = "none")]
fn run(app: &App<'_>, _: &str) -> Result<()> {
    // The host table remains valid until this entry returns.
    unsafe { ALLOCATOR.initialize(app)? };
    let mut message = alloc::vec::Vec::new();
    message.try_reserve_exact(16).map_err(|_| Error(-30))?;
    message.extend_from_slice(b"Allocator works");
    let text = core::str::from_utf8(&message).map_err(|_| Error::INVALID)?;
    app.log(text)?;
    #[cfg(feature = "allocation-stats")]
    {
        let stats = ALLOCATOR.stats();
        app.log(&alloc::format!("Allocator bytes: current={}, peak={}", stats.current_bytes, stats.peak_bytes))?;
    }
    Ok(())
}

#[cfg(not(target_os = "none"))]
fn main() {}
