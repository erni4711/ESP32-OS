//! Validation and loading of the restricted ESP32-OS native app ELF format.
//!
//! `base` is the 32-bit address at which the caller will map `memory`; it is
//! deliberately independent of the host address of the slice.

use core::fmt;

pub const MAX_FILE_SIZE: usize = 512 * 1024;
// The firmware's esp32os_app_alloc must enforce the same image limit.
pub const MAX_IMAGE_SIZE: usize = 384 * 1024;

const MAX_SEGMENTS: usize = 16;
const PT_LOAD: u32 = 1;
const PT_DYNAMIC: u32 = 2;
const PT_NOTE: u32 = 4;
const PF_X: u32 = 1;
const PF_W: u32 = 2;

/// Optional package reservations; older EApps retain the native runner defaults.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryRequirements {
    heap_kb: usize,
    stack_kb: usize,
}

impl Default for MemoryRequirements {
    fn default() -> Self { Self { heap_kb: 512, stack_kb: 64 } }
}

impl MemoryRequirements {
    pub fn new(heap_kb: usize, stack_kb: usize) -> Result<Self, Error> {
        if !(32..=8192).contains(&heap_kb) || !(16..=256).contains(&stack_kb) {
            return Err(Error("EApp heap must be 32-8192 KiB and stack 16-256 KiB"));
        }
        Ok(Self { heap_kb, stack_kb })
    }

    pub fn heap_kb(self) -> usize { self.heap_kb }
    pub fn stack_kb(self) -> usize { self.stack_kb }

    pub fn parse(bytes: &[u8]) -> Result<Self, Error> {
        let mut end = bytes.len();
        if end >= 16 && &bytes[end - 16..end - 8] == b"EAPPDESK" {
            let version = u32_at(bytes, end - 8)?;
            let length = u32_at(bytes, end - 4)? as usize;
            if version != 1 || !(3..=2 + 64 + 16 * 1024).contains(&length) || length > end - 16 {
                return Err(Error("invalid desktop metadata length or version"));
            }
            end -= 16 + length;
        }
        if end < 20 || &bytes[end - 20..end - 12] != b"EAPPMEM\0" {
            if bytes[end.saturating_sub(19)..end].windows(8).any(|magic| magic == b"EAPPMEM\0") {
                return Err(Error("truncated EApp memory metadata"));
            }
            return Ok(Self::default());
        }
        if end >= 40 && &bytes[end - 40..end - 32] == b"EAPPMEM\0" {
            return Err(Error("duplicate EApp memory metadata"));
        }
        if u32_at(bytes, end - 12)? != 1 {
            return Err(Error("unsupported EApp memory metadata version"));
        }
        Self::new(u32_at(bytes, end - 8)? as usize, u32_at(bytes, end - 4)? as usize)
    }
}

/// A malformed or unsupported native app, or an unsuitable load destination.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Error(&'static str);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

#[derive(Clone, Copy)]
struct Segment {
    offset: usize,
    vaddr: usize,
    filesz: usize,
    memsz: usize,
    flags: u32,
    align: u32,
}

const EMPTY: Segment = Segment { offset: 0, vaddr: 0, filesz: 0, memsz: 0, flags: 0, align: 0 };

/// An ELF image whose complete load and relocation metadata has been checked.
pub struct Image<'a> {
    bytes: &'a [u8],
    segments: [Segment; MAX_SEGMENTS],
    count: usize,
    size: usize,
    entry: usize,
    rela_offset: usize,
    rela_size: usize,
}

fn range(start: usize, len: usize, limit: usize) -> Result<usize, Error> {
    let end = start.checked_add(len).ok_or(Error("range overflow"))?;
    if end > limit {
        return Err(Error("range outside file or image"));
    }
    Ok(end)
}

fn u16_at(b: &[u8], at: usize) -> Result<u16, Error> {
    let end = range(at, 2, b.len())?;
    Ok(u16::from_le_bytes([b[at], b[end - 1]]))
}

fn u32_at(b: &[u8], at: usize) -> Result<u32, Error> {
    let end = range(at, 4, b.len())?;
    Ok(u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[end - 1]]))
}

fn round4(n: usize) -> Result<usize, Error> {
    n.checked_add(3).map(|v| v & !3).ok_or(Error("note size overflow"))
}

impl<'a> Image<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() > MAX_FILE_SIZE {
            return Err(Error("ELF file too large"));
        }
        MemoryRequirements::parse(bytes)?;
        if bytes.len() < 52
            || &bytes[..4] != b"\x7fELF"
            || bytes[4] != 1
            || bytes[5] != 1
            || bytes[6] != 1
            || u16_at(bytes, 16)? != 3
            || u16_at(bytes, 18)? != 243
            || u32_at(bytes, 20)? != 1
            || u16_at(bytes, 40)? != 52
            || u16_at(bytes, 42)? != 32
        {
            return Err(Error("invalid or unsupported ELF32 RISC-V header"));
        }
        if u32_at(bytes, 36)? & !1 != 0 {
            return Err(Error("unsupported RISC-V ABI or ELF flags"));
        }
        let entry = u32_at(bytes, 24)? as usize;
        let phoff = u32_at(bytes, 28)? as usize;
        let phnum = u16_at(bytes, 44)? as usize;
        range(phoff, phnum.checked_mul(32).ok_or(Error("program header overflow"))?, bytes.len())?;

        let mut image =
            Self { bytes, segments: [EMPTY; MAX_SEGMENTS], count: 0, size: 0, entry, rela_offset: 0, rela_size: 0 };
        let mut dynamic = None;
        let mut found_note = false;
        for i in 0..phnum {
            let p = phoff + i * 32;
            let kind = u32_at(bytes, p)?;
            let offset = u32_at(bytes, p + 4)? as usize;
            let vaddr = u32_at(bytes, p + 8)? as usize;
            let filesz = u32_at(bytes, p + 16)? as usize;
            let memsz = u32_at(bytes, p + 20)? as usize;
            let flags = u32_at(bytes, p + 24)?;
            let align = u32_at(bytes, p + 28)?;
            match kind {
                PT_LOAD => {
                    if image.count == MAX_SEGMENTS {
                        return Err(Error("too many load segments"));
                    }
                    if filesz > memsz {
                        return Err(Error("load segment file size exceeds memory size"));
                    }
                    range(offset, filesz, bytes.len())?;
                    let end = range(vaddr, memsz, MAX_IMAGE_SIZE)?;
                    if align > 128 {
                        return Err(Error("unsupported load segment alignment above 128 bytes"));
                    }
                    if align > 1
                        && (!align.is_power_of_two() || (vaddr as u32 & (align - 1)) != (offset as u32 & (align - 1)))
                    {
                        return Err(Error("invalid load segment alignment"));
                    }
                    for old in &image.segments[..image.count] {
                        if memsz != 0 && old.memsz != 0 && vaddr < old.vaddr + old.memsz && old.vaddr < end {
                            return Err(Error("overlapping load segments"));
                        }
                    }
                    image.segments[image.count] = Segment { offset, vaddr, filesz, memsz, flags, align };
                    image.count += 1;
                    image.size = image.size.max(end);
                }
                PT_DYNAMIC => {
                    if dynamic.replace((offset, vaddr, filesz, memsz)).is_some() {
                        return Err(Error("multiple dynamic segments"));
                    }
                }
                PT_NOTE => {
                    let end = range(offset, filesz, bytes.len())?;
                    let mut pos = offset;
                    while pos < end {
                        range(pos, 12, end)?;
                        let namesz = u32_at(bytes, pos)? as usize;
                        let descsz = u32_at(bytes, pos + 4)? as usize;
                        let typ = u32_at(bytes, pos + 8)?;
                        pos += 12;
                        let name_end = range(pos, round4(namesz)?, end)?;
                        let desc_end = range(name_end, round4(descsz)?, end)?;
                        if namesz == 8 && typ == 1 && &bytes[pos..pos + 8] == b"ESP32OS\0" {
                            if descsz != 4 || u32_at(bytes, name_end)? != 1 {
                                return Err(Error("unsupported ESP32OS ABI note"));
                            }
                            found_note = true;
                        }
                        pos = desc_end;
                    }
                }
                // NULL, PHDR, GNU_STACK, GNU_RELRO, and RISC-V attributes do
                // not request runtime services. Everything else is rejected.
                0 | 6 | 0x6474_e551 | 0x6474_e552 | 0x7000_0003 => {}
                3 => return Err(Error("ELF interpreter is unsupported")),
                7 => return Err(Error("ELF TLS is unsupported")),
                _ => return Err(Error("unsupported program header")),
            }
        }
        if !found_note {
            return Err(Error("missing ESP32OS ABI note"));
        }
        if image.count == 0 || !image.segments[..image.count].iter().any(|s| s.vaddr == 0 && s.memsz != 0) {
            return Err(Error("load image must start at virtual address zero"));
        }
        if entry & 1 != 0
            || !image.segments[..image.count]
                .iter()
                .any(|s| s.flags & PF_X != 0 && entry >= s.vaddr && entry - s.vaddr < s.filesz)
        {
            return Err(Error("entry is not aligned executable file-backed code"));
        }
        image.size = image.size.checked_add(15).ok_or(Error("image size overflow"))? & !15;
        if image.size > MAX_IMAGE_SIZE {
            return Err(Error("load image too large"));
        }

        if let Some((offset, addr, filesz, memsz)) = dynamic {
            if filesz > memsz
                || filesz % 8 != 0
                || image.file_offset(addr, filesz)? != offset
                || !image.segments[..image.count]
                    .iter()
                    .any(|s| addr >= s.vaddr && addr - s.vaddr <= s.memsz && memsz <= s.memsz - (addr - s.vaddr))
            {
                return Err(Error("invalid dynamic segment mapping"));
            }
            let mut rela = None;
            let mut relasz = None;
            let mut relaent = None;
            let mut relacount = None;
            let mut symtab = None;
            let mut syment = None;
            let mut hash = None;
            let mut gnu_hash = None;
            let mut terminated = false;
            for pos in (offset..offset + filesz).step_by(8) {
                let tag = u32_at(bytes, pos)?;
                let val = u32_at(bytes, pos + 4)?;
                match tag {
                    0 => {
                        terminated = true;
                        break;
                    }
                    7 => {
                        if rela.replace(val).is_some() {
                            return Err(Error("duplicate DT_RELA"));
                        }
                    }
                    8 => {
                        if relasz.replace(val).is_some() {
                            return Err(Error("duplicate DT_RELASZ"));
                        }
                    }
                    9 => {
                        if relaent.replace(val).is_some() {
                            return Err(Error("duplicate DT_RELAENT"));
                        }
                    }
                    0x6fff_fff9 => {
                        if relacount.replace(val).is_some() {
                            return Err(Error("duplicate DT_RELACOUNT"));
                        }
                    }
                    4 => {
                        if hash.replace(val).is_some() {
                            return Err(Error("duplicate DT_HASH"));
                        }
                    }
                    6 => {
                        if symtab.replace(val).is_some() {
                            return Err(Error("duplicate DT_SYMTAB"));
                        }
                    }
                    11 => {
                        if syment.replace(val).is_some() {
                            return Err(Error("duplicate DT_SYMENT"));
                        }
                    }
                    0x6fff_fef5 => {
                        if gnu_hash.replace(val).is_some() {
                            return Err(Error("duplicate DT_GNU_HASH"));
                        }
                    }
                    // Symbol/hash/string tables and soname are inert: all
                    // relocations requiring symbol resolution are forbidden.
                    5 | 10 | 14 | 16 => {}
                    // DT_FLAGS / DT_FLAGS_1: reject features requiring a
                    // dynamic linker; SYMBOLIC, BIND_NOW, NOW, PIE are inert.
                    30 if val & !(2 | 8) == 0 => {}
                    0x6fff_fffb if val & !(1 | 0x0800_0000) == 0 => {}
                    1 => return Err(Error("DT_NEEDED imports are unsupported")),
                    _ => return Err(Error("unsupported dynamic tag")),
                }
            }
            if !terminated {
                return Err(Error("unterminated dynamic segment"));
            }
            match (symtab, syment) {
                (None, None) if hash.is_none() && gnu_hash.is_none() => {}
                (Some(addr), Some(16)) => {
                    let count = if let Some(addr) = hash {
                        let offset = image.file_offset(addr as usize, 8)?;
                        let buckets = u32_at(bytes, offset)? as usize;
                        let count = u32_at(bytes, offset + 4)? as usize;
                        let words = buckets
                            .checked_add(count)
                            .and_then(|n| n.checked_add(2))
                            .and_then(|n| n.checked_mul(4))
                            .ok_or(Error("dynamic hash size overflow"))?;
                        image.file_offset(addr as usize, words)?;
                        count
                    } else if let Some(addr) = gnu_hash {
                        image.gnu_symbol_count(addr as usize)?
                    } else {
                        return Err(Error("symbol table has no supported hash table"));
                    };
                    let size = count.checked_mul(16).ok_or(Error("symbol table size overflow"))?;
                    let offset = image.file_offset(addr as usize, size)?;
                    for i in 1..count {
                        if u16_at(bytes, offset + i * 16 + 14)? == 0 {
                            return Err(Error("undefined dynamic symbol import"));
                        }
                    }
                }
                _ => return Err(Error("incomplete or invalid dynamic symbol table")),
            }
            match (rela, relasz, relaent) {
                (None, None, None) => {}
                (Some(addr), Some(size), Some(12)) if size % 12 == 0 => {
                    image.rela_size = size as usize;
                    image.rela_offset = image.file_offset(addr as usize, size as usize)?;
                }
                _ => return Err(Error("incomplete or invalid RELA table")),
            }
            if let Some(count) = relacount {
                if count as usize > image.rela_size / 12 {
                    return Err(Error("DT_RELACOUNT exceeds relocation count"));
                }
                for i in 0..count as usize {
                    if u32_at(bytes, image.rela_offset + i * 12 + 4)? != 3 {
                        return Err(Error("DT_RELACOUNT prefix must contain symbol-zero R_RISCV_RELATIVE"));
                    }
                }
            }
        }
        for pos in (image.rela_offset..image.rela_offset + image.rela_size).step_by(12) {
            let dest = u32_at(bytes, pos)? as usize;
            let info = u32_at(bytes, pos + 4)?;
            let addend = u32_at(bytes, pos + 8)? as i32;
            if info == 0 {
                continue; // R_RISCV_NONE has no destination or addend.
            }
            if info != 3 {
                return Err(Error("unsupported relocation or symbol import"));
            }
            if dest & 3 != 0
                || !image.segments[..image.count].iter().any(|s| {
                    s.flags & PF_W != 0
                        && dest >= s.vaddr
                        && dest - s.vaddr <= s.memsz
                        && s.memsz - (dest - s.vaddr) >= 4
                })
            {
                return Err(Error("relocation destination is not writable and aligned"));
            }
            if addend < 0
                || !image.segments[..image.count].iter().any(|s| {
                    let a = addend as usize;
                    s.memsz != 0 && a >= s.vaddr && a - s.vaddr <= s.memsz
                })
            {
                return Err(Error("relocation addend is outside loaded segments"));
            }
        }
        Ok(image)
    }

    fn file_offset(&self, addr: usize, len: usize) -> Result<usize, Error> {
        for s in &self.segments[..self.count] {
            if addr >= s.vaddr {
                let delta = addr - s.vaddr;
                if delta <= s.filesz && len <= s.filesz - delta {
                    return Ok(s.offset + delta);
                }
            }
        }
        Err(Error("dynamic data is not file-backed by one load segment"))
    }

    fn gnu_symbol_count(&self, addr: usize) -> Result<usize, Error> {
        let off = self.file_offset(addr, 16)?;
        let buckets = u32_at(self.bytes, off)? as usize;
        let first = u32_at(self.bytes, off + 4)? as usize;
        let bloom = u32_at(self.bytes, off + 8)? as usize;
        if buckets == 0 || bloom == 0 {
            return Err(Error("invalid GNU hash header"));
        }
        let bucket_addr = addr
            .checked_add(16)
            .and_then(|n| bloom.checked_mul(4).and_then(|v| n.checked_add(v)))
            .ok_or(Error("GNU hash size overflow"))?;
        let bucket_bytes = buckets.checked_mul(4).ok_or(Error("GNU hash size overflow"))?;
        let bucket_off = self.file_offset(bucket_addr, bucket_bytes)?;
        let chain_addr = bucket_addr.checked_add(bucket_bytes).ok_or(Error("GNU hash size overflow"))?;
        let mut largest = 0;
        for i in 0..buckets {
            let index = u32_at(self.bytes, bucket_off + i * 4)? as usize;
            if index != 0 && index < first {
                return Err(Error("invalid GNU hash bucket"));
            }
            largest = largest.max(index);
        }
        if largest == 0 {
            return Ok(first);
        }
        let mut index = largest;
        loop {
            let delta = (index - first).checked_mul(4).ok_or(Error("GNU hash size overflow"))?;
            let chain = chain_addr.checked_add(delta).ok_or(Error("GNU hash size overflow"))?;
            let offset = self.file_offset(chain, 4)?;
            index = index.checked_add(1).ok_or(Error("GNU hash size overflow"))?;
            if u32_at(self.bytes, offset)? & 1 != 0 {
                return Ok(index);
            }
        }
    }

    pub fn memory_size(&self) -> usize {
        self.size
    }

    pub fn entry_offset(&self) -> usize {
        self.entry
    }

    /// Validate the mapping before modifying memory, then copy and relocate.
    pub fn load(&self, memory: &mut [u8], base: u32) -> Result<(), Error> {
        if memory.len() < self.size
            || base & 15 != 0
            || base.checked_add(self.size as u32).is_none()
            || self.segments[..self.count].iter().any(|s| s.align > 1 && base & (s.align - 1) != 0)
        {
            return Err(Error("destination size, base address, or alignment is invalid"));
        }
        // Check every address before touching the destination.
        for pos in (self.rela_offset..self.rela_offset + self.rela_size).step_by(12) {
            if u32_at(self.bytes, pos + 4)? == 3 {
                base.checked_add(u32_at(self.bytes, pos + 8)?).ok_or(Error("relocation address overflow"))?;
            }
        }
        memory[..self.size].fill(0);
        for s in &self.segments[..self.count] {
            memory[s.vaddr..s.vaddr + s.filesz].copy_from_slice(&self.bytes[s.offset..s.offset + s.filesz]);
        }
        for pos in (self.rela_offset..self.rela_offset + self.rela_size).step_by(12) {
            if u32_at(self.bytes, pos + 4)? == 3 {
                let dest = u32_at(self.bytes, pos)? as usize;
                let value = base + u32_at(self.bytes, pos + 8)?;
                memory[dest..dest + 4].copy_from_slice(&value.to_le_bytes());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{vec, vec::Vec};

    #[test]
    fn validates_relacount_prefix_bounds_and_duplicates() {
        let mut b = fixture();
        put32(&mut b, 52 + 2 * 32 + 16, 48);
        put32(&mut b, 52 + 2 * 32 + 20, 48);
        put32(&mut b, 0x198, 0x6fff_fff9);
        put32(&mut b, 0x19c, 1);
        assert!(Image::parse(&b).is_ok());

        put32(&mut b, 0x19c, 2);
        assert_eq!(Image::parse(&b).err(), Some(Error("DT_RELACOUNT exceeds relocation count")));
        put32(&mut b, 0x19c, u32::MAX);
        assert!(Image::parse(&b).is_err());
        put32(&mut b, 0x19c, 1);

        for info in [0, 2, 0x103] {
            put32(&mut b, 0x1c4, info);
            assert_eq!(
                Image::parse(&b).err(),
                Some(Error("DT_RELACOUNT prefix must contain symbol-zero R_RISCV_RELATIVE"))
            );
        }
        put32(&mut b, 0x1c4, 0);
        put32(&mut b, 0x19c, 0);
        assert!(Image::parse(&b).is_ok()); // NONE outside the counted prefix.
        put32(&mut b, 0x1a0, 0x6fff_fff9);
        assert_eq!(Image::parse(&b).err(), Some(Error("duplicate DT_RELACOUNT")));
    }

    #[test]
    fn caps_load_alignment_at_allocator_alignment() {
        let mut b = fixture();
        put32(&mut b, 52 + 28, 128);
        let image = Image::parse(&b).unwrap();
        image.load(&mut vec![0; image.memory_size()], 0x1080).unwrap();
        put32(&mut b, 52 + 28, 256);
        assert_eq!(Image::parse(&b).err(), Some(Error("unsupported load segment alignment above 128 bytes")));
    }

    fn put16(b: &mut [u8], at: usize, n: u16) {
        b[at..at + 2].copy_from_slice(&n.to_le_bytes());
    }

    fn put32(b: &mut [u8], at: usize, n: u32) {
        b[at..at + 4].copy_from_slice(&n.to_le_bytes());
    }

    fn ph(b: &mut [u8], i: usize, values: [u32; 7]) {
        for (off, value) in [0, 4, 8, 16, 20, 24, 28].into_iter().zip(values) {
            put32(b, 52 + i * 32 + off, value);
        }
    }

    fn fixture() -> Vec<u8> {
        let mut b = vec![0; 0x200];
        b[..7].copy_from_slice(b"\x7fELF\x01\x01\x01");
        put16(&mut b, 16, 3);
        put16(&mut b, 18, 243);
        put32(&mut b, 20, 1);
        put32(&mut b, 24, 0x100);
        put32(&mut b, 28, 52);
        put32(&mut b, 36, 1);
        put16(&mut b, 40, 52);
        put16(&mut b, 42, 32);
        put16(&mut b, 44, 4);
        ph(&mut b, 0, [PT_LOAD, 0, 0, 0x120, 0x120, 5, 16]);
        ph(&mut b, 1, [PT_LOAD, 0x140, 0x140, 0xa0, 0xc0, 6, 16]);
        ph(&mut b, 2, [PT_DYNAMIC, 0x180, 0x180, 32, 32, 6, 16]);
        ph(&mut b, 3, [PT_NOTE, 0x120, 0, 24, 24, 4, 4]);
        b[0x100..0x104].copy_from_slice(&[0x11, 0x22, 0x33, 0x44]);
        put32(&mut b, 0x120, 8);
        put32(&mut b, 0x124, 4);
        put32(&mut b, 0x128, 1);
        b[0x12c..0x134].copy_from_slice(b"ESP32OS\0");
        put32(&mut b, 0x134, 1);
        put32(&mut b, 0x180, 7);
        put32(&mut b, 0x184, 0x1c0);
        put32(&mut b, 0x188, 8);
        put32(&mut b, 0x18c, 12);
        put32(&mut b, 0x190, 9);
        put32(&mut b, 0x194, 12);
        put32(&mut b, 0x1c0, 0x1e0);
        put32(&mut b, 0x1c4, 3);
        put32(&mut b, 0x1c8, 0x100);
        b
    }

    #[test]
    fn loads_segments_bss_and_relative_relocation() {
        let b = fixture();
        let image = Image::parse(&b).unwrap();
        assert_eq!(image.entry_offset(), 0x100);
        assert_eq!(image.memory_size(), 0x200);
        let mut memory = vec![0xaa; 0x210];
        image.load(&mut memory, 0x1000).unwrap();
        assert_eq!(&memory[0x100..0x104], &[0x11, 0x22, 0x33, 0x44]);
        assert_eq!(&memory[0x1e0..0x1e4], &0x1100u32.to_le_bytes());
        assert!(memory[0x1e4..0x200].iter().all(|&b| b == 0));
        assert!(memory[0x120..0x140].iter().all(|&b| b == 0));
        assert!(memory[0x200..].iter().all(|&b| b == 0xaa));
    }

    #[test]
    fn accepts_384_kib_loaded_image_and_rejects_larger_images_and_files() {
        let mut b = fixture();
        put32(&mut b, 52 + 32 + 20, 384 * 1024 - 0x140);
        b.resize(512 * 1024, 0);
        let image = Image::parse(&b).unwrap();
        assert_eq!(image.memory_size(), 384 * 1024);
        let mut memory = vec![0; image.memory_size()];
        image.load(&mut memory, 0x1000).unwrap();

        put32(&mut b, 52 + 32 + 20, 384 * 1024 - 0x140 + 1);
        assert!(Image::parse(&b).is_err());
        put32(&mut b, 52 + 32 + 20, 384 * 1024 - 0x140);
        b.push(0);
        assert_eq!(Image::parse(&b).err(), Some(Error("ELF file too large")));
    }

    #[test]
    fn rejects_bad_headers_arch_flags_and_bounds() {
        let original = fixture();
        assert!(Image::parse(&original[..51]).is_err());
        let mut b = original.clone();
        b[0] = 0;
        assert!(Image::parse(&b).is_err());
        let mut b = original.clone();
        put16(&mut b, 18, 40);
        assert!(Image::parse(&b).is_err());
        for (offset, value) in [(36, 4), (28, u32::MAX), (52 + 16, u32::MAX), (52 + 20, 0x50001)] {
            let mut b = original.clone();
            put32(&mut b, offset, value);
            assert!(Image::parse(&b).is_err());
        }
        assert!(Image::parse(&vec![0; MAX_FILE_SIZE + 1]).is_err());
    }

    #[test]
    fn rejects_bad_note_and_entry() {
        let original = fixture();
        for (offset, value) in [(0x134, 2), (0x120, u32::MAX), (24, 0x101), (24, 0x140)] {
            let mut b = original.clone();
            put32(&mut b, offset, value);
            assert!(Image::parse(&b).is_err());
        }
        let mut b = original.clone();
        b[0x12c] = b'X';
        assert!(Image::parse(&b).is_err());
        let mut b = original;
        put32(&mut b, 52 + 16, 0x100);
        assert!(Image::parse(&b).is_err());
    }

    #[test]
    fn rejects_bad_segments() {
        let original = fixture();
        for (offset, value) in
            [(52 + 32 + 8, 0x110), (52 + 28, 3), (52 + 8, 16), (52 + 32 + 20, 8), (52 + 3 * 32, 7), (52 + 3 * 32, 3)]
        {
            let mut b = original.clone();
            put32(&mut b, offset, value);
            assert!(Image::parse(&b).is_err());
        }
    }

    #[test]
    fn rejects_unsupported_dynamic_and_relocations() {
        let original = fixture();
        for (offset, value) in [
            (0x180, 1),
            (0x180, 17),
            (0x180, 25),
            (0x1c4, 0x103),
            (0x1c4, 2),
            (0x1c0, 0x101),
            (0x1c0, 0x100),
            (0x1c8, u32::MAX),
            (0x1c8, 0x130),
            (0x184, 0x1ff),
        ] {
            let mut b = original.clone();
            put32(&mut b, offset, value);
            assert!(Image::parse(&b).is_err());
        }
    }

    #[test]
    fn load_failure_never_changes_destination() {
        let b = fixture();
        let image = Image::parse(&b).unwrap();
        let mut memory = vec![0xaa; image.memory_size()];
        assert!(image.load(&mut memory, 1).is_err());
        assert!(image.load(&mut memory, 0xffff_ff00).is_err());
        assert!(image.load(&mut memory[..100], 0x1000).is_err());
        assert!(memory.iter().all(|&v| v == 0xaa));
    }

    #[test]
    fn rejects_undefined_dynamic_symbols() {
        let mut b = fixture();
        put32(&mut b, 52 + 2 * 32 + 16, 56);
        put32(&mut b, 52 + 2 * 32 + 20, 56);
        put32(&mut b, 0x198, 4);
        put32(&mut b, 0x19c, 0x160);
        put32(&mut b, 0x1a0, 6);
        put32(&mut b, 0x1a4, 0x140);
        put32(&mut b, 0x1a8, 11);
        put32(&mut b, 0x1ac, 16);
        put32(&mut b, 0x160, 1);
        put32(&mut b, 0x164, 2);
        assert!(Image::parse(&b).is_err());
        put16(&mut b, 0x15e, 1);
        assert!(Image::parse(&b).is_ok());
    }

    #[test]
    fn validates_gnu_hash_symbols() {
        let mut b = fixture();
        put32(&mut b, 52 + 2 * 32 + 16, 56);
        put32(&mut b, 52 + 2 * 32 + 20, 56);
        put32(&mut b, 0x198, 0x6fff_fef5);
        put32(&mut b, 0x19c, 0x160);
        put32(&mut b, 0x1a0, 6);
        put32(&mut b, 0x1a4, 0x140);
        put32(&mut b, 0x1a8, 11);
        put32(&mut b, 0x1ac, 16);
        put32(&mut b, 0x160, 1); // bucket count
        put32(&mut b, 0x164, 1); // first hashed symbol
        put32(&mut b, 0x168, 1); // bloom words
        put32(&mut b, 0x174, 1); // first bucket
        put32(&mut b, 0x178, 1); // last chain element
        assert!(Image::parse(&b).is_err());
        put16(&mut b, 0x15e, 1);
        assert!(Image::parse(&b).is_ok());
        put32(&mut b, 0x174, u32::MAX);
        assert!(Image::parse(&b).is_err());
    }
}
