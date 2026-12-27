use alloc::vec::Vec;
use esp32os_app::{App, EVENT_BUTTON, EVENT_TIMEOUT, Error, Event, Result};
use hati_core::gallery::MediaClient;
use hati_ipc::{DocumentTransport, LvglScene};

use super::{EventHandler, Source, UiWait, camera_names, log_fetch_error, media};
use crate::{CLOSE, NEXT, PREVIOUS, RETRY};

type Client<'a, 'b, 'c> = MediaClient<&'a mut DocumentTransport<'b, EventHandler<'c>>>;

fn next(client: &mut Client<'_, '_, '_>, wait: &mut UiWait<'_, '_>, timeout: u32) -> Result<Event> {
    let ipc = wait.app.ipc_with_headless_wait()?;
    let clock = wait.app.clock()?;
    let deadline = crate::now_ms(&clock).saturating_add(u64::from(timeout));
    loop {
        while client.transport_mut().dispatch_one()? {}
        if let Some(event) = wait.pending.borrow_mut().pop() {
            return Ok(event);
        }
        let event = wait.app.event(0)?;
        if event.kind != EVENT_TIMEOUT && event.kind != esp32os_app::EVENT_IPC_READY {
            wait.pending.borrow_mut().push(event)?;
            continue;
        }
        let now = crate::now_ms(&clock);
        if now >= deadline {
            return Ok(Event { kind: EVENT_TIMEOUT, ..Event::default() });
        }
        ipc.wait_ready((deadline - now).min(25) as u32)?;
    }
}

fn scene_result(wait: &UiWait<'_, '_>, result: core::result::Result<(), hati_ipc::ExchangeError>) -> Result<()> {
    result.map_err(
        |error| {
            if wait.pending.borrow().lvgl_closed { Error::CANCELLED } else { wait.exchange_error(error) }
        },
    )
}

fn heading(
    scene: &LvglScene,
    client: &mut Client<'_, '_, '_>,
    wait: &UiWait<'_, '_>,
    size: (u32, u32),
    title: &str,
    preserve_images: bool,
) -> Result<()> {
    if preserve_images {
        scene_result(wait, scene.clear_widgets(client.transport_mut()))?;
    } else {
        scene_result(wait, scene.clear(client.transport_mut()))?;
    }
    scene_result(wait, scene.label(client.transport_mut(), 8, 10, 0xffffff, display_text(title)))?;
    let x = i16::try_from(size.0.checked_sub(56).ok_or(Error::INVALID)?).map_err(|_| Error::INVALID)?;
    scene_result(wait, scene.button(client.transport_mut(), x, 4, 48, 32, CLOSE, 0x7d3030, "X"))
}

fn display_text(text: &str) -> &str {
    let mut end = text.len().min(esp32os_lvgl_protocol::MAX_SCENE_TEXT_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn picker(
    app: &App<'_>,
    scene: &LvglScene,
    client: &mut Client<'_, '_, '_>,
    wait: &mut UiWait<'_, '_>,
    epoch: u64,
    size: (u32, u32),
) -> Result<()> {
    use crate::sd_browser::{ENTRY, PAGE_NEXT, PAGE_PREVIOUS};
    let names = match camera_names(app, client, wait, epoch) {
        Err(Error::CANCELLED) if wait.pending.borrow().has_close() => return Ok(()),
        result => result?,
    };
    let rows = crate::sd_browser::rows(size);
    let width = u16::try_from(size.0.checked_sub(16).ok_or(Error::INVALID)?).map_err(|_| Error::INVALID)?;
    let bottom = i16::try_from(size.1.checked_sub(48).ok_or(Error::INVALID)?).map_err(|_| Error::INVALID)?;
    let mut page = 0usize;
    loop {
        heading(scene, client, wait, size, "Home Assistant cameras", false)?;
        if names.is_empty() {
            scene_result(wait, scene.label(client.transport_mut(), 16, 54, 0xffffff, "No cameras found"))?;
        }
        for (row, name) in names.iter().skip(page * rows).take(rows).enumerate() {
            let y = i16::try_from(44 + row * 36).map_err(|_| Error::INVALID)?;
            scene_result(
                wait,
                scene.button(client.transport_mut(), 8, y, width, 32, ENTRY + row as u32, 0x263345, name),
            )?;
        }
        for (id, x, label) in [(PAGE_PREVIOUS, 8, "<"), (PAGE_NEXT, 76, ">")] {
            scene_result(wait, scene.button(client.transport_mut(), x, bottom, 60, 40, id, 0x263345, label))?;
        }
        loop {
            let event = next(client, wait, u32::MAX)?;
            if event.kind != EVENT_BUTTON {
                continue;
            }
            match event.value {
                esp32os_app::BUTTON_CLOSE | CLOSE => return Ok(()),
                PAGE_PREVIOUS if page > 0 => {
                    page -= 1;
                    break;
                }
                PAGE_NEXT if (page + 1) * rows < names.len() => {
                    page += 1;
                    break;
                }
                id if id >= ENTRY && id - ENTRY < rows as u32 => {
                    if let Some(name) = names.get(page * rows + (id - ENTRY) as usize) {
                        playback(app, scene, client, wait, epoch, size, name)?;
                        if wait.pending.borrow().lvgl_closed {
                            return Ok(());
                        }
                        break;
                    }
                }
                _ => {}
            }
        }
    }
}

fn image(
    scene: &LvglScene,
    client: &mut Client<'_, '_, '_>,
    wait: &UiWait<'_, '_>,
    size: (u32, u32),
    source: (u16, u16),
    pixels: &[u32],
) -> Result<()> {
    let mut scaler = hati_core::gallery_scale::Scaler::new((u32::from(source.0), u32::from(source.1)), size, [0; 3])
        .ok_or(Error::INVALID)?;
    let (x, y, width, height) = scaler.geometry();
    scene_result(
        wait,
        scene.image_begin(
            client.transport_mut(),
            i16::try_from(x).map_err(|_| Error::INVALID)?,
            i16::try_from(y).map_err(|_| Error::INVALID)?,
            u16::try_from(width).map_err(|_| Error::INVALID)?,
            u16::try_from(height).map_err(|_| Error::INVALID)?,
        ),
    )?;
    let mut line = Vec::new();
    line.try_reserve_exact(width as usize * 2).map_err(|_| Error(-30))?;
    line.resize(width as usize * 2, 0);
    let mut batch = Vec::new();
    batch.try_reserve_exact(esp32os_lvgl_protocol::MAX_IMAGE_CHUNK_BYTES).map_err(|_| Error(-30))?;
    let mut offset = 0u32;
    for (row, pixels) in pixels.chunks_exact(usize::from(source.0)).enumerate() {
        scaler
            .row(row as u32, pixels, &mut line, |_, bytes| {
                if wait.pending.borrow().has_close() {
                    return Err(Error::CANCELLED);
                }
                let mut remaining = bytes;
                while !remaining.is_empty() {
                    let count = remaining.len().min(esp32os_lvgl_protocol::MAX_IMAGE_CHUNK_BYTES - batch.len());
                    batch.extend_from_slice(&remaining[..count]);
                    remaining = &remaining[count..];
                    if batch.len() == esp32os_lvgl_protocol::MAX_IMAGE_CHUNK_BYTES {
                        scene_result(wait, scene.image_write(client.transport_mut(), offset, &batch))?;
                        offset = offset.checked_add(batch.len() as u32).ok_or(Error::INVALID)?;
                        batch.clear();
                    }
                }
                Ok(())
            })
            .map_err(|error| match error {
                hati_core::gallery_scale::Error::Invalid => Error::INVALID,
                hati_core::gallery_scale::Error::Output(error) => error,
            })?;
    }
    if !scaler.complete() {
        return Err(Error::INVALID);
    }
    if !batch.is_empty() {
        scene_result(wait, scene.image_write(client.transport_mut(), offset, &batch))?;
    }
    if wait.pending.borrow().has_close() {
        return Err(Error::CANCELLED);
    }
    scene_result(wait, scene.image_commit(client.transport_mut()))
}

fn playback_controls(
    scene: &LvglScene,
    client: &mut Client<'_, '_, '_>,
    wait: &UiWait<'_, '_>,
    size: (u32, u32),
    title: &str,
    entity: &str,
    visible: bool,
    error: Option<Error>,
) -> Result<()> {
    heading(scene, client, wait, size, title, true)?;
    scene_result(wait, scene.label(client.transport_mut(), 8, 28, 0xffffff, display_text(entity)))?;
    if visible {
        let bottom = i16::try_from(size.1.checked_sub(56).ok_or(Error::INVALID)?).map_err(|_| Error::INVALID)?;
        for (id, x, text) in [(PREVIOUS, 8, "Prev"), (NEXT, 96, "Next"), (RETRY, 184, "Retry")] {
            scene_result(wait, scene.button(client.transport_mut(), x, bottom, 80, 48, id, 0x263345, text))?;
        }
    }
    if let Some(error) = error {
        scene_result(wait, scene.label(client.transport_mut(), 8, 56, 0xffb0a0, crate::image_error_message(error)))?;
    }
    Ok(())
}

struct PlaybackUi<'a> {
    title: &'a str,
    name: &'a str,
    controls: &'a mut crate::Controls,
    error: Option<Error>,
}

impl PlaybackUi<'_> {
    fn draw(&self, scene: &LvglScene, client: &mut Client<'_, '_, '_>, wait: &UiWait<'_, '_>, size: (u32, u32)) -> Result<()> {
        playback_controls(scene, client, wait, size, self.title, self.name, self.controls.visible, self.error)
    }

    fn update(
        &mut self, scene: &LvglScene, client: &mut Client<'_, '_, '_>, wait: &UiWait<'_, '_>,
        size: (u32, u32), event: Event, now: u64,
    ) -> Result<()> {
        if self.controls.update(event, now) {
            self.draw(scene, client, wait, size)?;
        }
        Ok(())
    }
}

fn consume_cancel(wait: &UiWait<'_, '_>) -> bool {
    let mut pending = wait.pending.borrow_mut();
    while let Some(event) = pending.pop() {
        if event.kind == EVENT_BUTTON && matches!(event.value, esp32os_app::BUTTON_CLOSE | CLOSE) {
            return true;
        }
    }
    false
}

fn playback(
    app: &App<'_>,
    scene: &LvglScene,
    client: &mut Client<'_, '_, '_>,
    wait: &mut UiWait<'_, '_>,
    epoch: u64,
    size: (u32, u32),
    entity: &str,
) -> Result<()> {
    let clock = app.clock()?;
    let mut controls = crate::Controls::new(crate::now_ms(&clock));
    let mut ui = PlaybackUi { title: "HATi Camera", name: entity, controls: &mut controls, error: None };
    ui.draw(scene, client, wait, size)?;
    loop {
        match media::fetch_camera_picture(app, client, wait, epoch, entity, size) {
            Ok(media::Picture::Still(still)) => {
                if ui.error.is_some() {
                    ui.error = None;
                    ui.draw(scene, client, wait, size)?;
                }
                match image(scene, client, wait, size, still.size, &still.pixels) {
                    Err(Error::CANCELLED) if consume_cancel(wait) => return Ok(()),
                    result => result?,
                }
            }
            Ok(media::Picture::Gif(scratch)) => {
                scratch.close()?;
                return Err(Error::UNSUPPORTED);
            }
            Err(media::FetchError::Operation(Error::CANCELLED)) => {
                if consume_cancel(wait) {
                    return Ok(());
                }
                continue;
            }
            Err(media::FetchError::Operation(error)) => {
                crate::log_image_error(app, "HATi Camera", entity, error)?;
                if ui.error != Some(error) {
                    ui.error = Some(error);
                    ui.draw(scene, client, wait, size)?;
                }
            }
            Err(error) => return Err(log_fetch_error(app, error)?),
        }
        let deadline = crate::now_ms(&clock).saturating_add(2_000);
        loop {
            let event = next(client, wait, 250)?;
            let now = crate::now_ms(&clock);
            ui.update(scene, client, wait, size, event, now)?;
            if event.kind == EVENT_BUTTON && matches!(event.value, esp32os_app::BUTTON_CLOSE | CLOSE) {
                return Ok(());
            }
            if now >= deadline || event.kind == EVENT_BUTTON && matches!(event.value, PREVIOUS | NEXT | RETRY) {
                break;
            }
        }
    }
}

fn wait_picture(
    scene: &LvglScene,
    client: &mut Client<'_, '_, '_>,
    wait: &mut UiWait<'_, '_>,
    size: (u32, u32),
    ui: &mut PlaybackUi<'_>,
    slideshow: &mut crate::Slideshow,
    refresh_at: Option<u64>,
) -> Result<bool> {
    let clock = wait.app.clock()?;
    loop {
        let event = next(client, wait, 250)?;
        let now = crate::now_ms(&clock);
        ui.update(scene, client, wait, size, event, now)?;
        match crate::action(event, slideshow, now) {
            crate::Action::Exit => return Ok(false),
            crate::Action::Change => return Ok(true),
            crate::Action::Continue => {}
        }
        if refresh_at.is_some_and(|deadline| now >= deadline) {
            return Ok(true);
        }
    }
}

fn picture<'a>(
    app: &'a App<'a>,
    scene: &LvglScene,
    client: &mut Client<'_, '_, '_>,
    wait: &mut UiWait<'a, '_>,
    size: (u32, u32),
    picture: media::Picture<'a>,
    ui: &mut PlaybackUi<'_>,
    slideshow: &mut crate::Slideshow,
    refresh_at: Option<u64>,
) -> Result<bool> {
    match picture {
        media::Picture::Still(still) => {
            image(scene, client, wait, size, still.size, &still.pixels)?;
            wait_picture(scene, client, wait, size, ui, slideshow, refresh_at)
        }
        media::Picture::Gif(scratch) => {
            let pending = wait.pending;
            let result = gif(app, scene, client, wait, size, ui, slideshow, refresh_at, || {
                Ok(super::ScratchInput { scratch: &scratch, app, pending, offset: 0 })
            });
            match scratch.close() {
                Ok(()) => result,
                Err(cleanup) => {
                    app.log(&alloc::format!(
                        "HATi Gallery: GIF error {:?}, cleanup {}",
                        result.err().map(|error| error.0),
                        cleanup.0,
                    ))?;
                    Err(cleanup)
                }
            }
        }
    }
}

fn gif<'a, I: hati_core::gallery_gif::Input<Error = Error>>(
    app: &'a App<'a>,
    scene: &LvglScene,
    client: &mut Client<'_, '_, '_>,
    wait: &mut UiWait<'a, '_>,
    size: (u32, u32),
    ui: &mut PlaybackUi<'_>,
    slideshow: &mut crate::Slideshow,
    refresh_at: Option<u64>,
    mut input: impl FnMut() -> Result<I>,
) -> Result<bool> {
    let mut decoder =
        super::Decoder::new::<super::CanvasError>(input()?, hati_core::gallery::MAX_IMAGE_ENTITY_PIXELS as u32)
            .map_err(crate::gif_error)?;
    let dimensions = decoder.dimensions();
    let output = crate::canvas_size(dimensions, size)?;
    let count = usize::from(output.0) * usize::from(output.1);
    let mut pixels = crate::pixels(Some(app), count)?;
    let mut backup = crate::pixels(Some(app), count)?;
    let mut canvas = super::ScaledCanvas::new(dimensions, output, &mut pixels, &mut backup).ok_or(Error::INVALID)?;
    while decoder.next(&mut canvas).map_err(crate::gif_error)?.is_some() {}
    decoder = super::Decoder::new::<super::CanvasError>(input()?, hati_core::gallery::MAX_IMAGE_ENTITY_PIXELS as u32)
        .map_err(crate::gif_error)?;
    let clock = app.clock()?;
    let mut due = 0u64;
    let mut repeat = None;
    let mut completed = 0u32;
    loop {
        let now = crate::now_ms(&clock);
        if refresh_at.is_some_and(|deadline| now >= deadline) || slideshow.tick(now).is_some() {
            return Ok(true);
        }
        if now >= due {
            match decoder.next(&mut canvas).map_err(crate::gif_error)? {
                Some(frame) => {
                    repeat = frame.repeat;
                    image(scene, client, wait, size, output, canvas.pixels())?;
                    due = crate::now_ms(&clock).saturating_add(u64::from(frame.delay_ms));
                }
                None => {
                    completed = completed.saturating_add(1);
                    if repeat.is_some_and(|count| count == 0 || completed <= u32::from(count)) {
                        decoder = super::Decoder::new::<super::CanvasError>(
                            input()?,
                            hati_core::gallery::MAX_IMAGE_ENTITY_PIXELS as u32,
                        )
                        .map_err(crate::gif_error)?;
                        due = 0;
                    } else {
                        due = u64::MAX;
                    }
                }
            }
        }
        let event = next(client, wait, due.saturating_sub(crate::now_ms(&clock)).min(250) as u32)?;
        let now = crate::now_ms(&clock);
        ui.update(scene, client, wait, size, event, now)?;
        match crate::action(event, slideshow, now) {
            crate::Action::Exit => return Ok(false),
            crate::Action::Change => return Ok(true),
            crate::Action::Continue => {}
        }
    }
}

fn gallery_error(
    app: &App<'_>,
    scene: &LvglScene,
    client: &mut Client<'_, '_, '_>,
    wait: &mut UiWait<'_, '_>,
    size: (u32, u32),
    title: &str,
    name: &str,
    error: Error,
    controls: &mut crate::Controls,
    slideshow: &mut crate::Slideshow,
) -> Result<bool> {
    crate::log_image_error(app, title, name, error)?;
    let mut ui = PlaybackUi { title, name, controls, error: Some(error) };
    ui.draw(scene, client, wait, size)?;
    wait_picture(scene, client, wait, size, &mut ui, slideshow, None)
}

fn gallery_entity<'a>(
    app: &'a App<'a>,
    scene: &LvglScene,
    client: &mut Client<'_, '_, '_>,
    wait: &mut UiWait<'a, '_>,
    epoch: u64,
    size: (u32, u32),
    entity: &str,
) -> Result<()> {
    let clock = app.clock()?;
    let mut slideshow = crate::Slideshow::new(wait.interval());
    let mut controls = crate::Controls::new(crate::now_ms(&clock));
    slideshow.replace(1, crate::now_ms(&clock)).ok_or(Error::INVALID)?;
    loop {
        let fetched = media::fetch_entity_picture(app, client, wait, epoch, entity, size);
        match fetched {
            Ok(frame) => {
                let mut ui = PlaybackUi { title: "HA image", name: entity, controls: &mut controls, error: None };
                ui.draw(scene, client, wait, size)?;
                let deadline = crate::now_ms(&clock).saturating_add(u64::from(wait.interval()) * 1_000);
                match picture(app, scene, client, wait, size, frame, &mut ui, &mut slideshow, Some(deadline)) {
                    Ok(false) => return Ok(()),
                    Ok(true) => {}
                    Err(Error::CANCELLED) => {
                        if consume_cancel(wait) {
                            return Ok(());
                        }
                    }
                    Err(error) => {
                        if !gallery_error(app, scene, client, wait, size, "HA image", entity, error, &mut controls, &mut slideshow)? {
                            return Ok(());
                        }
                    }
                }
            }
            Err(media::FetchError::Operation(Error::CANCELLED)) => {
                if consume_cancel(wait) {
                    return Ok(());
                }
            }
            Err(media::FetchError::Operation(error)) => {
                if !gallery_error(app, scene, client, wait, size, "HA image", entity, error, &mut controls, &mut slideshow)? {
                    return Ok(());
                }
            }
            Err(error) => return Err(log_fetch_error(app, error)?),
        }
    }
}

fn browse_media(
    scene: &LvglScene,
    client: &mut Client<'_, '_, '_>,
    wait: &mut UiWait<'_, '_>,
    epoch: u64,
    catalog: u32,
    size: (u32, u32),
) -> Result<Option<alloc::string::String>> {
    use crate::sd_browser::{self, BACK, ENTRY, PAGE_NEXT, PAGE_PREVIOUS, SELECT};
    use hati_core::gallery::MAX_MEDIA_DIRECTORIES;
    let rows = sd_browser::rows(size);
    let width = u16::try_from(size.0.checked_sub(16).ok_or(Error::INVALID)?).map_err(|_| Error::INVALID)?;
    let bottom = i16::try_from(size.1.checked_sub(48).ok_or(Error::INVALID)?).map_err(|_| Error::INVALID)?;
    let mut ancestors: Vec<alloc::string::String> = Vec::new();
    ancestors.try_reserve_exact(MAX_MEDIA_DIRECTORIES).map_err(|_| Error(-30))?;
    let mut page = 0usize;
    loop {
        let mut entries = Vec::new();
        let mut buffer = [0; 128];
        for index in 0..MAX_MEDIA_DIRECTORIES {
            let Some((id, name)) = client
                .catalog_child(epoch, catalog, 0, index as u32, &mut buffer)
                .map_err(|error| super::client_error(wait, error))?
            else {
                break;
            };
            let mut stored = alloc::string::String::new();
            stored.try_reserve_exact(name.len()).map_err(|_| Error(-30))?;
            stored.push_str(name);
            entries.try_reserve(1).map_err(|_| Error(-30))?;
            entries.push((id, stored));
        }
        if wait.pending.borrow().has_close() {
            consume_cancel(wait);
            return Ok(None);
        }
        page = page.min(entries.len().saturating_sub(1) / rows);
        heading(scene, client, wait, size, "HA media folders", false)?;
        for (row, (_, name)) in entries.iter().skip(page * rows).take(rows).enumerate() {
            let y = i16::try_from(44 + row * 36).map_err(|_| Error::INVALID)?;
            scene_result(
                wait,
                scene.button(client.transport_mut(), 8, y, width, 32, ENTRY + row as u32, 0x263345, display_text(name)),
            )?;
        }
        for (id, x, label) in [(BACK, 8, "Up"), (PAGE_PREVIOUS, 76, "<"), (PAGE_NEXT, 144, ">"), (SELECT, 212, "Play")]
        {
            scene_result(wait, scene.button(client.transport_mut(), x, bottom, 60, 40, id, 0x263345, label))?;
        }
        loop {
            let event = next(client, wait, u32::MAX)?;
            if event.kind != EVENT_BUTTON {
                continue;
            }
            match event.value {
                esp32os_app::BUTTON_CLOSE | CLOSE => return Ok(None),
                BACK if !ancestors.is_empty() => {
                    client.up_catalog(epoch, catalog).map_err(|error| super::client_error(wait, error))?;
                    super::wait_catalog(client, wait, epoch, catalog)?;
                    ancestors.pop();
                    page = 0;
                    break;
                }
                BACK => return Ok(None),
                PAGE_PREVIOUS if page > 0 => {
                    page -= 1;
                    break;
                }
                PAGE_NEXT if (page + 1) * rows < entries.len() => {
                    page += 1;
                    break;
                }
                SELECT => {
                    let mut title = alloc::string::String::from("HA media: /");
                    for name in &ancestors {
                        if !title.ends_with('/') {
                            title.push('/');
                        }
                        title.try_reserve(name.len()).map_err(|_| Error(-30))?;
                        title.push_str(name);
                    }
                    return Ok(Some(title));
                }
                id if id >= ENTRY && id - ENTRY < rows as u32 => {
                    if let Some((child, name)) = entries.get(page * rows + (id - ENTRY) as usize) {
                        if ancestors.len() == MAX_MEDIA_DIRECTORIES {
                            return Err(Error::MEDIA_TOO_LARGE);
                        }
                        client
                            .enter_catalog(epoch, catalog, *child)
                            .map_err(|error| super::client_error(wait, error))?;
                        super::wait_catalog(client, wait, epoch, catalog)?;
                        let mut stored = alloc::string::String::new();
                        stored.try_reserve_exact(name.len()).map_err(|_| Error(-30))?;
                        stored.push_str(name);
                        ancestors.push(stored);
                        page = 0;
                        break;
                    }
                }
                _ => {}
            }
        }
    }
}

fn gallery_media<'a>(
    app: &'a App<'a>,
    scene: &LvglScene,
    client: &mut Client<'_, '_, '_>,
    wait: &mut UiWait<'a, '_>,
    epoch: u64,
    size: (u32, u32),
    root: &str,
    browsing: bool,
) -> Result<()> {
    let clock = app.clock()?;
    let result = media::with_catalog_mode(client, wait, epoch, root, browsing, |client, wait, catalog, count| {
        let (count, title) = if browsing {
            let Some(title) =
                browse_media(scene, client, wait, epoch, catalog, size).map_err(media::FetchError::Operation)?
            else {
                return Ok(());
            };
            client
                .rebase_catalog(epoch, catalog, 0)
                .map_err(|error| media::FetchError::Operation(super::client_error(wait, error)))?;
            (super::wait_catalog(client, wait, epoch, catalog).map_err(media::FetchError::Operation)?, title)
        } else {
            (count, alloc::format!("HA media: {root}"))
        };
        let mut slideshow = crate::Slideshow::new(wait.interval());
        let mut controls = crate::Controls::new(crate::now_ms(&clock));
        if slideshow.replace(count, crate::now_ms(&clock)).is_none() {
            if !gallery_error(app, scene, client, wait, size, &title, "", Error::NOT_FOUND, &mut controls, &mut slideshow)
                .map_err(media::FetchError::Operation)?
            {
                return Ok(());
            }
            return Err(media::FetchError::Operation(Error::NOT_FOUND));
        }
        let initial = wait.playback.map_or(0, |playback| playback.index.get() as usize).min(count - 1);
        for _ in 0..initial {
            slideshow.next(crate::now_ms(&clock));
        }
        loop {
            wait.remember(&slideshow);
            let current = slideshow.current().ok_or(media::FetchError::Operation(Error::INVALID))?;
            let mut buffer = [0; 128];
            let name = client
                .catalog_image_title(epoch, catalog, current.index as u32, &mut buffer)
                .map_err(|error| media::FetchError::Operation(super::client_error(wait, error)))?;
            let result = match media::fetch_picture(app, client, wait, epoch, catalog, current.index as u32, size) {
                Ok(frame) => {
                    let mut ui = PlaybackUi { title: &title, name, controls: &mut controls, error: None };
                    ui.draw(scene, client, wait, size).map_err(media::FetchError::Operation)?;
                    picture(app, scene, client, wait, size, frame, &mut ui, &mut slideshow, None)
                }
                Err(media::FetchError::Operation(Error::CANCELLED)) => {
                    if consume_cancel(wait) {
                        return Ok(());
                    }
                    continue;
                }
                Err(media::FetchError::Operation(error)) => Err(error),
                Err(error) => return Err(error),
            };
            match result {
                Ok(false) => return Ok(()),
                Ok(true) => {}
                Err(Error::CANCELLED) => {
                    if consume_cancel(wait) {
                        return Ok(());
                    }
                }
                Err(error) => {
                    if !gallery_error(app, scene, client, wait, size, &title, name, error, &mut controls, &mut slideshow)
                        .map_err(media::FetchError::Operation)?
                    {
                        return Ok(());
                    }
                }
            }
        }
    });
    match result {
        Err(media::CatalogError::Operation(media::FetchError::Operation(Error::CANCELLED))) => {
            if consume_cancel(wait) {
                Ok(())
            } else {
                Err(Error::CANCELLED)
            }
        }
        Err(error) => Err(super::log_catalog_error(app, error)?),
        Ok(()) => Ok(()),
    }
}

fn with_scene<'a, 'b>(
    app: &'a App<'a>,
    transport: &mut DocumentTransport<'a, EventHandler<'b>>,
    wait: &mut UiWait<'a, 'b>,
    title: &str,
    consume: impl FnOnce(&LvglScene, &mut Client<'_, 'a, 'b>, &mut UiWait<'a, 'b>) -> Result<()>,
) -> Result<()> {
    let peer = transport.watch_lvgl_service()?;
    wait.pending.borrow_mut().lvgl_peer = Some(peer);
    let scene = match LvglScene::open(transport, peer, title) {
        Ok(scene) => scene,
        Err(error) => {
            let cause = wait.exchange_error(error);
            wait.pending.borrow_mut().lvgl_peer = None;
            if let Err(cleanup) = transport.unwatch_lvgl_service(peer) {
                app.log(&alloc::format!("{title}: open {}, unwatch {}", cause.0, cleanup.0))?;
                return Err(cleanup);
            }
            return Err(cause);
        }
    };
    let result = match scene_result(wait, scene.enable_touch(transport)) {
        Ok(()) => {
            let mut client = MediaClient::new(&mut *transport);
            consume(&scene, &mut client, wait)
        }
        Err(error) => Err(error),
    };
    let cleanup = if wait.pending.borrow().lvgl_closed { Ok(()) } else { scene_result(wait, scene.close(transport)) };
    wait.pending.borrow_mut().lvgl_peer = None;
    let unwatch = transport.unwatch_lvgl_service(peer);
    if let Err(error) = cleanup {
        app.log(&alloc::format!("{title}: scene error {:?}, close {}", result.err().map(|e| e.0), error.0))?;
        unwatch?;
        return Err(error);
    }
    if let Err(error) = unwatch {
        app.log(&alloc::format!("{title}: scene error {:?}, unwatch {}", result.err().map(|e| e.0), error.0))?;
        return Err(error);
    }

    match result {
        Err(Error::CANCELLED) if wait.pending.borrow().lvgl_closed => Ok(()),
        result => result,
    }
}

pub(super) fn run<'a, 'b>(
    app: &'a App<'a>,
    transport: &mut DocumentTransport<'a, EventHandler<'b>>,
    wait: &mut UiWait<'a, 'b>,
    epoch: u64,
    size: (u32, u32),
    source: Source<'_>,
) -> Result<()> {
    let title = if matches!(source, Source::Camera(_) | Source::ChooseCamera) { "HATi Camera" } else { "HATi Gallery" };
    with_scene(app, transport, wait, title, |scene, client, wait| match source {
        Source::Camera(entity) => playback(app, scene, client, wait, epoch, size, entity),
        Source::ChooseCamera => picker(app, scene, client, wait, epoch, size),
        Source::Entity(entity) => gallery_entity(app, scene, client, wait, epoch, size, entity),
        Source::Media(root) => gallery_media(app, scene, client, wait, epoch, size, root, false),
        Source::BrowseMedia(root) => gallery_media(app, scene, client, wait, epoch, size, root, true),
    })
}

fn sd_playback<'a>(
    app: &'a App<'a>,
    scene: &LvglScene,
    client: &mut Client<'_, '_, '_>,
    wait: &mut UiWait<'a, '_>,
    size: (u32, u32),
    path: &str,
) -> Result<()> {
    let clock = app.clock()?;
    let title = alloc::format!("SD: /{path}");
    let mut slideshow = crate::Slideshow::new(wait.interval());
    let mut controls = crate::Controls::new(crate::now_ms(&clock));
    loop {
        let folder = match app.open_sd_media(path) {
            Ok(folder) => folder,
            Err(error) => {
                if !gallery_error(app, scene, client, wait, size, &title, "", error, &mut controls, &mut slideshow)? {
                    return Ok(());
                }
                continue;
            }
        };
        let count = match folder.count() {
            Ok(count) => count,
            Err(error) => {
                if !gallery_error(app, scene, client, wait, size, &title, "", error, &mut controls, &mut slideshow)? {
                    return Ok(());
                }
                continue;
            }
        };
        if slideshow.replace(count, crate::now_ms(&clock)).is_none() {
            if !gallery_error(app, scene, client, wait, size, &title, "", Error::NOT_FOUND, &mut controls, &mut slideshow)? {
                return Ok(());
            }
            continue;
        }
        let initial = wait.playback.map_or(0, |playback| playback.index.get() as usize).min(count - 1);
        for _ in 0..initial {
            slideshow.next(crate::now_ms(&clock));
        }
        loop {
            wait.remember(&slideshow);
            let current = slideshow.current().ok_or(Error::INVALID)?;
            let mut buffer = [0; 1024];
            let name = match folder.name(current.index as u32, &mut buffer) {
                Ok(name) => name,
                Err(error) => {
                    if !gallery_error(app, scene, client, wait, size, &title, "", error, &mut controls, &mut slideshow)? {
                        return Ok(());
                    }
                    continue;
                }
            };
            let result = (|| {
                use hati_core::gallery::ImageFormat;
                let index = current.index as u32;
                let mut ui = PlaybackUi { title: &title, name, controls: &mut controls, error: None };
                match crate::sd_image_format(&folder, index)? {
                    Some(ImageFormat::Png) => {
                        let still = crate::decode_png(Some(app), crate::SdInput::new(&folder, index)?, size, u64::MAX)?;
                        ui.draw(scene, client, wait, size)?;
                        image(scene, client, wait, size, still.size, &still.pixels)?;
                        wait_picture(scene, client, wait, size, &mut ui, &mut slideshow, None)
                    }
                    Some(ImageFormat::Jpeg) => {
                        let limit = hati_core::gallery::image_limit(
                            hati_core::gallery::Source::SdFolder(""),
                            ImageFormat::Jpeg,
                        );
                        let still = crate::decode_jpeg(
                            Some(app),
                            crate::SdInput::new(&folder, index)?,
                            size,
                            limit,
                            crate::MAX_SD_JPEG_PIXELS,
                        )?;
                        ui.draw(scene, client, wait, size)?;
                        image(scene, client, wait, size, still.size, &still.pixels)?;
                        wait_picture(scene, client, wait, size, &mut ui, &mut slideshow, None)
                    }
                    Some(ImageFormat::Gif) => {
                        ui.draw(scene, client, wait, size)?;
                        gif(app, scene, client, wait, size, &mut ui, &mut slideshow, None, || {
                            crate::SdInput::new(&folder, index)
                        })
                    }
                    None => Err(Error::INVALID),
                }
            })();
            match result {
                Ok(false) => return Ok(()),
                Ok(true) => {}
                Err(Error::CANCELLED) => {
                    if consume_cancel(wait) {
                        return Ok(());
                    }
                }
                Err(error) => {
                    if !gallery_error(app, scene, client, wait, size, &title, name, error, &mut controls, &mut slideshow)? {
                        return Ok(());
                    }
                }
            }
        }
    }
}

fn sd_browser<'a>(
    app: &'a App<'a>,
    scene: &LvglScene,
    client: &mut Client<'_, '_, '_>,
    wait: &mut UiWait<'a, '_>,
    size: (u32, u32),
) -> Result<()> {
    use crate::sd_browser::{self, BACK, ENTRY, MAX_PATH, PAGE_NEXT, PAGE_PREVIOUS, SELECT};
    let mut path = alloc::string::String::new();
    let rows = sd_browser::rows(size);
    let width = u16::try_from(size.0.checked_sub(16).ok_or(Error::INVALID)?).map_err(|_| Error::INVALID)?;
    let bottom = i16::try_from(size.1.checked_sub(48).ok_or(Error::INVALID)?).map_err(|_| Error::INVALID)?;
    let mut page = 0usize;
    loop {
        let names = match sd_browser::directories(app, &path) {
            Ok(names) => names,
            Err(error) => {
                app.log(&alloc::format!("HATi Gallery: cannot browse SD folders ({})", error.0))?;
                heading(scene, client, wait, size, "HATi Gallery", false)?;
                scene_result(wait, scene.label(client.transport_mut(), 8, 56, 0xffb0a0, "Cannot browse SD folders"))?;
                scene_result(wait, scene.button(client.transport_mut(), 8, 96, 80, 48, RETRY, 0x263345, "Retry"))?;
                loop {
                    let event = next(client, wait, u32::MAX)?;
                    if event.kind == EVENT_BUTTON {
                        match event.value {
                            esp32os_app::BUTTON_CLOSE | CLOSE => return Ok(()),
                            RETRY => break,
                            _ => {}
                        }
                    }
                }
                continue;
            }
        };
        page = page.min(names.len().saturating_sub(1) / rows);
        heading(scene, client, wait, size, &alloc::format!("SD: /{path}"), false)?;
        for (row, name) in names.iter().skip(page * rows).take(rows).enumerate() {
            let y = i16::try_from(44 + row * 36).map_err(|_| Error::INVALID)?;
            scene_result(
                wait,
                scene.button(client.transport_mut(), 8, y, width, 32, ENTRY + row as u32, 0x263345, display_text(name)),
            )?;
        }
        for (id, x, label) in [(BACK, 8, "Up"), (PAGE_PREVIOUS, 76, "<"), (PAGE_NEXT, 144, ">"), (SELECT, 212, "Play")]
        {
            scene_result(wait, scene.button(client.transport_mut(), x, bottom, 60, 40, id, 0x263345, label))?;
        }
        loop {
            let event = next(client, wait, u32::MAX)?;
            if event.kind != EVENT_BUTTON {
                continue;
            }
            match event.value {
                esp32os_app::BUTTON_CLOSE | CLOSE => return Ok(()),
                BACK if !path.is_empty() => {
                    if let Some(index) = path.rfind('/') {
                        path.truncate(index);
                    } else {
                        path.clear();
                    }
                    page = 0;
                    break;
                }
                BACK => return Ok(()),
                PAGE_PREVIOUS if page > 0 => {
                    page -= 1;
                    break;
                }
                PAGE_NEXT if (page + 1) * rows < names.len() => {
                    page += 1;
                    break;
                }
                SELECT => {
                    sd_playback(app, scene, client, wait, size, &path)?;
                    if wait.pending.borrow().lvgl_closed {
                        return Ok(());
                    }
                    break;
                }
                id if id >= ENTRY && id - ENTRY < rows as u32 => {
                    if let Some(name) = names.get(page * rows + (id - ENTRY) as usize) {
                        let extra = name.len() + usize::from(!path.is_empty());
                        if path.len().checked_add(extra).is_none_or(|length| length > MAX_PATH) {
                            return Err(Error::INVALID);
                        }
                        path.try_reserve(extra).map_err(|_| Error(-30))?;
                        if !path.is_empty() {
                            path.push('/');
                        }
                        path.push_str(name);
                        page = 0;
                        break;
                    }
                }
                _ => {}
            }
        }
    }
}

pub(super) fn run_sd<'a>(
    app: &'a App<'a>,
    size: (u32, u32),
    path: Option<&str>,
    index: u32,
    interval: u32,
    link: Option<&crate::fullscreen::Link<'a>>,
) -> Result<u32> {
    let ipc = app.ipc_with_peer_watch()?;
    if link.is_none() {
        ipc.publish(super::ENDPOINT, 1)?;
    }
    let pending = core::cell::RefCell::new(super::Pending::new());
    let playback = super::Playback { index: core::cell::Cell::new(index), interval, link };
    let mut wait = UiWait { app, pending: &pending, playback: Some(&playback) };
    let result = (|| {
        let mut transport = DocumentTransport::new(
            app,
            1,
            1,
            5_000,
            EventHandler { pending: &pending, peer: 0, desktop: link.map(|link| link.peer()) },
        )?;
        with_scene(app, &mut transport, &mut wait, "HATi Gallery", |scene, client, wait| match path {
            Some(path) => sd_playback(app, scene, client, wait, size, path),
            None => sd_browser(app, scene, client, wait, size),
        })
    })();
    let cleanup = if link.is_none() { ipc.unpublish() } else { Ok(()) };
    match (result, cleanup) {
        (result, Ok(())) => result.map(|_| playback.index.get()),
        (result, Err(error)) => {
            app.log(&alloc::format!(
                "HATi Gallery: SD scene error {:?}, unpublish {}",
                result.err().map(|error| error.0),
                error.0,
            ))?;
            Err(error)
        }
    }
}
