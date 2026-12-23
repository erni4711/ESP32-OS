use crate::{energy, visual};
use alloc::{format, string::String, vec::Vec};
use esp32os_app::{App, Error, Result, WallClock};
use hati_core::{document_client::Transport, energy::Source, ha_energy, layout::TileRect};
use serde_json::Value;

pub const CLOSE: u32 = 0;
pub const TODAY: u32 = 1;
pub const WEEK: u32 = 2;
const BAR: u32 = 3;
const TIMEOUT_NS: u64 = 30_000_000_000;
const BACKGROUND: u32 = 0x302D30;
const PLOT: u32 = 0x262426;
const MUTED: u32 = 0xB5B1B5;
const TEAL: u32 = 0x26A69A;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Period {
    Today,
    Week,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Stay,
    Close,
    Reload,
}

struct Pending {
    id: u64,
    since: u64,
}

pub struct Popup {
    target: String,
    title: String,
    unit: String,
    decimals: usize,
    period: Period,
    day: Option<i64>,
    anchor: Option<i64>,
    epoch: Option<u64>,
    sources: Option<Vec<Source>>,
    source: usize,
    date: usize,
    sums: [f64; 24],
    counts: [u8; 24],
    pending: Option<Pending>,
    busy_since: Option<u64>,
    next_try: u64,
    complete: bool,
    selected: Option<usize>,
    error: Option<&'static str>,
}

fn scene_label(
    scene: &hati_ipc::LvglScene, transport: &mut hati_ipc::DocumentTransport<'_, crate::PendingEvents<'_>>,
    x: i32, y: i32, width: i32, color: u32, text: &str,
) -> Result<()> {
    if width <= 0 { return Ok(()); }
    let mut end = text.len().min(255);
    while !text.is_char_boundary(end) { end -= 1; }
    let bounds = hati_ipc::LvglLabelBox {
        x: i16::try_from(x).map_err(|_| Error::INVALID)?,
        y: i16::try_from(y).map_err(|_| Error::INVALID)?,
        width: u16::try_from(width).map_err(|_| Error::INVALID)?,
        height: 20,
        color,
        font_size: 14,
        alignment: 0,
        center_y: false,
    };
    scene.label_box(transport, bounds, &text[..end]).map_err(|error| error.cause)
}

fn scene_rect(
    scene: &hati_ipc::LvglScene, transport: &mut hati_ipc::DocumentTransport<'_, crate::PendingEvents<'_>>,
    x: i32, y: i32, width: i32, height: i32, radius: i32, color: u32,
) -> Result<()> {
    let width = u16::try_from(width).map_err(|_| Error::INVALID)?;
    let height = u16::try_from(height).map_err(|_| Error::INVALID)?;
    let radius = u16::try_from(radius).map_err(|_| Error::INVALID)?.min(width.min(height) / 2);
    scene.rect(
        transport, i16::try_from(x).map_err(|_| Error::INVALID)?,
        i16::try_from(y).map_err(|_| Error::INVALID)?, width, height, radius, color,
    ).map_err(|error| error.cause)
}

fn scene_button(
    scene: &hati_ipc::LvglScene, transport: &mut hati_ipc::DocumentTransport<'_, crate::PendingEvents<'_>>,
    x: i32, y: i32, width: i32, height: i32, id: u32, color: u32, text: &str,
) -> Result<()> {
    scene.button(
        transport, i16::try_from(x).map_err(|_| Error::INVALID)?, i16::try_from(y).map_err(|_| Error::INVALID)?,
        u16::try_from(width).map_err(|_| Error::INVALID)?, u16::try_from(height).map_err(|_| Error::INVALID)?,
        id, color, text,
    ).map_err(|error| error.cause)
}

impl Popup {
    pub fn new(tile: &Value) -> Self {
        let target = energy::target(tile);
        Self {
            target: target.unwrap_or("").into(),
            title: tile.get("title").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or("Energy").into(),
            unit: tile.get("sensor_unit").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or("--").into(),
            decimals: visual::integer(tile, "sensor_decimals", 1).clamp(0, 6) as usize,
            period: Period::Today,
            day: None,
            anchor: None,
            epoch: None,
            sources: None,
            source: 0,
            date: 0,
            sums: [0.0; 24],
            counts: [0; 24],
            pending: None,
            busy_since: None,
            next_try: 0,
            complete: false,
            selected: None,
            error: target.is_none().then_some("Invalid energy source"),
        }

    }

    pub fn fail(&mut self, message: &'static str) -> bool {
        if self.error.is_some() {
            return false;
        }
        self.pending = None;
        self.error = Some(message);
        true
    }

    pub fn error(&self) -> Option<&'static str> {
        self.error
    }

    fn len(&self) -> usize {
        if self.period == Period::Today { 24 } else { 7 }
    }
    fn days(&self) -> usize {
        if self.period == Period::Today { 1 } else { 7 }
    }

    fn value(&self, index: usize) -> Option<f64> {
        let count = self.sources.as_ref()?.len();
        (count > 0 && usize::from(self.counts[index]) == count).then_some(self.sums[index])
    }

    pub fn action(&mut self, id: u32) -> Action {
        let period = match id {
            CLOSE => return Action::Close,
            TODAY => Period::Today,
            WEEK => Period::Week,
            _ => {
                if let Some(index) = id
                    .checked_sub(BAR)
                    .map(|id| id as usize)
                    .filter(|&index| index < self.len() && self.value(index).is_some())
                {
                    self.selected = Some(index);
                }
                return Action::Stay;
            }
        };
        if self.period == period {
            return Action::Stay;
        }
        self.period = period;
        self.day = None;
        self.anchor = None;
        self.epoch = None;
        self.sources = None;
        self.source = 0;
        self.date = 0;
        self.sums = [0.0; 24];
        self.counts = [0; 24];
        self.pending = None;
        self.busy_since = None;
        self.next_try = 0;
        self.complete = false;
        self.selected = None;
        self.error = self.target.is_empty().then_some("Invalid energy source");
        Action::Reload
    }

    pub fn tick<T: Transport>(
        &mut self,
        transport: &mut T,
        epoch: u64,
        now: u64,
        wall: Option<&WallClock<'_>>,
    ) -> core::result::Result<bool, energy::TickError<T::Error>> {
        use energy::TickError;
        if self.error.is_some() {
            return Ok(false);
        }
        if self.epoch.is_some_and(|old| old != epoch) {
            return Err(TickError::Client(ha_energy::ClientError::Remote(Error::NO_PEER.0)));
        }
        self.epoch = Some(epoch);
        if let Some(pending) = &self.pending {
            return if now.saturating_sub(pending.since) >= TIMEOUT_NS { Err(TickError::Timeout) } else { Ok(false) };
        }
        if self.complete {
            return Ok(false);
        }
        if now < self.next_try {
            return Ok(false);
        }
        let wall = wall.ok_or(TickError::Clock)?;
        let anchor = *self.anchor.get_or_insert(wall.unix_seconds());
        if anchor < 1_700_000_000 {
            return Err(TickError::Clock);
        }
        self.day = Some(wall.local_seconds(anchor).map_err(|_| TickError::Clock)?.div_euclid(86_400));
        let range =
            energy::day_range_offset(anchor, (self.days() - 1 - self.date) as i64, |utc| wall.local_seconds(utc))
                .map_err(|_| TickError::Clock)?;
        let request = match &self.sources {
            None => ha_energy::Request::Preferences,
            Some(sources) => {
                ha_energy::Request::Statistics { statistic: &sources[self.source].id, start: &range.0, end: &range.1 }
            }
        };
        match ha_energy::Client::new(transport).send(epoch, &request) {
            Ok(id) => {
                self.busy_since = None;
                self.pending = Some(Pending { id, since: now });
                Ok(false)
            }
            Err(ha_energy::ClientError::Remote(code)) if code == Error::BUSY.0 => {
                let since = *self.busy_since.get_or_insert(now);
                self.next_try = now.saturating_add(250_000_000);
                if now.saturating_sub(since) >= TIMEOUT_NS { Err(TickError::Busy) } else { Ok(false) }
            }
            Err(error) => Err(TickError::Client(error)),
        }
    }

    pub fn ingest(&mut self, bytes: &[u8], wall: Option<&WallClock<'_>>) -> Result<bool> {
        let Some(pending) = &self.pending else { return Ok(false) };
        let Some((success, value)) = ha_energy::result(bytes, pending.id).map_err(|_| Error::INVALID)? else {
            return Ok(false);
        };
        self.pending = None;
        if !success {
            return Err(Error::IO);
        }
        if self.sources.is_none() {
            let sources: Vec<_> = hati_core::energy::sources(&value)
                .map_err(|_| Error::INVALID)?
                .into_iter()
                .filter(|source| source.id == self.target || self.target == "consumption_total" && source.electricity)
                .collect();
            if sources.is_empty() {
                return Err(Error::NOT_FOUND);
            }
            self.sources = Some(sources);
        } else {
            let wall = wall.ok_or(Error::UNSUPPORTED)?;
            let sources = self.sources.as_ref().ok_or(Error::INVALID)?;
            let source = &sources[self.source];
            let rows = value
                .get(&source.id)
                .and_then(Value::as_array)
                .filter(|rows| rows.len() <= 25)
                .ok_or(Error::INVALID)?;
            let mut seen = [false; 24];
            let mut values = [0.0; 24];
            let mut timestamps = [0_i64; 25];
            let expected_day = self.day.ok_or(Error::INVALID)? - (self.days() - 1 - self.date) as i64;
            for (row_index, row) in rows.iter().enumerate() {
                let start =
                    row.get("start").and_then(Value::as_i64).filter(|&start| start > 0).ok_or(Error::INVALID)?;
                if timestamps[..row_index].contains(&start) {
                    return Err(Error::INVALID);
                }
                timestamps[row_index] = start;
                let change =
                    row.get("change").and_then(Value::as_f64).filter(|v| v.is_finite()).ok_or(Error::INVALID)?;
                let local = wall.local_seconds(start / 1000)?;
                if local.div_euclid(86_400) != expected_day {
                    return Err(Error::INVALID);
                }
                let index =
                    if self.period == Period::Today { (local.rem_euclid(86_400) / 3600) as usize } else { self.date };
                values[index] += change * f64::from(source.sign);
                if !values[index].is_finite() {
                    return Err(Error::INVALID);
                }
                seen[index] = true;
            }
            for index in 0..self.len() {
                if seen[index] {
                    self.sums[index] += values[index];
                    if !self.sums[index].is_finite() {
                        return Err(Error::INVALID);
                    }
                    self.counts[index] += 1;
                }
            }
            self.source += 1;
            if self.source == sources.len() {
                self.source = 0;
                self.date += 1;
                self.complete = self.date == self.days();
            }
            if !(0..self.len()).filter_map(|index| self.value(index)).sum::<f64>().is_finite() {
                return Err(Error::INVALID);
            }
        }
        Ok(true)
    }

    pub(super) fn draw_lvgl(
        &self,
        transport: &mut hati_ipc::DocumentTransport<'_, crate::PendingEvents<'_>>,
        scene: &hati_ipc::LvglScene,
        size: (u32, u32),
        base: u32,
    ) -> Result<()> {
        let width = i32::try_from(size.0).map_err(|_| Error::INVALID)?;
        let height = i32::try_from(size.1).map_err(|_| Error::INVALID)?;
        scene_rect(scene, transport, 0, 0, width, height, 0, BACKGROUND)?;
        scene_button(scene, transport, width - 60, 12, 42, 42, base + CLOSE, 0x484548, "X")?;
        scene_label(scene, transport, 22, 24, width - 100, 0xFFFFFF, &self.title)?;
        if width < 320 || height < 320 {
            return scene_label(scene, transport, 22, 68, width - 44, MUTED, "Screen too small");
        }
        let total: f64 = (0..self.len()).filter_map(|index| self.value(index)).sum();
        let has_data = (0..self.len()).any(|index| self.value(index).is_some());
        let label = if self.error.is_some() || !has_data {
            format!("-- {}", self.unit)
        } else {
            format!("{:.*} {}", self.decimals, total, self.unit)
        };
        scene_label(scene, transport, 22, 62, width - 240, 0xFFFFFF, &label)?;
        scene_label(
            scene, transport, 22, 98, width - 240, MUTED,
            if self.period == Period::Today { "Today by hour" } else { "Last 7 days" },
        )?;
        for (offset, id, label, active) in
            [(0, TODAY, "24H", self.period == Period::Today), (96, WEEK, "7D", self.period == Period::Week)]
        {
            scene_button(
                scene, transport, width - 218 + offset, 66, 88, 40, base + id,
                if active { TEAL } else { 0x484548 }, label,
            )?;
        }
        scene_rect(scene, transport, 18, 130, width - 36, height - 240, 8, PLOT)?;
        let (left, top, chart_width, chart_height) = (80, 140, width - 108, height - 282);
        let (mut low, mut high) = (0.0_f64, 0.0_f64);
        for value in (0..self.len()).filter_map(|index| self.value(index)) {
            low = low.min(value);
            high = high.max(value);
        }
        if high == low { high = low + 1.0; }
        let y = |value: f64| top + ((high - value) / (high - low) * f64::from(chart_height)) as i32;
        let zero = y(0.0);
        scene_rect(scene, transport, left, zero, chart_width, 1, 0, 0x575257)?;
        for index in 0..self.len() {
            let x = left + index as i32 * chart_width / self.len() as i32;
            let next = left + (index + 1) as i32 * chart_width / self.len() as i32;
            let bar_width = (next - x - 4).max(1);
            if let Some(value) = self.value(index) {
                scene_button(scene, transport, x, top, bar_width, chart_height, base + BAR + index as u32, PLOT, "")?;
                let end = y(value).clamp(top, top + chart_height);
                let bar_height = (zero - end).abs().max(1);
                scene_rect(
                    scene, transport, x, zero.min(end), bar_width, bar_height, 3,
                    if self.selected == Some(index) { 0x80DED4 } else { TEAL },
                )?;
            }
            if self.period == Period::Week || index % 3 == 0 {
                let label = if self.period == Period::Today { format!("{index:02}") } else { self.day_label(index, false)? };
                scene_label(scene, transport, x, top + chart_height + 6, next - x, MUTED, &label)?;
            }
        }
        for value in [high, (high + low) / 2.0, low] {
            scene_label(scene, transport, 28, (y(value) - 8).max(130), 48, MUTED, &format!("{value:.1}"))?;
        }
        let detail = if let Some(error) = self.error {
            String::from(error)
        } else if let Some(index) = self.selected.filter(|&index| self.value(index).is_some()) {
            let label = if self.period == Period::Today {
                format!("{index:02}:00 - {:02}:00", index + 1)
            } else {
                self.day_label(index, true)?
            };
            format!("{label}: {:.*} {}", self.decimals, self.value(index).ok_or(Error::INVALID)?, self.unit)
        } else if !self.complete {
            String::from("Loading energy statistics...")
        } else if !has_data {
            String::from("No energy statistics available")
        } else {
            String::from("Touch a bar for details")
        };
        scene_label(scene, transport, 18, height - 52, width - 36, if self.error.is_some() { 0xFF9999 } else { 0xFFFFFF }, &detail)
    }

    pub fn draw(&self, app: &App<'_>, fonts: &visual::Fonts<'_>, base: u32) -> Result<()> {
        app.redraw(true)?;
        let (width, height) = app.fullscreen("Energy")?;
        app.rectangle(0, 0, width, height, BACKGROUND)?;
        let (width, height) = (width as i32, height as i32);
        let text = |x, y, w, h, label: &str, color, large, centered| {
            fonts.text(app, TileRect { x, y, width: w, height: h }, label, color, large, centered)
        };
        app.button(width - 60, 12, 42, 42, base + CLOSE, 0x484548)?;
        for offset in 0..24 {
            for x in [width - 51 + offset, width - 28 - offset] {
                app.rectangle(x, 21 + offset, 3, 3, 0xFFFFFF)?;
            }
        }
        fonts.medium_text(
            app,
            TileRect { x: 22, y: 24, width: width - 100, height: 26 },
            &self.title,
            0xFFFFFF,
            false,
        )?;
        if width < 320 || height < 320 {
            text(22, 68, width - 44, 30, "Screen too small", MUTED, false, false)?;
            return app.redraw(false);
        }
        let total: f64 = (0..self.len()).filter_map(|index| self.value(index)).sum();
        let has_data = (0..self.len()).any(|index| self.value(index).is_some());
        let label = if self.error.is_some() || !has_data {
            format!("-- {}", self.unit)
        } else {
            format!("{:.*} {}", self.decimals, total, self.unit)
        };
        text(22, 62, width - 240, 36, &label, 0xFFFFFF, true, false)?;
        text(
            22,
            98,
            width - 240,
            24,
            if self.period == Period::Today { "Today by hour" } else { "Last 7 days" },
            MUTED,
            false,
            false,
        )?;
        for (offset, id, label, active) in
            [(0, TODAY, "24H", self.period == Period::Today), (96, WEEK, "7D", self.period == Period::Week)]
        {
            let x = width - 218 + offset;
            app.button(x, 66, 88, 40, base + id, if active { 0xFFFFFF } else { 0x484548 })?;
            text(x, 66, 88, 40, label, if active { 0x302D30 } else { 0xFFFFFF }, false, true)?;
        }
        visual::rounded_rect(app, TileRect { x: 18, y: 130, width: width - 36, height: height - 240 }, PLOT, 8)?;
        let (left, top, chart_width, chart_height) = (80, 140, width - 108, height - 282);
        let (mut low, mut high) = (0.0_f64, 0.0_f64);
        for value in (0..self.len()).filter_map(|index| self.value(index)) {
            low = low.min(value);
            high = high.max(value);
        }
        if high == low {
            high = low + 1.0;
        }
        let y = |value: f64| top + ((high - value) / (high - low) * f64::from(chart_height)) as i32;
        let zero = y(0.0);
        app.rectangle(left, zero, chart_width as u32, 1, 0x575257)?;
        for index in 0..self.len() {
            let x = left + index as i32 * chart_width / self.len() as i32;
            let next = left + (index + 1) as i32 * chart_width / self.len() as i32;
            let bar_width = (next - x - 4).max(1);
            if let Some(value) = self.value(index) {
                app.button(x, top, bar_width as u32, chart_height as u32, base + BAR + index as u32, PLOT)?;
                let end = y(value).clamp(top, top + chart_height);
                visual::rounded_rect(
                    app,
                    TileRect { x, y: zero.min(end), width: bar_width, height: (zero - end).abs().max(1) },
                    if self.selected == Some(index) { 0x80DED4 } else { TEAL },
                    3,
                )?;
            }
            if self.period == Period::Week || index % 3 == 0 {
                let label =
                    if self.period == Period::Today { format!("{index:02}") } else { self.day_label(index, false)? };
                text(
                    x,
                    top + chart_height + 6,
                    if self.period == Period::Today { 48 } else { next - x },
                    24,
                    &label,
                    MUTED,
                    false,
                    self.period == Period::Week,
                )?;
            }
        }
        for value in [high, (high + low) / 2.0, low] {
            text(28, (y(value) - 8).max(130), 48, 22, &format!("{value:.1}"), MUTED, false, true)?;
        }
        let detail = if let Some(error) = self.error {
            String::from(error)
        } else if let Some(index) = self.selected.filter(|&index| self.value(index).is_some()) {
            let label = if self.period == Period::Today {
                format!("{index:02}:00 - {:02}:00", index + 1)
            } else {
                self.day_label(index, true)?
            };
            format!("{label}: {:.*} {}", self.decimals, self.value(index).ok_or(Error::INVALID)?, self.unit)
        } else if !self.complete {
            String::from("Loading energy statistics...")
        } else if !has_data {
            String::from("No energy statistics available")
        } else {
            String::from("Touch a bar for details")
        };
        text(
            18,
            height - 52,
            width - 36,
            36,
            &detail,
            if self.error.is_some() { 0xFF9999 } else { 0xFFFFFF },
            false,
            true,
        )?;
        app.redraw(false)
    }

    fn day_label(&self, index: usize, full: bool) -> Result<String> {
        let Some(day) = self.day else { return Ok(String::from("-")) };
        let day = day - 6 + index as i64;
        if full {
            let (year, month, day) = crate::datetime::date(day).ok_or(Error::INVALID)?;
            Ok(format!("{year:04}-{month:02}-{day:02}"))
        } else {
            Ok(["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"][(day + 3).rem_euclid(7) as usize].into())
        }
    }
}
