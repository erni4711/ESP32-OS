//! Optional private trust anchor for Home Assistant connections.

use std::ffi::CString;
use std::io::{self, Read};
use std::path::Path;

const PATH: &str = "/daten/hati/ha-ca.pem";
const MAX_BYTES: u64 = 8192;

pub fn load() -> Result<Option<CString>, String> {
    load_path(Path::new(PATH))
}

fn load_path(path: &Path) -> Result<Option<CString>, String> {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("Cannot read Home Assistant CA certificate".into()),
    };
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes).map_err(|_| "Cannot read Home Assistant CA certificate")?;
    if bytes.len() as u64 > MAX_BYTES
        || !bytes.starts_with(b"-----BEGIN CERTIFICATE-----")
        || !bytes.windows(b"-----END CERTIFICATE-----".len()).any(|part| part == b"-----END CERTIFICATE-----")
    {
        return Err("Invalid Home Assistant CA certificate".into());
    }
    CString::new(bytes).map(Some).map_err(|_| "Invalid Home Assistant CA certificate".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn optional_certificate_rejects_bad_and_oversized_files() {
        let directory = std::env::temp_dir().join(format!("esp32os-ha-ca-{}", std::process::id()));
        std::fs::create_dir(&directory).unwrap();
        let path = directory.join("ca.pem");
        assert!(load_path(&path).unwrap().is_none());
        assert!(load_path(&directory).is_err());
        std::fs::write(&path, b"-----BEGIN CERTIFICATE-----\nvalid\n-----END CERTIFICATE-----\n").unwrap();
        assert!(load_path(&path).unwrap().is_some());
        std::fs::write(&path, b"not a certificate").unwrap();
        assert!(load_path(&path).is_err());
        std::fs::write(&path, b"-----BEGIN CERTIFICATE-----\0-----END CERTIFICATE-----").unwrap();
        assert!(load_path(&path).is_err());
        let mut largest = b"-----BEGIN CERTIFICATE-----\n-----END CERTIFICATE-----".to_vec();
        largest.resize(MAX_BYTES as usize, b'\n');
        std::fs::write(&path, &largest).unwrap();
        assert!(load_path(&path).unwrap().is_some());
        largest.push(b'\n');
        std::fs::write(&path, &largest).unwrap();
        assert!(load_path(&path).is_err());
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_dir(&directory).unwrap();
    }
}
