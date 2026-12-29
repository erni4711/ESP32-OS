use esp32os_app::{Error, HatiExport, StreamingAuthenticatedGet, StreamingHttpObservation, StreamingHttpStatus};
use hati_core::ha_states_export::{self, Validator};

pub trait Transfer {
    fn poll(&self) -> Result<StreamingHttpObservation, Error>;
    fn read(&self, output: &mut [u8]) -> Result<usize, Error>;
    fn release(self) -> Result<(), Error>;
}

impl Transfer for StreamingAuthenticatedGet<'_> {
    fn poll(&self) -> Result<StreamingHttpObservation, Error> { StreamingAuthenticatedGet::poll(self) }
    fn read(&self, output: &mut [u8]) -> Result<usize, Error> { StreamingAuthenticatedGet::read(self, output) }
    fn release(self) -> Result<(), Error> { StreamingAuthenticatedGet::release(self) }
}

pub trait Sink {
    fn append(&mut self, data: &[u8]) -> Result<(), Error>;
    fn finish(&mut self) -> Result<(), Error>;
    fn abort(&mut self) -> Result<(), Error>;
}

impl Sink for HatiExport<'_> {
    fn append(&mut self, data: &[u8]) -> Result<(), Error> { HatiExport::append(self, data) }
    fn finish(&mut self) -> Result<(), Error> { HatiExport::finish(self) }
    fn abort(&mut self) -> Result<(), Error> { HatiExport::abort(self) }
}

#[derive(Debug)]
pub struct Failure {
    pub error: Error,
    pub release: Option<Error>,
    pub abort: Option<Error>,
    pub stage: &'static str,
    pub summary: Summary,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub bytes: u32,
    pub http_status: Option<u16>,
}

struct Active<T, S> {
    transfer: Option<T>,
    sink: S,
    validator: Option<Validator>,
    bytes: u32,
    http_status: Option<u16>,
}

pub struct Export<T, S> {
    active: Option<Active<T, S>>,
}

impl<T, S> Default for Export<T, S> {
    fn default() -> Self { Self { active: None } }
}

impl<T: Transfer, S: Sink> Export<T, S> {
    pub fn is_active(&self) -> bool { self.active.is_some() }

    pub fn start(&mut self, transfer: T, sink: S) -> Result<(), Error> {
        if self.active.is_some() { return Err(Error::BUSY); }
        self.active = Some(Active {
            transfer: Some(transfer), sink, validator: Some(Validator::new()), bytes: 0, http_status: None,
        });
        Ok(())
    }

    pub fn cancel(&mut self) -> Result<Option<Summary>, Failure> {
        let Some(mut active) = self.active.take() else { return Ok(None) };
        let release = active.transfer.take().and_then(|transfer| transfer.release().err());
        let abort = active.sink.abort().err();
        match release.or(abort) {
            Some(error) => Err(Failure { error, release, abort, stage: "cancel", summary: active.summary() }),
            None => Ok(Some(active.summary())),
        }
    }

    #[cfg(test)]
    pub fn tick(&mut self, buffer: &mut [u8]) -> Result<Option<u32>, Failure> {
        self.tick_with_discovery(buffer, |_, _| {})
    }

    pub fn tick_with_discovery(
        &mut self, buffer: &mut [u8], mut discovery: impl FnMut(&mut [u8], usize),
    ) -> Result<Option<u32>, Failure> {
        let Some(mut active) = self.active.take() else { return Ok(None) };
        match active.advance(buffer, &mut discovery) {
            Ok(false) => { self.active = Some(active); Ok(None) }
            Ok(true) => Ok(Some(active.bytes)),
            Err((stage, error)) => {
                let release = active.transfer.take().and_then(|transfer| transfer.release().err());
                let abort = active.sink.abort().err();
                Err(Failure { error, release, abort, stage, summary: active.summary() })
            }
        }
    }
}

impl<T: Transfer, S: Sink> Active<T, S> {
    fn summary(&self) -> Summary { Summary { bytes: self.bytes, http_status: self.http_status } }

    fn advance(
        &mut self, buffer: &mut [u8], discovery: &mut impl FnMut(&mut [u8], usize),
    ) -> Result<bool, (&'static str, Error)> {
        let transfer = self.transfer.as_ref().ok_or(("poll", Error::INVALID))?;
        let observation = transfer.poll().map_err(|error| ("poll", error))?;
        if observation.http_status.is_some() { self.http_status = observation.http_status; }
        if observation.http_status.is_some_and(|status| status != 200) { return Err(("http", Error::IO)); }
        match observation.status {
            StreamingHttpStatus::Failed(error) => return Err(("http", error)),
            StreamingHttpStatus::Cancelled => return Err(("http", Error::IO)),
            StreamingHttpStatus::TimedOut => return Err(("http", Error::TIMEOUT)),
            _ => {}
        }
        if observation.available != 0 {
            if observation.http_status != Some(200) { return Err(("http", Error::INVALID)); }
            let limit = buffer.len().min(observation.available as usize);
            let count = transfer.read(&mut buffer[..limit]).map_err(|error| ("read", error))?;
            if count == 0 || count > limit { return Err(("read", Error::INVALID)); }
            self.validator.as_mut().ok_or(("validate", Error::INVALID))?
                .feed(&buffer[..count]).map_err(|error| ("validate", validation_error(error)))?;
            self.sink.append(&buffer[..count]).map_err(|error| ("write", error))?;
            self.bytes = self.bytes.checked_add(count as u32).ok_or(("write", Error::MEDIA_TOO_LARGE))?;
            discovery(buffer, count);
            return Ok(false);
        }
        if observation.status == StreamingHttpStatus::Complete {
            if observation.http_status != Some(200) { return Err(("http", Error::INVALID)); }
            self.validator.take().ok_or(("validate", Error::INVALID))?.finish()
                .map_err(|error| ("validate", validation_error(error)))?;
            self.transfer.take().ok_or(("release", Error::INVALID))?.release().map_err(|error| ("release", error))?;
            self.sink.finish().map_err(|error| ("publish", error))?;
            return Ok(true);
        }
        Ok(false)
    }
}

fn validation_error(error: ha_states_export::Error) -> Error {
    match error {
        ha_states_export::Error::Invalid => Error::INVALID,
        ha_states_export::Error::TooLarge => Error::MEDIA_TOO_LARGE,
        ha_states_export::Error::NoMemory => Error(-30),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{rc::Rc, vec, vec::Vec};
    use core::cell::RefCell;

    struct MockTransfer {
        data: Vec<u8>,
        offset: RefCell<usize>,
        fail_after: Option<usize>,
        released: Rc<RefCell<bool>>,
    }

    impl Transfer for MockTransfer {
        fn poll(&self) -> Result<StreamingHttpObservation, Error> {
            let offset = *self.offset.borrow();
            if self.fail_after.is_some_and(|limit| offset >= limit) { return Err(Error::IO); }
            let remaining = self.data.len() - offset;
            Ok(StreamingHttpObservation {
                status: if remaining == 0 { StreamingHttpStatus::Complete } else { StreamingHttpStatus::Pending },
                http_status: Some(200),
                available: remaining.min(4096) as u32,
                worker_running: remaining != 0,
            })
        }

        fn read(&self, output: &mut [u8]) -> Result<usize, Error> {
            let mut offset = self.offset.borrow_mut();
            let count = output.len().min(self.data.len() - *offset);
            output[..count].copy_from_slice(&self.data[*offset..*offset + count]);
            *offset += count;
            Ok(count)
        }

        fn release(self) -> Result<(), Error> {
            *self.released.borrow_mut() = true;
            Ok(())
        }
    }

    #[derive(Default)]
    struct Disk {
        published: Vec<u8>,
        temporary: Vec<u8>,
        aborted: bool,
        fail_write: bool,
    }

    struct MockSink(Rc<RefCell<Disk>>);
    impl Sink for MockSink {
        fn append(&mut self, data: &[u8]) -> Result<(), Error> {
            let mut disk = self.0.borrow_mut();
            if disk.fail_write { return Err(Error::IO); }
            assert!(data.len() <= 4096);
            disk.temporary.extend_from_slice(data);
            Ok(())
        }
        fn finish(&mut self) -> Result<(), Error> {
            let mut disk = self.0.borrow_mut();
            disk.published = core::mem::take(&mut disk.temporary);
            Ok(())
        }
        fn abort(&mut self) -> Result<(), Error> {
            let mut disk = self.0.borrow_mut();
            disk.temporary.clear();
            disk.aborted = true;
            Ok(())
        }
    }

    fn run(data: Vec<u8>, fail_after: Option<usize>, fail_write: bool) -> (Result<u32, Error>, Disk, bool) {
        let disk = Rc::new(RefCell::new(Disk { published: b"[\"old\"]".to_vec(), fail_write, ..Disk::default() }));
        let released = Rc::new(RefCell::new(false));
        let transfer = MockTransfer { data, offset: RefCell::new(0), fail_after, released: released.clone() };
        let mut export = Export::default();
        export.start(transfer, MockSink(disk.clone())).unwrap();
        let result = loop {
            match export.tick(&mut [0; 4096]) {
                Ok(None) => {}
                Ok(Some(bytes)) => break Ok(bytes),
                Err(failure) => {
                    assert!(failure.release.is_none() && failure.abort.is_none());
                    break Err(failure.error);
                }
            }
        };
        let released = *released.borrow();
        let disk = Rc::try_unwrap(disk).ok().unwrap().into_inner();
        (result, disk, released)
    }

    #[test]
    fn exports_exact_complete_json_in_bounded_chunks() {
        let mut data = vec![b'['; 1];
        for index in 0..400 {
            if index != 0 { data.push(b','); }
            data.extend_from_slice(br#"{"entity_id":"sensor.example","attributes":{"state":"ok"}}"#);
        }
        data.push(b']');
        let (result, disk, released) = run(data.clone(), None, false);
        assert_eq!(result, Ok(data.len() as u32));
        assert_eq!(disk.published, data);
        assert!(!disk.aborted && released);
    }

    #[test]
    fn exports_a_full_8k_chunk_before_discovery() {
        struct LargeTransfer {
            data: Vec<u8>,
            read: RefCell<bool>,
        }
        impl Transfer for LargeTransfer {
            fn poll(&self) -> Result<StreamingHttpObservation, Error> {
                let read = *self.read.borrow();
                Ok(StreamingHttpObservation {
                    status: if read { StreamingHttpStatus::Complete } else { StreamingHttpStatus::Pending },
                    http_status: Some(200),
                    available: if read { 0 } else { self.data.len() as u32 },
                    worker_running: !read,
                })
            }
            fn read(&self, output: &mut [u8]) -> Result<usize, Error> {
                assert_eq!(output.len(), 8 * 1024);
                output.copy_from_slice(&self.data);
                *self.read.borrow_mut() = true;
                Ok(output.len())
            }
            fn release(self) -> Result<(), Error> { Ok(()) }
        }
        struct LargeSink(Rc<RefCell<Vec<u8>>>);
        impl Sink for LargeSink {
            fn append(&mut self, data: &[u8]) -> Result<(), Error> {
                assert_eq!(data.len(), 8 * 1024);
                self.0.borrow_mut().extend_from_slice(data);
                Ok(())
            }
            fn finish(&mut self) -> Result<(), Error> { Ok(()) }
            fn abort(&mut self) -> Result<(), Error> { Ok(()) }
        }
        let data = alloc::format!("[\"{}\"]", "x".repeat(8 * 1024 - 4)).into_bytes();
        let written = Rc::new(RefCell::new(Vec::new()));
        let mut export = Export::default();
        export.start(LargeTransfer { data: data.clone(), read: RefCell::new(false) }, LargeSink(written.clone())).unwrap();
        let mut buffer = vec![0; 8 * 1024];
        let mut seen = 0;
        assert!(export.tick_with_discovery(&mut buffer, |chunk, count| {
            assert_eq!(count, 8 * 1024);
            assert_eq!(&chunk[..count], &written.borrow()[..]);
            seen = count;
        }).unwrap().is_none());
        assert_eq!(seen, data.len());
        assert_eq!(export.tick(&mut buffer).unwrap(), Some(data.len() as u32));
        assert_eq!(&*written.borrow(), &data);
    }

    #[test]
    fn writes_each_chunk_before_passing_it_to_discovery() {
        let data = alloc::format!(
            r#"[{{"entity_id":"sensor.test","attributes":{{"ignored":"{}"}}}}]"#,
            "x".repeat(9000),
        ).into_bytes();
        let disk = Rc::new(RefCell::new(Disk::default()));
        let released = Rc::new(RefCell::new(false));
        let transfer = MockTransfer { data: data.clone(), offset: RefCell::new(0), fail_after: None, released };
        let mut export = Export::default();
        export.start(transfer, MockSink(disk.clone())).unwrap();
        let mut seen = Vec::new();
        let mut buffer = [0; 4096];
        loop {
            let result = export.tick_with_discovery(&mut buffer, |buffer, count| {
                seen.extend_from_slice(&buffer[..count]);
                assert_eq!(disk.borrow().temporary, seen);
            }).unwrap_or_else(|failure| panic!("export failed: {}", failure.error.0));
            if result.is_some() { break; }
        }
        assert_eq!(seen, data);
        assert_eq!(disk.borrow().published, data);
    }

    #[test]
    fn failed_truncated_and_unwritable_exports_preserve_previous_snapshot() {
        for (data, fail_after, fail_write) in [
            (b"[{\"entity_id\":\"sensor.x\"}".to_vec(), None, false),
            (b"[1,2,3]".to_vec(), Some(0), false),
            (b"[1,2,3]".to_vec(), None, true),
        ] {
            let (result, disk, released) = run(data, fail_after, fail_write);
            assert!(result.is_err());
            assert_eq!(disk.published, b"[\"old\"]");
            assert!(disk.aborted && released);
        }
    }

    #[test]
    fn cancellation_reports_both_cleanup_failures() {
        struct FailingRelease;
        impl Transfer for FailingRelease {
            fn poll(&self) -> Result<StreamingHttpObservation, Error> { unreachable!() }
            fn read(&self, _: &mut [u8]) -> Result<usize, Error> { unreachable!() }
            fn release(self) -> Result<(), Error> { Err(Error::IO) }
        }
        struct FailingAbort;
        impl Sink for FailingAbort {
            fn append(&mut self, _: &[u8]) -> Result<(), Error> { unreachable!() }
            fn finish(&mut self) -> Result<(), Error> { unreachable!() }
            fn abort(&mut self) -> Result<(), Error> { Err(Error::INVALID) }
        }
        let mut export = Export::default();
        export.start(FailingRelease, FailingAbort).unwrap();
        let failure = export.cancel().unwrap_err();
        assert_eq!(failure.release, Some(Error::IO));
        assert_eq!(failure.abort, Some(Error::INVALID));
        assert!(!export.is_active());
    }

    #[test]
    fn terminal_http_failures_abort_without_publishing() {
        struct Terminal(StreamingHttpObservation, Rc<RefCell<bool>>);
        impl Transfer for Terminal {
            fn poll(&self) -> Result<StreamingHttpObservation, Error> { Ok(self.0) }
            fn read(&self, _: &mut [u8]) -> Result<usize, Error> { panic!("must not read") }
            fn release(self) -> Result<(), Error> { *self.1.borrow_mut() = true; Ok(()) }
        }
        for (status, http_status, available) in [
            (StreamingHttpStatus::Cancelled, Some(200), 0),
            (StreamingHttpStatus::TimedOut, Some(200), 0),
            (StreamingHttpStatus::Failed(Error::MEDIA_TOO_LARGE), Some(200), 0),
            (StreamingHttpStatus::Complete, Some(401), 0),
            (StreamingHttpStatus::Pending, None, 1),
        ] {
            let disk = Rc::new(RefCell::new(Disk { published: b"[\"old\"]".to_vec(), ..Disk::default() }));
            let released = Rc::new(RefCell::new(false));
            let observation = StreamingHttpObservation { status, http_status, available, worker_running: false };
            let mut export = Export::default();
            export.start(Terminal(observation, released.clone()), MockSink(disk.clone())).unwrap();
            let failure = match export.tick(&mut [0; 4096]) {
                Err(failure) => failure,
                _ => panic!("expected HTTP failure"),
            };
            assert_eq!(failure.stage, "http");
            assert_eq!(failure.summary, Summary { bytes: 0, http_status });
            assert_eq!(disk.borrow().published, b"[\"old\"]");
            assert!(disk.borrow().aborted && *released.borrow());
        }
    }

    #[test]
    fn failures_and_cancellation_report_stage_and_completed_bytes() {
        let data = alloc::format!("[\"{}\"]", "x".repeat(5000)).into_bytes();
        let released = Rc::new(RefCell::new(false));
        let disk = Rc::new(RefCell::new(Disk::default()));
        let mut export = Export::default();
        export.start(MockTransfer {
            data: data.clone(), offset: RefCell::new(0), fail_after: Some(4096), released: released.clone(),
        }, MockSink(disk.clone())).unwrap();
        assert!(export.tick(&mut [0; 4096]).unwrap().is_none());
        let failure = match export.tick(&mut [0; 4096]) {
            Err(failure) => failure,
            _ => panic!("expected poll failure"),
        };
        assert_eq!(failure.stage, "poll");
        assert_eq!(failure.summary, Summary { bytes: 4096, http_status: Some(200) });
        assert!(disk.borrow().aborted && *released.borrow());

        let mut export = Export::default();
        export.start(MockTransfer {
            data, offset: RefCell::new(0), fail_after: None, released: Rc::new(RefCell::new(false)),
        }, MockSink(Rc::new(RefCell::new(Disk::default())))).unwrap();
        assert!(export.tick(&mut [0; 4096]).unwrap().is_none());
        assert_eq!(export.cancel().unwrap(), Some(Summary { bytes: 4096, http_status: Some(200) }));
        assert_eq!(export.cancel().unwrap(), None);
    }
}
