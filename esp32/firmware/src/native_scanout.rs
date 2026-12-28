use crate::board::{LCD_H, LCD_W};
use crate::display::{DirectDisplay, DirectDisplayError, DirectFrame, Display, FB_BYTES, FB_COUNT};
use kern::native_scanout::{self as api, Info, Lease, Provider, Reply, Session};
use std::sync::{Condvar, Mutex, TryLockError};
use std::time::{Duration, Instant};

struct State {
    session: Session,
    direct: Option<DirectDisplay>,
    frame: Option<DirectFrame>,
    request: Option<(u32, u32, Lease)>,
    result: Option<Result<Reply, i32>>,
    stopped: Option<u32>,
    flip: bool,
    pointer: Option<(u16, u16)>,
    last_pointer: (u16, u16),
    seen_window: bool,
    ending: bool,
}

pub struct Controller {
    state: Mutex<State>,
    caller: Mutex<()>,
    wake: Condvar,
}

fn error(error: DirectDisplayError) -> i32 {
    match error {
        DirectDisplayError::Ownership(pudding_core::present::FrameOwnershipError::Busy) => -35,
        _ => {
            log::error!("Native LVGL scanout: {error:?}");
            -33
        }
    }
}

impl Controller {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(State {
                session: Session::default(), direct: None, frame: None, request: None, result: None,
                stopped: None, flip: false, pointer: None, last_pointer: (0, 0), seen_window: false, ending: false,
            }),
            caller: Mutex::new(()), wake: Condvar::new(),
        }
    }

    fn info(flip: bool) -> Info {
        Info {
            width: LCD_H as u32, height: LCD_W as u32,
            physical_width: LCD_W as u32, physical_height: LCD_H as u32,
            stride: (LCD_W * 2) as u32, bytes: FB_BYTES as u32, alignment: 2,
            buffers: FB_COUNT as u32, format: 1, orientation: if flip { 2 } else { 1 },
        }
    }

    /// Runs on the display thread, before any OS framebuffer is acquired.
    pub fn pump(&self, display: &mut Display) -> bool {
        let mut state = self.state.lock().expect("native scanout state poisoned");
        let was_exclusive = state.direct.is_some();
        if let Some(pid) = state.stopped.take()
            && state.session.owner() == Some(pid)
        {
            // The kernel reaper has verified termination of every writer.
            state.frame = None;
            state.session.writer_stopped(pid);
            if let Err(code) = Self::execute(&mut state, display, pid, api::LEAVE, Lease::default()) {
                if code == -35 { state.stopped = Some(pid); }
                else { log::error!("Native LVGL stopped-writer recovery failed: {code}; restart required"); }
            }
        }
        if let Some((pid, operation, lease)) = state.request.take() {
            state.result = Some(Self::execute(&mut state, display, pid, operation, lease));
            self.wake.notify_all();
        }
        let exclusive = state.direct.is_some();
        let owner = state.session.owner();
        let ending = state.ending;
        drop(state);
        if was_exclusive && !exclusive {
            kern::kern_abschnitt(|| kern::fenster::mit_welt(|world| world.alles()));
        }
        if let Some(pid) = owner.filter(|_| !ending) {
            let windows = kern::kern_abschnitt(|| kern::fenster::mit_welt(|world| world.fenster_liste()));
            let mut state = self.state.lock().expect("native scanout state poisoned");
            if windows.iter().any(|w| w.pid == pid && w.aktiv) {
                state.seen_window = true;
            } else if state.seen_window {
                state.ending = true;
                drop(state);
                // Home/overlays must stop the writer before OS output resumes.
                kern::prozess::beende(pid);
            }
        }
        exclusive
    }

    fn execute(state: &mut State, display: &mut Display, pid: u32, operation: u32, lease: Lease) -> Result<Reply, i32> {
        if operation == api::ENTER {
            state.session.enter(pid)?;
            match display.enter_exclusive(state.flip) {
                Ok(direct) => state.direct = Some(direct),
                Err(e) => {
                    state.session.leave(pid)?;
                    return Err(error(e));
                }
            }
            state.seen_window = false;
            state.ending = false;
            log::info!("LVGL_NATIVE_DIRECT: exclusive landscape FULL mode, {} buffers", FB_COUNT);
        } else {
            state.session.check_owner(pid)?;
            match operation {
                api::ACQUIRE => {
                    if state.frame.is_some() { return Err(-35); }
                    let mut frame = state.direct.as_ref().ok_or(-33)?.acquire_full().map_err(error)?;
                    let lease = state.session.acquire(pid, frame.pixels().as_mut_ptr() as usize)?;
                    state.frame = Some(frame);
                    return Ok(Reply { lease, ..Reply::default() });
                }
                api::PRESENT => {
                    state.session.validate(pid, lease)?;
                    let metrics = state.frame.as_mut().ok_or(-33)?.present_full(display, state.flip).map_err(error)?;
                    state.frame = None;
                    state.session.complete(pid, lease)?;
                    return Ok(Reply { metrics, ..Reply::default() });
                }
                api::CANCEL => {
                    state.session.validate(pid, lease)?;
                    state.frame = None;
                    state.session.complete(pid, lease)?;
                }
                api::LEAVE => {
                    if state.frame.is_some() { return Err(-35); }
                    display.leave_exclusive(state.direct.as_ref().ok_or(-33)?).map_err(error)?;
                    state.session.leave(pid)?;
                    state.direct = None;
                }
                _ => return Err(-33),
            }
        }
        Ok(Reply::default())
    }

    pub fn touch(&self, pointer: Option<(u16, u16)>, flip: bool) {
        let mut state = self.state.lock().expect("native scanout state poisoned");
        state.pointer = pointer.filter(|&(x, y)| (x as usize) < LCD_W && (y as usize) < LCD_H);
        if let Some(point) = state.pointer { state.last_pointer = point; }
        if state.session.owner().is_none() { state.flip = flip; }
    }
}

impl Provider for Controller {
    fn query(&self) -> Result<Info, i32> {
        if FB_COUNT < 2 { return Err(-34); }
        let state = self.state.lock().map_err(|_| -33)?;
        Ok(Self::info(state.flip))
    }

    fn command(&self, pid: u32, operation: u32, lease: Lease) -> Result<Reply, i32> {
        let _caller = self.caller.try_lock().map_err(|e| match e {
            TryLockError::WouldBlock => -35, TryLockError::Poisoned(_) => -33,
        })?;
        let mut state = self.state.lock().map_err(|_| -33)?;
        if state.request.is_some() || state.result.is_some() { return Err(-35); }
        state.request = Some((pid, operation, lease));
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if let Some(result) = state.result.take() { return result; }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                // Still holding state: the display thread cannot have started it.
                state.request = None;
                return Err(-38);
            }
            state = self.wake.wait_timeout(state, remaining).map_err(|_| -33)?.0;
        }
    }

    fn owns(&self, pid: u32) -> bool {
        self.state.lock().expect("native scanout state poisoned").session.owner() == Some(pid)
    }

    fn pointer(&self, pid: u32, output: &mut kern::native::Event) -> Result<(), i32> {
        let state = self.state.lock().map_err(|_| -33)?;
        state.session.check_owner(pid)?;
        output.kind = 6;
        let (x, y) = state.pointer.unwrap_or(state.last_pointer);
        output.x = if state.flip { y as i32 } else { LCD_H as i32 - 1 - y as i32 };
        output.y = if state.flip { LCD_W as i32 - 1 - x as i32 } else { x as i32 };
        output.buttons = u32::from(state.pointer.is_some());
        Ok(())
    }

    fn process_end(&self, pid: u32) {
        let mut state = self.state.lock().expect("native scanout state poisoned");
        if state.session.owner() == Some(pid) { state.stopped = Some(pid); }
    }

    fn snapshot(&self) -> Result<Option<(Info, Box<dyn kern::sys::DirektFoto>)>, String> {
        let state = self.state.lock().map_err(|e| e.to_string())?;
        match state.direct.as_ref() {
            None => Ok(None),
            Some(direct) => direct.snapshot()
                .map(|snapshot| Some((Self::info(state.flip), Box::new(snapshot) as Box<dyn kern::sys::DirektFoto>)))
                .map_err(|e| format!("{e:?}")),
        }
    }

}
