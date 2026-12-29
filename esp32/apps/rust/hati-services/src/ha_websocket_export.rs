use esp32os_app::Error;
use hati_core::ha_discovery_cache as cache;

use crate::{ha_states_export::Sink, StorageError};

type Store<'a> = dyn cache::Store<Error = StorageError> + 'a;

enum Message<S> {
    Candidate { probe: cache::WebSocketRefresh, sink: S, bytes: u32 },
    Expected { probe: cache::WebSocketRefresh, sink: S, bytes: u32 },
    Ignore,
}

pub enum Event {
    Pending,
    Published(u32),
    Discarded,
}

pub struct Capture<S> {
    message: Option<Message<S>>,
    cleanup_error: Option<i32>,
}

impl<S> Default for Capture<S> {
    fn default() -> Self { Self { message: None, cleanup_error: None } }
}

fn cache_error(error: cache::Error<(), StorageError>) -> i32 {
    match error {
        cache::Error::Storage(error) => crate::storage_status(error),
        cache::Error::TooLarge => Error::MEDIA_TOO_LARGE.0,
        cache::Error::NoMemory => -30,
        cache::Error::RemoteFailure => Error::IO.0,
        _ => Error::INVALID.0,
    }
}

impl<S: Sink> Capture<S> {
    pub fn take_cleanup_error(&mut self) -> Option<i32> { self.cleanup_error.take() }

    fn abort(&mut self, sink: &mut S) {
        if let Err(error) = sink.abort() { self.cleanup_error = Some(error.0); }
    }

    pub fn cancel(&mut self) {
        match self.message.take() {
            Some(Message::Candidate { mut sink, .. } | Message::Expected { mut sink, .. }) =>
                self.abort(&mut sink),
            _ => {}
        }
    }

    pub fn chunk(
        &mut self, store: &Store<'_>, id: u64, data: &[u8], start: bool, end: bool,
        publish: bool, begin: impl FnOnce() -> Result<S, Error>,
    ) -> Result<Event, i32> {
        let current = if start {
            if self.message.is_some() { return Err(Error::INVALID.0); }
            let probe = cache::WebSocketRefresh::new_probe(store, id).map_err(cache_error)?;
            Message::Candidate { probe, sink: begin().map_err(|error| error.0)?, bytes: 0 }
        } else {
            self.message.take().ok_or(Error::INVALID.0)?
        };
        let current = match current {
            Message::Candidate { mut probe, mut sink, mut bytes } => {
                let result = (|| {
                    if !data.is_empty() { sink.append(data).map_err(|error| error.0)?; }
                    bytes = bytes.checked_add(data.len() as u32).ok_or(Error::MEDIA_TOO_LARGE.0)?;
                    probe.feed_deferred(store, data, true).map_err(cache_error)
                })();
                let consumed = match result {
                    Ok(consumed) => consumed,
                    Err(code) => { self.abort(&mut sink); return Err(code); }
                };
                match probe.message_match() {
                    cache::WebSocketMatch::Other => {
                        self.abort(&mut sink);
                        Message::Ignore
                    }
                    cache::WebSocketMatch::Expected => {
                        if let Err(error) = probe.feed_deferred(store, &data[consumed..], false).map_err(cache_error) {
                            self.abort(&mut sink);
                            return Err(error);
                        }
                        Message::Expected { probe, sink, bytes }
                    }
                    cache::WebSocketMatch::Pending => Message::Candidate { probe, sink, bytes },
                }
            }
            Message::Expected { mut probe, mut sink, mut bytes } => {
                let result = (|| {
                    if !data.is_empty() { sink.append(data).map_err(|error| error.0)?; }
                    bytes = bytes.checked_add(data.len() as u32).ok_or(Error::MEDIA_TOO_LARGE.0)?;
                    probe.feed_deferred(store, data, false).map_err(cache_error)?;
                    Ok(())
                })();
                if let Err(code) = result { self.abort(&mut sink); return Err(code); }
                Message::Expected { probe, sink, bytes }
            }
            Message::Ignore => Message::Ignore,
        };
        if !end {
            self.message = Some(current);
            return Ok(Event::Pending);
        }
        match current {
            Message::Ignore => Ok(Event::Discarded),
            Message::Expected { probe, mut sink, bytes } => {
                if let Err(error) = probe.finish_probe::<StorageError>().map_err(cache_error) {
                    self.abort(&mut sink);
                    return Err(error);
                }
                if !publish {
                    self.abort(&mut sink);
                    return Ok(Event::Discarded);
                }
                if let Err(error) = sink.finish() {
                    self.abort(&mut sink);
                    return Err(error.0);
                }
                Ok(Event::Published(bytes))
            }
            Message::Candidate { mut sink, .. } => {
                self.abort(&mut sink);
                Err(Error::INVALID.0)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{format, rc::Rc, vec, vec::Vec};
    use core::cell::RefCell;

    struct NoCategoryStore;
    impl cache::Store for NoCategoryStore {
        type Error = StorageError;
        fn read(&self, _: &str, _: u32, _: &mut [u8]) -> Result<Option<usize>, StorageError> { panic!("category read") }
        fn reset(&self, _: &str) -> Result<(), StorageError> { panic!("category reset") }
        fn append(&self, _: &str, _: u32, _: &[u8]) -> Result<(), StorageError> { panic!("category append") }
        fn publish(&self, _: &[u8]) -> Result<(), StorageError> { panic!("category publish") }
    }

    #[derive(Default)]
    struct Disk { temporary: Vec<u8>, published: Vec<u8>, aborts: usize, fail: bool }
    struct File(Rc<RefCell<Disk>>);
    impl Sink for File {
        fn append(&mut self, data: &[u8]) -> Result<(), Error> {
            let mut disk = self.0.borrow_mut();
            if disk.fail { return Err(Error::IO); }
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
            disk.aborts += 1;
            Ok(())
        }
    }

    fn feed(capture: &mut Capture<File>, disk: &Rc<RefCell<Disk>>, message: &[u8], chunk: usize, publish: bool) -> Result<Event, i32> {
        let chunks: Vec<_> = message.chunks(chunk).collect();
        let mut event = Event::Pending;
        for (index, bytes) in chunks.iter().enumerate() {
            event = capture.chunk(&NoCategoryStore, 7, bytes, index == 0, index + 1 == chunks.len(), publish,
                || Ok(File(disk.clone())))?;
        }
        Ok(event)
    }

    #[test]
    fn saves_exact_large_reordered_response_and_discards_other_messages() {
        for chunk in [1, 37, 4096] {
            let disk = Rc::new(RefCell::new(Disk::default()));
            let mut capture = Capture::default();
            let event = br#"{"id":2,"type":"event","event":{"event_type":"state_changed"}}"#;
            assert!(matches!(feed(&mut capture, &disk, event, chunk, true), Ok(Event::Discarded)));
            let other = br#"{"id":8,"type":"result","success":true,"result":[]}"#;
            assert!(matches!(feed(&mut capture, &disk, other, chunk, true), Ok(Event::Discarded)));
            let response = format!(
                r#"{{"result":[{{"entity_id":"sensor.test","attributes":{{"value":"{}"}}}}],"id":7,"type":"result","success":true}}"#,
                "x".repeat(90000),
            ).into_bytes();
            assert!(matches!(feed(&mut capture, &disk, &response, chunk, true), Ok(Event::Published(size)) if size as usize == response.len()));
            let disk = disk.borrow();
            assert_eq!(disk.published, response);
            assert_eq!(disk.aborts, 2);
        }
    }

    #[test]
    fn failed_truncated_and_cancelled_responses_never_replace_snapshot() {
        for (response, publish, fail) in [
            (br#"{"id":7,"type":"result","success":false,"error":{}}"#.as_slice(), true, false),
            (br#"{"id":7,"type":"result","success":true,"result":["#.as_slice(), true, false),
            (br#"{"id":7,"type":"result","success":true,"result":[]}"#.as_slice(), false, false),
            (br#"{"id":7,"type":"result","success":true,"result":[]}"#.as_slice(), true, true),
        ] {
            let disk = Rc::new(RefCell::new(Disk { published: vec![42], fail, ..Disk::default() }));
            let result = feed(&mut Capture::default(), &disk, response, 3, publish);
            if !publish { assert!(matches!(result, Ok(Event::Discarded))); } else { assert!(result.is_err()); }
            assert_eq!(disk.borrow().published, [42]);
            assert_eq!(disk.borrow().aborts, 1);
        }
    }
}
