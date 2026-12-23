use alloc::{format, string::String, vec::Vec};
use esp32os_app::{Error, WallClock};
use hati_core::{document_client::Transport, grid::Grid, ha_energy, layout::layout_tiles, tile::TILE_ENERGY};
use serde_json::Value;

const POLL_NS: u64 = 1_000_000_000;
const TIMEOUT_NS: u64 = 30_000_000_000;
const REFRESH_NS: u64 = 300_000_000_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Display {
    Loading,
    Value(f64),
    Unavailable,
}

struct Entry {
    id: String,
    value: Display,
}

struct Active {
    index: usize,
    epoch: u64,
    token: u32,
    started: u64,
}

pub struct Energy {
    entries: Vec<Entry>,
    active: Option<Active>,
    epoch: Option<u64>,
    next_tick: u64,
    refresh_at: Option<u64>,
    busy_since: Option<u64>,
    day: Option<i64>,
    disabled: bool,
}

#[derive(Debug)]
pub enum TickError<E> {
    Client(ha_energy::ClientError<E>),
    Clock,
    Timeout,
    Busy,
}

pub fn target(tile: &Value) -> Option<&str> {
    tile.get("entity_id")
        .or_else(|| tile.get("energy_entity"))
        .and_then(Value::as_str)
        .filter(|id| hati_core::energy::valid_id(id))
}

impl Energy {
    pub fn new(grid: &Grid, width: i32, height: i32) -> Self {
        let mut entries: Vec<Entry> = Vec::new();
        for tile in layout_tiles(grid, width, height) {
            if tile.data.get("type").and_then(Value::as_i64) == Some(TILE_ENERGY)
                && let Some(id) = target(tile.data)
                && !entries.iter().any(|entry| entry.id == id)
            {
                entries.push(Entry { id: id.into(), value: Display::Loading });
            }
        }
        Self {
            entries,
            active: None,
            epoch: None,
            next_tick: 0,
            refresh_at: None,
            busy_since: None,
            day: None,
            disabled: false,
        }
    }

    pub fn get(&self, tile: &Value) -> Option<Display> {
        let id = target(tile)?;
        self.entries.iter().find(|entry| entry.id == id).map(|entry| entry.value)
    }

    pub fn disable(&mut self) {
        self.disabled = true;
        for entry in &mut self.entries {
            entry.value = Display::Unavailable;
        }
    }

    pub fn epoch(&mut self, epoch: u64) {
        if self.epoch != Some(epoch) {
            self.epoch = Some(epoch);
            self.active = None;
            self.next_tick = 0;
            self.refresh_at = None;
            self.busy_since = None;
            self.day = None;
            self.disabled = false;
            for entry in &mut self.entries {
                entry.value = Display::Loading;
            }
        }
    }

    pub fn cancel<T: Transport>(&mut self, transport: &mut T) -> Result<(), ha_energy::ClientError<T::Error>> {
        if let Some(active) = &self.active {
            ha_energy::Client::new(transport).release_cycle(active.epoch, active.token)?;
            self.active = None;
        }
        Ok(())
    }

    pub fn tick<T: Transport>(
        &mut self,
        transport: &mut T,
        epoch: u64,
        now: u64,
        wall: Option<&WallClock<'_>>,
    ) -> Result<bool, TickError<T::Error>> {
        self.epoch(epoch);
        if self.entries.is_empty() || self.disabled {
            return Ok(false);
        }
        if now < self.next_tick {
            return Ok(false);
        }
        self.next_tick = now.saturating_add(POLL_NS);
        let wall = wall.ok_or(TickError::Clock)?;
        let day = wall.local_seconds(wall.unix_seconds()).map_err(|_| TickError::Clock)?.div_euclid(86_400);
        let mut changed = false;
        if self.day.is_some_and(|previous| previous != day) {
            self.cancel(&mut *transport).map_err(TickError::Client)?;
            for entry in &mut self.entries {
                entry.value = Display::Loading;
            }
            self.refresh_at = None;
            self.busy_since = None;
            changed = true;
        }
        self.day = Some(day);
        if let Some(active) = &self.active {
            match ha_energy::Client::new(&mut *transport)
                .cycle_status(active.epoch, active.token)
                .map_err(TickError::Client)?
            {
                ha_energy::CycleStatus::Running if now.saturating_sub(active.started) >= TIMEOUT_NS => {
                    return Err(TickError::Timeout);
                }
                ha_energy::CycleStatus::Running => return Ok(changed),
                status => {
                    let index = active.index;
                    let (epoch, token) = (active.epoch, active.token);
                    ha_energy::Client::new(&mut *transport).release_cycle(epoch, token).map_err(TickError::Client)?;
                    self.active = None;
                    match status {
                        ha_energy::CycleStatus::Ready(value) => self.entries[index].value = Display::Value(value),
                        ha_energy::CycleStatus::Failed(code) => {
                            return Err(TickError::Client(ha_energy::ClientError::Remote(code)));
                        }
                        ha_energy::CycleStatus::Running => unreachable!(),
                    }
                    return Ok(true);
                }
            }
        }
        if self.refresh_at.is_some_and(|time| now >= time) {
            for entry in &mut self.entries {
                entry.value = Display::Loading;
            }
            self.refresh_at = None;
            changed = true;
        }
        let Some(index) = self.entries.iter().position(|entry| entry.value == Display::Loading) else {
            if self.refresh_at.is_none() {
                self.refresh_at = Some(now.saturating_add(REFRESH_NS));
            }
            return Ok(changed);
        };
        let (start, end) =
            day_range(wall.unix_seconds(), |utc| wall.local_seconds(utc)).map_err(|_| TickError::Clock)?;
        match ha_energy::Client::new(transport).start_cycle(epoch, &self.entries[index].id, &start, &end) {
            Ok(token) => {
                self.busy_since = None;
                self.active = Some(Active { index, epoch, token, started: now });
                Ok(changed)
            }
            Err(ha_energy::ClientError::Remote(code)) if code == Error::BUSY.0 => {
                let since = *self.busy_since.get_or_insert(now);
                if now.saturating_sub(since) >= TIMEOUT_NS { Err(TickError::Busy) } else { Ok(changed) }
            }
            Err(error) => Err(TickError::Client(error)),
        }
    }
}

pub(super) fn day_range(now: i64, local: impl FnMut(i64) -> Result<i64, Error>) -> Result<(String, String), Error> {
    day_range_offset(now, 0, local)
}

pub(super) fn day_range_offset(
    now: i64,
    days_ago: i64,
    mut local: impl FnMut(i64) -> Result<i64, Error>,
) -> Result<(String, String), Error> {
    if now < 1_700_000_000 {
        return Err(Error::INVALID);
    }
    let midnight = local(now)?
        .div_euclid(86_400)
        .checked_sub(days_ago)
        .and_then(|day| day.checked_mul(86_400))
        .ok_or(Error::INVALID)?;
    let mut utc_for = |target: i64| -> Result<i64, Error> {
        let mut utc = target;
        for _ in 0..4 {
            let difference = local(utc)?.checked_sub(target).ok_or(Error::INVALID)?;
            utc = utc.checked_sub(difference).ok_or(Error::INVALID)?;
        }
        if local(utc)? != target {
            return Err(Error::INVALID);
        }
        let mut earliest = utc;
        for offset in [-86_400_i64, 86_400] {
            let probe = utc.checked_add(offset).ok_or(Error::INVALID)?;
            let zone = local(probe)?.checked_sub(probe).ok_or(Error::INVALID)?;
            let candidate = target.checked_sub(zone).ok_or(Error::INVALID)?;
            if candidate < earliest && local(candidate)? == target {
                earliest = candidate;
            }
        }
        Ok(earliest)
    };
    let start = utc_for(midnight)?;
    let end = utc_for(midnight.checked_add(86_400).ok_or(Error::INVALID)?)?;
    if !(1..=90_000).contains(&end.checked_sub(start).ok_or(Error::INVALID)?) {
        return Err(Error::INVALID);
    }
    Ok((iso_utc(start)?, iso_utc(end)?))
}

fn iso_utc(seconds: i64) -> Result<String, Error> {
    let (year, month, day) = crate::datetime::date(seconds.div_euclid(86_400)).ok_or(Error::INVALID)?;
    if !(2023..=9999).contains(&year) {
        return Err(Error::INVALID);
    }
    let time = seconds.rem_euclid(86_400);
    Ok(format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", time / 3600, time / 60 % 60, time % 60))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daily_range_respects_dst_and_rejects_an_invalid_clock() {
        let spring = day_range(1_711_886_400, |utc| Ok(utc + if utc < 1_711_846_800 { 3600 } else { 7200 })).unwrap();
        assert_eq!(spring, ("2024-03-30T23:00:00Z".into(), "2024-03-31T22:00:00Z".into()));
        let autumn = day_range(1_730_030_400, |utc| Ok(utc + if utc < 1_729_990_800 { 7200 } else { 3600 })).unwrap();
        assert_eq!(autumn, ("2024-10-26T22:00:00Z".into(), "2024-10-27T23:00:00Z".into()));
        assert_eq!(
            day_range_offset(1_730_203_200, 2, |utc| { Ok(utc + if utc < 1_729_990_800 { 7200 } else { 3600 }) })
                .unwrap(),
            autumn
        );
        assert_eq!(day_range(0, Ok), Err(Error::INVALID));
        assert_eq!(
            day_range(1_704_110_400, Ok).unwrap(),
            ("2024-01-01T00:00:00Z".into(), "2024-01-02T00:00:00Z".into())
        );
        assert_eq!(
            day_range(1_704_110_400, |utc| { Ok(utc + if utc < 1_704_067_200 { 0 } else { 3600 }) }),
            Err(Error::INVALID)
        );
    }

    #[test]
    fn ambiguous_midnight_selects_earliest_valid_instant() {
        let boundary = 1_704_067_200;
        let (start, end) = day_range(boundary + 43_200, |utc| Ok(utc + if utc < boundary { 3600 } else { 0 })).unwrap();
        assert_eq!((start.as_str(), end.as_str()), ("2023-12-31T23:00:00Z", "2024-01-02T00:00:00Z"));
    }
}
