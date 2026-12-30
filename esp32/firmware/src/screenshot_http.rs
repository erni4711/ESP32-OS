//! Screenshot encoding and the optional framebuffer benchmark HTTP service.

use esp_idf_svc::http::Method;
use esp_idf_svc::http::server::{Configuration, EspHttpConnection, EspHttpServer, Request};
use std::time::Duration;

pub fn start() {
    if !crate::display::COPY_BENCHMARK { return; }
    if let Err(error) = std::thread::Builder::new().name("screenshot_http".into()).stack_size(8192).spawn(service_loop)
    {
        log::error!("Screenshot HTTP: could not start service thread: {error}");
    }
}

fn service_loop() {
    loop {
        let state = kern::wlan::zustand();
        if !state.verbunden || state.ip == [0; 4] {
            std::thread::sleep(Duration::from_secs(1));
            continue;
        }
        if let Err(error) = serve(state.ip) {
            log::error!("Screenshot HTTP: {error}");
            std::thread::sleep(Duration::from_secs(30));
        }
    }
}

fn serve(ip: [u8; 4]) -> Result<(), String> {
    let configuration = Configuration {
        http_port: 80,
        ctrl_port: 32769,
        max_sessions: 1,
        max_open_sockets: 2,
        max_uri_handlers: 1,
        stack_size: 16 * 1024,
        task_caps: esp_idf_svc::sys::MALLOC_CAP_SPIRAM | esp_idf_svc::sys::MALLOC_CAP_8BIT,
        session_timeout: Duration::from_secs(30),
        ..Default::default()
    };
    let mut server = EspHttpServer::new(&configuration).map_err(|error| error.to_string())?;
    server.fn_handler("/framebuffer-copy-benchmark", Method::Get, copy_benchmark)
        .map_err(|error| error.to_string())?;
    log::warn!("Framebuffer benchmark HTTP enabled on port 80");
    loop {
        std::thread::sleep(Duration::from_secs(2));
        let state = kern::wlan::zustand();
        if !state.verbunden || state.ip != ip {
            drop(server);
            return Ok(());
        }
    }
}

fn copy_benchmark(request: Request<&mut EspHttpConnection<'_>>) -> Result<(), String> {
    let (status, reason, content_type, report) = match crate::display::copy_benchmark_report() {
        Some(Ok(report)) => (200, "OK", "application/json", report.as_str()),
        Some(Err(error)) => (500, "Internal Server Error", "text/plain", error.as_str()),
        None => (503, "Service Unavailable", "text/plain", "Framebuffer copy benchmark has not completed"),
    };
    let mut response = request
        .into_response(status, Some(reason), &[("Content-Type", content_type), ("Cache-Control", "no-store")])
        .map_err(|error| error.to_string())?;
    let mut data = report.as_bytes();
    while !data.is_empty() {
        let written = response.write(data).map_err(|error| error.to_string())?;
        if written == 0 {
            return Err("Framebuffer benchmark HTTP: zero-byte write".into());
        }
        data = &data[written..];
    }
    Ok(())
}

pub(crate) fn screenshot(request: Request<&mut EspHttpConnection<'_>>) -> Result<(), String> {
    let fallback = match crate::hardware_jpeg::scanout(65) {
        Ok(Some(image)) => return image_response(request, image.bytes()),
        Ok(None) => "direct-scanout-unavailable".to_string(),
        Err(error) => {
            log::warn!("Screenshot HTTP: hardware JPEG unavailable: {error}");
            format!("hardware-jpeg-failed:{error}")
        }
    };
    let image = match desktop::bildschirmfoto::netz_aufnahme() {
        Ok(image) => image,
        Err(error) => return unavailable(request, &error),
    };
    let (sender, receiver) = std::sync::mpsc::sync_channel::<Vec<u8>>(1);
    // ESP-IDF's HTTP server truncates its stack size to u16. PNG encoding
    // needs a separate PSRAM-backed pthread with a larger stack.
    let mut config = unsafe { esp_idf_svc::sys::esp_pthread_get_default_config() };
    config.stack_size = 256 * 1024;
    config.stack_alloc_caps = esp_idf_svc::sys::MALLOC_CAP_SPIRAM | esp_idf_svc::sys::MALLOC_CAP_8BIT;
    let configured = unsafe { esp_idf_svc::sys::esp_pthread_set_cfg(&config) };
    if configured != 0 {
        return unavailable(request, &format!("encoder thread configuration failed: {configured}"));
    }

    fn image_response(request: Request<&mut EspHttpConnection<'_>>, image: &[u8]) -> Result<(), String> {
        let mut response = request
            .into_response(
                200,
                Some("OK"),
                &[
                    ("Content-Type", "image/jpeg"),
                    ("Cache-Control", "no-store"),
                    ("X-Content-Type-Options", "nosniff"),
                    ("X-ESP32OS-JPEG", "hardware"),
                ],
            )
            .map_err(|error| error.to_string())?;
        let mut remaining = image;
        while !remaining.is_empty() {
            let written = response.write(remaining).map_err(|error| error.to_string())?;
            if written == 0 {
                return Err("Screenshot HTTP: zero-byte JPEG write".into());
            }
            remaining = &remaining[written..];
        }
        Ok(())
    }
    let worker =
        std::thread::Builder::new().name("screenshot_png".into()).stack_size(config.stack_size).spawn(move || {
            desktop::bildschirmfoto::netz_png_ausgeben(&image, |data| {
                sender.send(data.to_vec()).map_err(|_| "Screenshot HTTP: client disconnected".to_string())
            })
        });
    let default = unsafe { esp_idf_svc::sys::esp_pthread_get_default_config() };
    let restored = unsafe { esp_idf_svc::sys::esp_pthread_set_cfg(&default) };
    if restored != 0 {
        log::error!("Screenshot HTTP: could not restore pthread configuration: {restored}");
    }
    let worker = match worker {
        Ok(worker) => worker,
        Err(error) => return unavailable(request, &format!("could not start encoder: {error}")),
    };
    let result = (|| {
        let mut response = request
            .into_response(
                200,
                Some("OK"),
                &[
                    ("Content-Type", "image/png"),
                    ("Cache-Control", "no-store"),
                    ("X-Content-Type-Options", "nosniff"),
                    ("X-ESP32OS-JPEG", &fallback),
                ],
            )
            .map_err(|error| error.to_string())?;
        for data in &receiver {
            let mut remaining = data.as_slice();
            while !remaining.is_empty() {
                let written = response.write(remaining).map_err(|error| error.to_string())?;
                if written == 0 {
                    return Err("Screenshot HTTP: zero-byte write".into());
                }
                remaining = &remaining[written..];
            }
        }
        Ok(())
    })();
    drop(receiver);
    let encoded = worker.join().map_err(|_| "Screenshot HTTP: encoder thread panicked".to_string())?;
    result.and(encoded)
}

fn unavailable(request: Request<&mut EspHttpConnection<'_>>, error: &str) -> Result<(), String> {
    log::error!("Screenshot HTTP: {error}");
    let mut response = request
        .into_response(
            503,
            Some("Service Unavailable"),
            &[("Content-Type", "text/plain"), ("Cache-Control", "no-store")],
        )
        .map_err(|error| error.to_string())?;
    let mut data = b"Screenshot unavailable".as_slice();
    while !data.is_empty() {
        let written = response.write(data).map_err(|error| error.to_string())?;
        if written == 0 {
            return Err("Screenshot HTTP: zero-byte error response".into());
        }
        data = &data[written..];
    }
    Ok(())
}
