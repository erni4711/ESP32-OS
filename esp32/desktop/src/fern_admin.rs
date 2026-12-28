//! Bounded request/response transport for the authenticated Admin remote.

use crate::fern::{self, FernSitzung};
use kern::{grafik::Puffer, sys};
use std::time::{Duration, Instant};

const STRIP: usize = sys::FERN_STREIFEN_H;
const MAX_REPLY: usize = 64 * 1024;
const MAX_INPUT: usize = 4096;
const EXPIRES: Duration = Duration::from_secs(10);

#[derive(Debug)]
pub enum Error {
    Invalid,
    Ended,
    OutOfOrder,
    Capture(String),
}

struct Capture {
    puffer: Puffer,
    breite: usize,
    hoehe: usize,
    logisch_hoehe: usize,
    strip: usize,
    next: usize,
    seen: Vec<Option<u32>>,
    hashes: Vec<u64>,
    field: Vec<u16>,
}

impl Capture {
    fn new() -> Result<Self, Error> {
        let (w, h) = crate::shell::bildschirm();
        if w <= 0 || h <= 0 { return Err(Error::Capture("invalid screen dimensions".into())); }
        let mut strip = STRIP;
        let mut puffer = Puffer::fuer_display(w as usize, strip, 0);
        while 3 * puffer.gw() * puffer.gh() + 16 > MAX_REPLY && strip > 1 {
            strip /= 2;
            puffer = Puffer::fuer_display(w as usize, strip, 0);
        }
        let breite = puffer.gw();
        let hoehe = puffer.mass.kante(h) as usize;
        if h < strip as i32 || breite == 0 || breite > u16::MAX as usize
            || hoehe > u16::MAX as usize || 3 * breite * puffer.gh() + 16 > MAX_REPLY
        {
            return Err(Error::Capture("unsupported screen dimensions".into()));
        }
        let strips = (h as usize).div_ceil(strip);
        Ok(Self {
            puffer, breite, hoehe, logisch_hoehe: h as usize, strip, next: 0,
            seen: vec![None; strips],
            hashes: vec![u64::MAX; strips * breite.div_ceil(16)],
            field: Vec::new(),
        })
    }

    fn next(&mut self, output: &mut Vec<u8>) -> Result<(), Error> {
        output.clear();
        if output.capacity() < MAX_REPLY {
            output.try_reserve_exact(MAX_REPLY).map_err(|_| Error::Capture("remote frame allocation failed".into()))?;
        }
        output.push(1);
        let strips = self.seen.len();
        let max_strip = 3 * self.breite * self.puffer.gh() + 8;
        for _ in 0..strips {
            if output.len() + max_strip > MAX_REPLY && output.len() > 1 { break; }
            let index = self.next;
            if kern::mass::display().eins() {
                let y = index * self.strip;
                let height = self.strip.min(self.logisch_hoehe - y);
                self.puffer.h = height;
                let revision = sys::fern_streifen(&mut self.puffer, y, self.hoehe, self.seen[index]);
                self.puffer.h = self.strip;
                if let Some(revision) = revision.map_err(Error::Capture)? {
                    fern::kodieren(0, y, self.breite, &self.puffer.px[..self.breite * height], output);
                    self.seen[index] = Some(revision);
                }
            } else {
                let y = (index * self.strip).min(self.logisch_hoehe - self.strip);
                if sys::mitlesen_streifen(&mut self.puffer, y as i32, None).is_some() {
                    let fields = self.breite.div_ceil(16);
                    let top = self.puffer.mass.kante(y as i32) as usize;
                    fern::streifen(
                        &mut self.hashes[index * fields..][..fields], &self.puffer.px,
                        self.breite, top, &mut self.field, output,
                    );
                }
            }
            self.next = (index + 1) % strips;
            if self.next == 0 { break; }
        }
        Ok(())
    }
}

struct Session {
    id: String,
    owner: FernSitzung,
    capture: Capture,
    last_seen: Instant,
    sequence: u32,
    previous_request: Vec<u8>,
    previous_reply: Vec<u8>,
    scratch: Vec<u8>,
}

#[derive(Default)]
pub struct AdminRemote {
    session: Option<Session>,
}

impl AdminRemote {
    /// Call only after authenticating the Admin request.
    pub fn start(&mut self, id: String) -> Result<(usize, usize), Error> {
        if !valid_id(&id) { return Err(Error::Invalid); }
        let capture = Capture::new()?;
        let dimensions = (capture.breite, capture.hoehe);
        self.session = Some(Session {
            id, owner: FernSitzung::beginnen(), capture, last_seen: Instant::now(),
            sequence: 0, previous_request: Vec::new(), previous_reply: Vec::new(), scratch: Vec::new(),
        });
        Ok(dimensions)
    }

    pub fn expire(&mut self) {
        if self.session.as_ref().is_some_and(|s| s.last_seen.elapsed() >= EXPIRES || !s.owner.ist_aktiv()) {
            self.session = None;
        }
    }

    /// Each request has a session id and monotonically increasing sequence on
    /// its first line, followed by browser input messages, one per line.
    pub fn step(&mut self, body: &[u8]) -> Result<&[u8], Error> {
        self.expire();
        if body.len() > MAX_INPUT { return Err(Error::Invalid); }
        let text = std::str::from_utf8(body).map_err(|_| Error::Invalid)?;
        let (header, messages) = text.split_once('\n').ok_or(Error::Invalid)?;
        let (id, sequence) = header.split_once(',').ok_or(Error::Invalid)?;
        if !valid_id(id) { return Err(Error::Invalid); }
        let sequence = sequence.parse::<u32>().map_err(|_| Error::Invalid)?;
        if !messages.lines().all(valid_message) { return Err(Error::Invalid); }
        let session = self.session.as_mut().filter(|s| s.id == id).ok_or(Error::Ended)?;
        if sequence == session.sequence {
            if sequence == 0 || session.previous_request != body { return Err(Error::OutOfOrder); }
            session.last_seen = Instant::now();
            return Ok(&session.previous_reply);
        }
        if session.sequence.checked_add(1) != Some(sequence) { return Err(Error::OutOfOrder); }
        session.capture.next(&mut session.scratch)?;
        for message in messages.lines() {
            if session.owner.nachricht(message).is_none() { return Err(Error::Ended); }
        }
        if session.owner.nachricht("p").is_none() || !session.owner.tippen() { return Err(Error::Ended); }
        session.last_seen = Instant::now();
        session.sequence = sequence;
        session.previous_request.clear();
        session.previous_request.extend_from_slice(body);
        std::mem::swap(&mut session.previous_reply, &mut session.scratch);
        Ok(&session.previous_reply)
    }

    pub fn close(&mut self, id: &str) -> Result<(), Error> {
        self.expire();
        if self.session.as_ref().is_none_or(|s| s.id != id) { return Err(Error::Ended); }
        self.session = None;
        Ok(())
    }
}

fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

fn valid_message(message: &str) -> bool {
    if message.len() > 64 { return false; }
    let Some((kind, value)) = message.split_at_checked(1) else { return false };
    match kind {
        "p" | "u" => value.is_empty(),
        "t" => {
            let mut chars = value.chars();
            chars.next().is_some_and(|c| !c.is_control()) && chars.next().is_none()
        }
        "k" => matches!(value, "Enter" | "Backspace" | "Tab" | "Escape" | "ArrowLeft" | "ArrowRight"
            | "ArrowUp" | "ArrowDown" | "Home" | "End" | "Delete" | "PageUp" | "PageDown"),
        "d" | "m" | "w" => {
            let values: Vec<_> = value.split(',').collect();
            values.len() == if kind == "w" { 3 } else { 2 }
                && values[0].parse::<u16>().is_ok_and(|v| v < 32768)
                && values[1].parse::<u16>().is_ok_and(|v| v < 32768)
                && (kind != "w" || matches!(values[2], "-1" | "1"))
        }
        _ => false,
    }
}
