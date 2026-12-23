#![cfg_attr(not(test), no_std)]
#![cfg_attr(not(test), no_main)]

#[cfg(not(test))]
#[global_allocator]
static ALLOCATOR: esp32os_app::AppAllocator = esp32os_app::AppAllocator::new();

esp32os_app::entry!(run);

fn run(app: &esp32os_app::App<'_>, arguments: &str) -> esp32os_app::Result<()> {
    #[cfg(not(test))]
    unsafe {
        ALLOCATOR.initialize(app)?;
    }
    hati_gallery::run_camera(app, arguments)
}
