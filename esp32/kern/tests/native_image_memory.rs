use kern::native_image::{Image, MemoryRequirements};

fn trailer(version: u32, heap: u32, stack: u32) -> Vec<u8> {
    let mut bytes = b"EAPPMEM\0".to_vec();
    for value in [version, heap, stack] {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}

fn shortcut(mut bytes: Vec<u8>) -> Vec<u8> {
    let payload = b"\x04\x00TestPNG";
    bytes.extend_from_slice(payload);
    bytes.extend_from_slice(b"EAPPDESK");
    bytes.extend_from_slice(&1u32.to_le_bytes());
    bytes.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    bytes
}

#[test]
fn legacy_and_shortcut_packages_keep_defaults() {
    let legacy = b"legacy ELF".to_vec();
    for bytes in [legacy.clone(), shortcut(legacy)] {
        let memory = MemoryRequirements::parse(&bytes).unwrap();
        assert_eq!((memory.heap_kb(), memory.stack_kb()), (512, 64));
    }
}

#[test]
fn memory_only_and_shortcut_packages_use_the_same_reservation() {
    for (heap, stack) in [(96, 48), (32, 16), (8192, 256)] {
        let mut bytes = b"ELF".to_vec();
        bytes.extend(trailer(1, heap, stack));
        for bytes in [bytes.clone(), shortcut(bytes)] {
            let memory = MemoryRequirements::parse(&bytes).unwrap();
            assert_eq!((memory.heap_kb(), memory.stack_kb()), (heap as usize, stack as usize));
        }
    }
}

#[test]
fn malformed_memory_is_rejected_by_the_loader_not_defaulted() {
    for bytes in [
        trailer(2, 512, 64), trailer(1, 31, 64), trailer(1, 8193, 64),
        trailer(1, 512, 15), trailer(1, 512, 257),
        [trailer(1, 512, 64), trailer(1, 96, 48)].concat(),
    ] {
        for bytes in [bytes.clone(), shortcut(bytes)] {
            assert!(MemoryRequirements::parse(&bytes).is_err());
            let error = Image::parse(&bytes).err().unwrap().to_string();
            assert!(error.contains("memory") || error.contains("heap"), "{error}");
        }
    }
    let bytes = trailer(1, 512, 64);
    for length in 8..20 {
        assert!(MemoryRequirements::parse(&bytes[..length]).is_err(), "{length}");
        assert!(MemoryRequirements::parse(&shortcut(bytes[..length].to_vec())).is_err(), "{length}");
    }
    let mut bytes = shortcut(trailer(1, 96, 48));
    let offset = bytes.len() - 4;
    bytes[offset..].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(MemoryRequirements::parse(&bytes).is_err());
}
