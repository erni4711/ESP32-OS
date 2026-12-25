#![cfg_attr(not(test), no_std)]
#![cfg_attr(not(test), no_main)]

use core::fmt::{self, Write};
use esp32os_app::{
    App, BUTTON_CLOSE, EVENT_BUTTON, EVENT_REDRAW, Error, FrameCopyMethod, FrameCopyTimings,
    Result, WAIT_FOREVER,
};

esp32os_app::entry!(run);

#[cfg(test)]
mod tests;

const METHODS: [(FrameCopyMethod, &str); 4] = [
    (FrameCopyMethod::Cpu, "CPU memcpy"),
    (FrameCopyMethod::Ppa, "PPA SRM"),
    (FrameCopyMethod::AxiGdma, "AXI-GDMA"),
    (FrameCopyMethod::Dma2d, "DMA2D"),
];
type Results = [Option<Result<FrameCopyTimings>>; 4];

struct Text {
    bytes: [u8; 160],
    length: usize,
}

impl Write for Text {
    fn write_str(&mut self, value: &str) -> fmt::Result {
        let end = self.length.checked_add(value.len()).ok_or(fmt::Error)?;
        let output = self.bytes.get_mut(self.length..end).ok_or(fmt::Error)?;
        output.copy_from_slice(value.as_bytes());
        self.length = end;
        Ok(())
    }
}

fn text(app: &App<'_>, x: i32, y: i32, color: u32, arguments: fmt::Arguments<'_>) -> Result<()> {
    let mut buffer = Text { bytes: [0; 160], length: 0 };
    buffer.write_fmt(arguments).map_err(|_| Error::TOO_SMALL)?;
    app.text(x, y, color, core::str::from_utf8(&buffer.bytes[..buffer.length]).map_err(|_| Error::INVALID)?)
}

fn timings(app: &App<'_>, x: i32, y: i32, values: [u32; 3]) -> Result<()> {
    text(app, x, y, 0x202020, format_args!(
        "{}.{:03} / {}.{:03} / {}.{:03}",
        values[0] / 1000, values[0] % 1000,
        values[1] / 1000, values[1] % 1000,
        values[2] / 1000, values[2] % 1000,
    ))
}

fn draw(app: &App<'_>, results: &Results, capability_error: Option<Error>, running: Option<usize>) -> Result<()> {
    app.redraw(true)?;
    app.window(32, 24, 1040, 600, "Framebuffer timings")?;
    app.text(16, 16, 0x202020, "Fresh scratch-buffer measurements; works with the strip-based LCD-X renderer")?;
    app.text(16, 46, 0x404040, "Minimum / median / maximum, milliseconds (not VSync or complete swap latency)")?;
    app.text(16, 84, 0x202020, "Method")?;
    app.text(208, 84, 0x202020, "Copy/completion")?;
    app.text(480, 84, 0x202020, "Post-copy cache")?;
    app.text(748, 84, 0x202020, "Copy + cache")?;
    for (index, (_, name)) in METHODS.iter().enumerate() {
        let y = 124 + index as i32 * 38;
        app.text(16, y, 0x202020, name)?;
        match results[index] {
            Some(Ok(value)) => {
                timings(app, 208, y, value.copy_us)?;
                timings(app, 480, y, value.cache_us)?;
                timings(app, 748, y, value.ready_us)?;
            }
            Some(Err(error)) => text(app, 208, y, 0xB02020, format_args!(
                "Error {}: {}", error.0,
                if error.0 == -30 { "insufficient PSRAM (about 6 MiB free required)" } else { "copy/verification or driver failure" },
            ))?,
            None => app.text(208, y, 0x606060, if running == Some(index) { "Measuring..." } else { "Not measured" })?,
        }
    }
    if let Some(value) = results.iter().find_map(|value| value.as_ref().and_then(|value| value.as_ref().ok())) {
        text(app, 16, 292, 0x303030, format_args!(
            "{} x {} RGB565, {} bytes; {} samples + 2 warmups, {} full copies verified per successful method",
            value.width, value.height, value.bytes, value.samples, value.verified_copies,
        ))?;
    }
    app.text(16, 326, 0x404040, "CPU: cached memcpy + writeback. PPA: unscaled/unrotated image transfer.")?;
    app.text(16, 352, 0x404040, "AXI-GDMA: async memory copy. DMA2D: framebuffer-specific 2D copy.")?;
    app.text(16, 378, 0x404040, "DMA copy includes cache preparation and 1-ms completion polling; cache column is final invalidate only.")?;
    app.text(16, 404, 0x404040, "Two private full-frame PSRAM buffers; displayed pixels are never used as scratch space.")?;
    if let Some(error) = capability_error {
        text(app, 16, 444, 0xB02020, format_args!(
            "Benchmark unavailable ({}) - update LCD-X firmware; atomic rendering is not required.", error.0,
        ))?;
    } else if let Some(index) = running {
        text(app, 16, 444, 0x303030, format_args!("Running {} ({}/4); drawing pauses during this method.", METHODS[index].1, index + 1))?;
    } else {
        app.text(16, 444, 0x303030, "Each method pauses drawing for several seconds. A DMA timeout safely restarts the device.")?;
        app.button(16, 484, 210, 44, 2, 0x3A7BD5)?;
        app.text(34, 498, 0xFFFFFF, "Measure again / start")?;
    }
    app.redraw(false)
}

fn run(app: &App<'_>, _arguments: &str) -> Result<()> {
    let benchmark = app.frame_copy_benchmark();
    let capability_error = benchmark.as_ref().err().copied();
    let mut results = [None; 4];
    draw(app, &results, capability_error, None)?;
    loop {
        let event = app.event(WAIT_FOREVER)?;
        if event.kind == EVENT_BUTTON && event.value == BUTTON_CLOSE { return Ok(()); }
        if event.kind == EVENT_BUTTON && event.value == 2 {
            if let Ok(benchmark) = &benchmark {
                let clock = app.clock_with_sleep()?;
                results = [None; 4];
                for (index, (method, _)) in METHODS.iter().enumerate() {
                    draw(app, &results, None, Some(index))?;
                    clock.sleep_ms(100)?;
                    results[index] = Some(benchmark.measure(*method));
                    let pending = app.event(0)?;
                    if pending.kind == EVENT_BUTTON && pending.value == BUTTON_CLOSE { return Ok(()); }
                }
            }
        }
        if event.kind == EVENT_REDRAW || event.kind == EVENT_BUTTON {
            draw(app, &results, capability_error, None)?;
        }
    }
}
