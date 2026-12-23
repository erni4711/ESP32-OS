//! Ordered, owner-scoped staging of RGB565 Gallery preview frames.

use alloc::vec::Vec;

pub const MAX_CHUNK_BYTES: usize = 1984;
pub const BEGIN: u8 = 58;
pub const WRITE: u8 = 59;
pub const PUBLISH: u8 = 60;
pub const CANCEL: u8 = 61;
const HEADER: usize = 22;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Frame {
    pub generation: u64,
    pub sequence: u64,
    pub width: u16,
    pub height: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request<'a> {
    Begin(Frame),
    Write { frame: Frame, offset: u32, data: &'a [u8] },
    Publish(Frame),
    Cancel(Frame),
}

pub fn encode(request: &Request<'_>, output: &mut [u8]) -> Option<usize> {
    let (op, frame, length) = match request {
        Request::Begin(frame) => (BEGIN, frame, HEADER),
        Request::Write { frame, data, .. } if !data.is_empty() && data.len() <= MAX_CHUNK_BYTES && data.len() % 2 == 0 =>
            (WRITE, frame, HEADER + 4 + data.len()),
        Request::Publish(frame) => (PUBLISH, frame, HEADER),
        Request::Cancel(frame) => (CANCEL, frame, HEADER),
        _ => return None,
    };
    if frame.generation == 0 || frame.sequence == 0 || frame.width == 0 || frame.height == 0
        || length > crate::document_wire::MAX_FRAME
    {
        return None;
    }
    let output = output.get_mut(..length)?;
    output[0] = crate::document_wire::VERSION;
    output[1] = op;
    output[2..10].copy_from_slice(&frame.generation.to_le_bytes());
    output[10..18].copy_from_slice(&frame.sequence.to_le_bytes());
    output[18..20].copy_from_slice(&frame.width.to_le_bytes());
    output[20..22].copy_from_slice(&frame.height.to_le_bytes());
    if let Request::Write { offset, data, .. } = request {
        output[22..26].copy_from_slice(&offset.to_le_bytes());
        output[26..].copy_from_slice(data);
    }
    Some(length)
}

pub fn decode(bytes: &[u8]) -> Option<Request<'_>> {
    if bytes.len() < HEADER || bytes.len() > crate::document_wire::MAX_FRAME
        || bytes[0] != crate::document_wire::VERSION
    {
        return None;
    }
    let frame = Frame {
        generation: u64::from_le_bytes(bytes[2..10].try_into().ok()?),
        sequence: u64::from_le_bytes(bytes[10..18].try_into().ok()?),
        width: u16::from_le_bytes(bytes[18..20].try_into().ok()?),
        height: u16::from_le_bytes(bytes[20..22].try_into().ok()?),
    };
    if frame.generation == 0 || frame.sequence == 0 || frame.width == 0 || frame.height == 0 { return None; }
    match bytes[1] {
        BEGIN if bytes.len() == HEADER => Some(Request::Begin(frame)),
        WRITE if bytes.len() > HEADER + 4 && bytes.len() <= HEADER + 4 + MAX_CHUNK_BYTES
            && (bytes.len() - HEADER - 4) % 2 == 0 =>
            Some(Request::Write { frame, offset: u32::from_le_bytes(bytes[22..26].try_into().ok()?), data: &bytes[26..] }),
        PUBLISH if bytes.len() == HEADER => Some(Request::Publish(frame)),
        CANCEL if bytes.len() == HEADER => Some(Request::Cancel(frame)),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SendPhase {
    Begin,
    Write,
    Publish,
    Done,
}

/// Produces one bounded request at a time. Advance only after IPC accepts it;
/// the source pixels must remain unchanged until the frame is published.
pub struct Sender {
    frame: Frame,
    total: usize,
    offset: usize,
    phase: SendPhase,
}

impl Sender {
    pub fn new(frame: Frame) -> Option<Self> {
        if frame.generation == 0 || frame.sequence == 0 || frame.width == 0 || frame.height == 0 { return None; }
        let total = usize::from(frame.width).checked_mul(usize::from(frame.height))?.checked_mul(2)?;
        Some(Self { frame, total, offset: 0, phase: SendPhase::Begin })
    }

    pub fn done(&self) -> bool { self.phase == SendPhase::Done }

    pub fn next(&self, pixels: &[u32], output: &mut [u8]) -> Option<usize> {
        let count = usize::from(self.frame.width).checked_mul(usize::from(self.frame.height))?;
        if pixels.len() != count { return None; }
        match self.phase {
            SendPhase::Begin => encode(&Request::Begin(self.frame), output),
            SendPhase::Publish => encode(&Request::Publish(self.frame), output),
            SendPhase::Done => None,
            SendPhase::Write => {
                let mut data = [0; MAX_CHUNK_BYTES];
                let first = self.offset / 2;
                let count = (pixels.len() - first).min(MAX_CHUNK_BYTES / 2);
                for (index, &argb) in pixels[first..first + count].iter().enumerate() {
                    let alpha = (argb >> 24) & 255;
                    let red = (((argb >> 16) & 255) * alpha + 127) / 255;
                    let green = (((argb >> 8) & 255) * alpha + 127) / 255;
                    let blue = ((argb & 255) * alpha + 127) / 255;
                    let value = ((red >> 3) << 11 | (green >> 2) << 5 | blue >> 3) as u16;
                    data[index * 2..index * 2 + 2].copy_from_slice(&value.to_le_bytes());
                }
                encode(&Request::Write {
                    frame: self.frame, offset: u32::try_from(self.offset).ok()?, data: &data[..count * 2],
                }, output)
            }
        }
    }

    pub fn accepted(&mut self, pixels: &[u32]) -> bool {
        let Some(count) = usize::from(self.frame.width).checked_mul(usize::from(self.frame.height)) else { return false };
        if pixels.len() != count || self.phase == SendPhase::Done { return false; }
        self.phase = match self.phase {
            SendPhase::Begin => SendPhase::Write,
            SendPhase::Write => {
                self.offset += (self.total - self.offset).min(MAX_CHUNK_BYTES);
                if self.offset == self.total { SendPhase::Publish } else { SendPhase::Write }
            }
            SendPhase::Publish => SendPhase::Done,
            SendPhase::Done => return false,
        };
        true
    }
}

/// A separate staging area. Failed operations must leave it unchanged, and
/// `publish` must atomically replace the visible frame.
pub trait Stage {
    type Error;
    fn begin(&mut self, frame: Frame, bytes: u32) -> Result<(), Self::Error>;
    fn write(&mut self, offset: u32, data: &[u8]) -> Result<(), Self::Error>;
    fn publish(&mut self) -> Result<(), Self::Error>;
    fn discard(&mut self) -> Result<(), Self::Error>;
    fn reset(&mut self) -> Result<(), Self::Error>;
}

#[derive(Debug, PartialEq, Eq)]
pub enum MemoryError {
    Invalid,
    NoMemory,
    Allocation(i32),
}

pub struct Image<B = Vec<u8>> {
    pub frame: Frame,
    pub pixels: B,
}

pub trait MemoryAllocator {
    type Buffer: core::ops::DerefMut<Target = [u8]>;
    fn allocate(&self, length: usize) -> Result<Self::Buffer, MemoryError>;
    fn allocated_bytes(&self, buffer: &Self::Buffer) -> usize;
}

pub struct HeapAllocator;

impl MemoryAllocator for HeapAllocator {
    type Buffer = Vec<u8>;

    fn allocate(&self, length: usize) -> Result<Vec<u8>, MemoryError> {
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(length).map_err(|_| MemoryError::NoMemory)?;
        pixels.resize(length, 0);
        Ok(pixels)
    }

    fn allocated_bytes(&self, buffer: &Vec<u8>) -> usize { buffer.capacity() }
}

/// Keeps the published image while the next image is staged. The budget
/// includes both allocations, so a failed replacement cannot hide the old one.
pub struct MemoryStage<A: MemoryAllocator = HeapAllocator> {
    limit: usize,
    allocator: A,
    visible: Option<Image<A::Buffer>>,
    staged: Option<Image<A::Buffer>>,
}

impl MemoryStage<HeapAllocator> {
    pub fn new(limit: usize) -> Self {
        Self::with_allocator(limit, HeapAllocator)
    }
}

impl<A: MemoryAllocator> MemoryStage<A> {
    pub fn with_allocator(limit: usize, allocator: A) -> Self {
        Self { limit, allocator, visible: None, staged: None }
    }

    pub fn visible(&self) -> Option<&Image<A::Buffer>> {
        self.visible.as_ref()
    }
}

impl<A: MemoryAllocator> Stage for MemoryStage<A> {
    type Error = MemoryError;

    fn begin(&mut self, frame: Frame, bytes: u32) -> Result<(), MemoryError> {
        let length = usize::try_from(bytes).map_err(|_| MemoryError::Invalid)?;
        let expected = usize::from(frame.width).checked_mul(usize::from(frame.height))
            .and_then(|pixels| pixels.checked_mul(2)).ok_or(MemoryError::Invalid)?;
        if self.staged.is_some() || length == 0 || length != expected {
            return Err(MemoryError::Invalid);
        }
        let occupied = self.visible.as_ref().map_or(0, |image| self.allocator.allocated_bytes(&image.pixels));
        if length > self.limit.saturating_sub(occupied) { return Err(MemoryError::NoMemory); }
        let pixels = self.allocator.allocate(length)?;
        if pixels.len() != length || self.allocator.allocated_bytes(&pixels) > self.limit.saturating_sub(occupied) {
            return Err(MemoryError::NoMemory);
        }
        self.staged = Some(Image { frame, pixels });
        Ok(())
    }

    fn write(&mut self, offset: u32, data: &[u8]) -> Result<(), MemoryError> {
        let staged = self.staged.as_mut().ok_or(MemoryError::Invalid)?;
        let start = usize::try_from(offset).map_err(|_| MemoryError::Invalid)?;
        let end = start.checked_add(data.len()).ok_or(MemoryError::Invalid)?;
        staged.pixels.get_mut(start..end).ok_or(MemoryError::Invalid)?.copy_from_slice(data);
        Ok(())
    }

    fn publish(&mut self) -> Result<(), MemoryError> {
        self.visible = Some(self.staged.take().ok_or(MemoryError::Invalid)?);
        Ok(())
    }

    fn discard(&mut self) -> Result<(), MemoryError> {
        self.staged.take().ok_or(MemoryError::Invalid)?;
        Ok(())
    }

    fn reset(&mut self) -> Result<(), MemoryError> {
        self.staged = None;
        self.visible = None;
        Ok(())
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error<E> {
    Invalid,
    Stale,
    Busy,
    Incomplete,
    Stage(E),
}

struct Pending {
    frame: Frame,
    length: u32,
    received: u32,
}

pub struct Receiver<S> {
    stage: S,
    owner: u32,
    generation: u64,
    last_sequence: u64,
    viewport: (u16, u16),
    pending: Option<Pending>,
}

impl<S: Stage> Receiver<S> {
    pub fn new(stage: S, owner: u32, generation: u64, viewport: (u16, u16)) -> Option<Self> {
        if owner == 0 || generation == 0 || viewport.0 == 0 || viewport.1 == 0 { return None; }
        Some(Self { stage, owner, generation, last_sequence: 0, viewport, pending: None })
    }

    pub fn stage(&self) -> &S {
        &self.stage
    }

    pub fn discard_pending(&mut self, owner: u32) -> Result<(), Error<S::Error>> {
        self.authorize(owner)?;
        if self.pending.is_some() {
            self.stage.discard().map_err(Error::Stage)?;
            self.pending = None;
        }
        Ok(())
    }

    pub fn receive(&mut self, owner: u32, bytes: &[u8]) -> Result<(), Error<S::Error>> {
        match decode(bytes).ok_or(Error::Invalid)? {
            Request::Begin(frame) => self.begin(owner, frame),
            Request::Write { frame, offset, data } => self.write(owner, frame, offset, data),
            Request::Publish(frame) => self.publish(owner, frame),
            Request::Cancel(frame) => self.cancel(owner, frame),
        }
    }

    fn authorize(&self, owner: u32) -> Result<(), Error<S::Error>> {
        if owner == self.owner && owner != 0 { Ok(()) } else { Err(Error::Invalid) }
    }

    pub fn begin(&mut self, owner: u32, frame: Frame) -> Result<(), Error<S::Error>> {
        self.authorize(owner)?;
        if frame.generation != self.generation || frame.sequence <= self.last_sequence { return Err(Error::Stale); }
        if self.pending.is_some() { return Err(Error::Busy); }
        if frame.width == 0 || frame.height == 0 || frame.width > self.viewport.0 || frame.height > self.viewport.1 {
            return Err(Error::Invalid);
        }
        let length = u32::from(frame.width).checked_mul(u32::from(frame.height))
            .and_then(|pixels| pixels.checked_mul(2)).ok_or(Error::Invalid)?;
        self.stage.begin(frame, length).map_err(Error::Stage)?;
        self.last_sequence = frame.sequence;
        self.pending = Some(Pending { frame, length, received: 0 });
        Ok(())
    }

    pub fn write(&mut self, owner: u32, frame: Frame, offset: u32, data: &[u8]) -> Result<(), Error<S::Error>> {
        self.authorize(owner)?;
        let pending = self.pending.as_ref().ok_or(Error::Stale)?;
        if pending.frame != frame { return Err(Error::Stale); }
        if offset != pending.received || data.is_empty() || data.len() > MAX_CHUNK_BYTES || data.len() % 2 != 0 {
            return Err(Error::Invalid);
        }
        let end = offset.checked_add(data.len() as u32).ok_or(Error::Invalid)?;
        if end > pending.length { return Err(Error::Invalid); }
        self.stage.write(offset, data).map_err(Error::Stage)?;
        self.pending.as_mut().ok_or(Error::Stale)?.received = end;
        Ok(())
    }

    pub fn publish(&mut self, owner: u32, frame: Frame) -> Result<(), Error<S::Error>> {
        self.authorize(owner)?;
        let pending = self.pending.as_ref().ok_or(Error::Stale)?;
        if pending.frame != frame { return Err(Error::Stale); }
        if pending.received != pending.length { return Err(Error::Incomplete); }
        self.stage.publish().map_err(Error::Stage)?;
        self.pending = None;
        Ok(())
    }

    pub fn cancel(&mut self, owner: u32, frame: Frame) -> Result<(), Error<S::Error>> {
        self.authorize(owner)?;
        let pending = self.pending.as_ref().ok_or(Error::Stale)?;
        if pending.frame != frame { return Err(Error::Stale); }
        self.stage.discard().map_err(Error::Stage)?;
        self.pending = None;
        Ok(())
    }

    pub fn set_generation(&mut self, generation: u64) -> Result<(), Error<S::Error>> {
        if generation <= self.generation { return Err(Error::Stale); }
        self.stage.reset().map_err(Error::Stage)?;
        self.pending = None;
        self.generation = generation;
        self.last_sequence = 0;
        Ok(())
    }

    pub fn into_stage(self) -> Result<S, Self> {
        if self.pending.is_some() { Err(self) } else { Ok(self.stage) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    #[derive(Default)]
    struct Memory {
        staged: Vec<u8>,
        visible: Vec<u8>,
    }
    impl Stage for Memory {
        type Error = ();
        fn begin(&mut self, _: Frame, bytes: u32) -> Result<(), ()> {
            self.staged = alloc::vec![0; bytes as usize];
            Ok(())
        }
        fn write(&mut self, offset: u32, data: &[u8]) -> Result<(), ()> {
            self.staged[offset as usize..offset as usize + data.len()].copy_from_slice(data);
            Ok(())
        }
        fn publish(&mut self) -> Result<(), ()> {
            core::mem::swap(&mut self.visible, &mut self.staged);
            Ok(())
        }
        fn discard(&mut self) -> Result<(), ()> {
            self.staged.clear();
            Ok(())
        }
        fn reset(&mut self) -> Result<(), ()> {
            self.staged.clear();
            self.visible.clear();
            Ok(())
        }
    }

    #[test]
    fn only_complete_ordered_frames_are_published() {
        let mut receiver = Receiver::new(Memory::default(), 5, 1, (4, 4)).unwrap();
        let frame = Frame { generation: 1, sequence: 1, width: 2, height: 2 };
        assert_eq!(receiver.begin(6, frame), Err(Error::Invalid));
        receiver.begin(5, frame).unwrap();
        assert_eq!(receiver.write(5, frame, 2, &[1, 2]), Err(Error::Invalid));
        receiver.write(5, frame, 0, &[1, 2, 3, 4]).unwrap();
        assert_eq!(receiver.publish(5, frame), Err(Error::Incomplete));
        assert!(receiver.stage.visible.is_empty());
        receiver.write(5, frame, 4, &[5, 6, 7, 8]).unwrap();
        receiver.publish(5, frame).unwrap();
        assert_eq!(receiver.stage.visible, [1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(receiver.begin(5, frame), Err(Error::Stale));
    }

    #[test]
    fn generation_change_discards_inflight_frame() {
        let mut receiver = Receiver::new(Memory::default(), 5, 1, (4, 4)).unwrap();
        let old = Frame { generation: 1, sequence: 1, width: 1, height: 1 };
        receiver.begin(5, old).unwrap();
        receiver.write(5, old, 0, &[7, 8]).unwrap();
        receiver.set_generation(2).unwrap();
        assert_eq!(receiver.publish(5, old), Err(Error::Stale));
        assert!(receiver.stage.visible.is_empty());
        let next = Frame { generation: 2, ..old };
        receiver.begin(5, next).unwrap();
        receiver.write(5, next, 0, &[9, 10]).unwrap();
        receiver.publish(5, next).unwrap();
        let Ok(stage) = receiver.into_stage() else { panic!("unexpected pending frame") };
        assert_eq!(stage.visible, [9, 10]);
    }

    #[test]
    fn cancelled_frame_sequence_cannot_be_reused() {
        let mut receiver = Receiver::new(Memory::default(), 5, 1, (4, 4)).unwrap();
        let frame = Frame { generation: 1, sequence: 1, width: 1, height: 1 };
        receiver.begin(5, frame).unwrap();
        receiver.cancel(5, frame).unwrap();
        assert_eq!(receiver.begin(5, frame), Err(Error::Stale));
        assert_eq!(receiver.write(5, frame, 0, &[1, 2]), Err(Error::Stale));
        let next = Frame { sequence: 2, ..frame };
        receiver.begin(5, next).unwrap();
        let Err(mut receiver) = receiver.into_stage() else { panic!("pending frame was released") };
        assert_eq!(receiver.cancel(5, frame), Err(Error::Stale));
        receiver.write(5, next, 0, &[3, 4]).unwrap();
        receiver.publish(5, next).unwrap();
    }

    #[test]
    fn discarding_an_interrupted_frame_keeps_the_visible_image_and_sequence() {
        let mut receiver = Receiver::new(MemoryStage::new(8), 5, 1, (2, 1)).unwrap();
        let first = Frame { generation: 1, sequence: 1, width: 2, height: 1 };
        receiver.begin(5, first).unwrap();
        receiver.write(5, first, 0, &[1, 2, 3, 4]).unwrap();
        receiver.publish(5, first).unwrap();
        let interrupted = Frame { sequence: 2, ..first };
        receiver.begin(5, interrupted).unwrap();
        receiver.write(5, interrupted, 0, &[5, 6]).unwrap();
        assert_eq!(receiver.discard_pending(6), Err(Error::Invalid));
        receiver.discard_pending(5).unwrap();
        assert_eq!(receiver.stage().visible().unwrap().pixels, [1, 2, 3, 4]);
        assert_eq!(receiver.begin(5, interrupted), Err(Error::Stale));
        receiver.begin(5, Frame { sequence: 3, ..first }).unwrap();
    }

    #[test]
    fn memory_stage_preserves_published_pixels_within_budget() {
        let mut receiver = Receiver::new(MemoryStage::new(8), 5, 1, (4, 4)).unwrap();
        let first = Frame { generation: 1, sequence: 1, width: 2, height: 1 };
        receiver.begin(5, first).unwrap();
        receiver.write(5, first, 0, &[1, 2, 3, 4]).unwrap();
        receiver.publish(5, first).unwrap();

        let oversized = Frame { sequence: 2, width: 3, ..first };
        assert_eq!(receiver.begin(5, oversized), Err(Error::Stage(MemoryError::NoMemory)));
        assert_eq!(receiver.stage().visible().unwrap().pixels, [1, 2, 3, 4]);

        let replacement = Frame { sequence: 2, ..first };
        receiver.begin(5, replacement).unwrap();
        receiver.write(5, replacement, 0, &[5, 6]).unwrap();
        assert_eq!(receiver.publish(5, replacement), Err(Error::Incomplete));
        assert_eq!(receiver.stage().visible().unwrap().pixels, [1, 2, 3, 4]);
        receiver.cancel(5, replacement).unwrap();
        assert_eq!(receiver.stage().visible().unwrap().pixels, [1, 2, 3, 4]);
        receiver.set_generation(2).unwrap();
        assert!(receiver.stage().visible().is_none());
    }

    #[test]
    fn encoded_requests_obey_owner_and_generation_boundaries() {
        let mut receiver = Receiver::new(MemoryStage::new(8), 5, 1, (4, 4)).unwrap();
        let frame = Frame { generation: 1, sequence: 1, width: 2, height: 1 };
        let mut wire = [0; crate::document_wire::MAX_FRAME];
        let length = encode(&Request::Begin(frame), &mut wire).unwrap();
        assert_eq!(receiver.receive(6, &wire[..length]), Err(Error::Invalid));
        receiver.receive(5, &wire[..length]).unwrap();
        let length = encode(&Request::Write { frame, offset: 0, data: &[1, 2, 3, 4] }, &mut wire).unwrap();
        receiver.receive(5, &wire[..length]).unwrap();
        let length = encode(&Request::Publish(frame), &mut wire).unwrap();
        receiver.receive(5, &wire[..length]).unwrap();
        assert_eq!(receiver.stage().visible().unwrap().pixels, [1, 2, 3, 4]);
        receiver.set_generation(2).unwrap();
        assert_eq!(receiver.receive(5, &wire[..length]), Err(Error::Stale));
        assert!(receiver.stage().visible().is_none());
    }

    #[test]
    fn sender_retries_without_advancing_and_publishes_chunked_rgb565() {
        let frame = Frame { generation: 1, sequence: 1, width: 1100, height: 1 };
        let mut pixels = alloc::vec![0xffff0000; 1100];
        pixels[1099] = 0x800000ff;
        let mut sender = Sender::new(frame).unwrap();
        let mut receiver = Receiver::new(MemoryStage::new(2200), 5, 1, (1100, 1)).unwrap();
        let mut wire = [0; crate::document_wire::MAX_FRAME];
        let mut retry = [0; crate::document_wire::MAX_FRAME];
        let mut messages = 0;
        while !sender.done() {
            let size = sender.next(&pixels, &mut wire).unwrap();
            assert_eq!(sender.next(&pixels, &mut retry), Some(size));
            assert_eq!(&wire[..size], &retry[..size]);
            receiver.receive(5, &wire[..size]).unwrap();
            assert!(sender.accepted(&pixels));
            messages += 1;
        }
        assert_eq!(messages, 4);
        let image = receiver.stage().visible().unwrap();
        assert_eq!(&image.pixels[..2], &[0, 0xf8]);
        assert_eq!(&image.pixels[2198..], &[0x10, 0]);
        assert!(!sender.accepted(&pixels));
    }

    #[test]
    fn frame_requests_round_trip_and_reject_bad_lengths() {
        let frame = Frame { generation: 1, sequence: 2, width: 4, height: 3 };
        let requests = [
            Request::Begin(frame),
            Request::Write { frame, offset: 4, data: &[1, 2, 3, 4] },
            Request::Publish(frame),
            Request::Cancel(frame),
        ];
        let mut bytes = [0; crate::document_wire::MAX_FRAME];
        for request in &requests {
            let len = encode(request, &mut bytes).unwrap();
            assert_eq!(decode(&bytes[..len]), Some(*request));
            assert!(encode(request, &mut bytes[..len - 1]).is_none());
            assert!(decode(&bytes[..len - 1]).is_none());
        }
        assert!(encode(&Request::Write { frame, offset: 0, data: &[1] }, &mut bytes).is_none());
        let len = encode(&Request::Begin(frame), &mut bytes).unwrap();
        bytes[0] += 1;
        assert!(decode(&bytes[..len]).is_none());
    }

}
