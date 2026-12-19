//! Validate and relocate an SDK-built app without executing it on the host.
use std::io::Read;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args_os().nth(1).ok_or("usage: check_app PATH.eapp")?;
    let mut bytes = Vec::new();
    std::fs::File::open(path)?.take(kern::native_image::MAX_FILE_SIZE as u64 + 1).read_to_end(&mut bytes)?;
    let image = kern::native_image::Image::parse(&bytes).map_err(|error| error.to_string())?;
    let mut memory = vec![0xA5; image.memory_size()];
    image.load(&mut memory, 0x48000000).map_err(|error| error.to_string())?;
    println!(
        "Valid ABI-1 RV32 app: {} file bytes, {} loaded bytes, entry +0x{:x}",
        bytes.len(),
        memory.len(),
        image.entry_offset()
    );
    Ok(())
}
