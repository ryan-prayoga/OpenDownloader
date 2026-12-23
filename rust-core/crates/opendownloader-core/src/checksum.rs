//! Verifikasi SHA-256 untuk berkas hasil unduhan.

use std::path::Path;

use crate::error::{Error, Result};

/// Normalisasi dan validasi SHA-256 heksadesimal yang diminta pemanggil:
/// tepat 64 digit hex, hasilnya huruf kecil.
pub fn normalize_sha256(expected: &str) -> Result<String> {
    let value = expected.trim();
    if value.len() != 64 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(Error::InvalidRequest(
            "sha256 must be 64 hexadecimal digits".to_owned(),
        ));
    }
    Ok(value.to_ascii_lowercase())
}

/// Hitung SHA-256 berkas (heksadesimal huruf kecil). Membaca bertahap, aman untuk berkas besar.
pub fn sha256_file(path: &Path) -> Result<String> {
    use sha2::{Digest, Sha256};
    use std::fmt::Write as _;
    use std::io::Read;

    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        match file.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => hasher.update(&buf[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        }
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for byte in digest {
        write!(hex, "{byte:02x}").expect("menulis ke String");
    }
    Ok(hex)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    // FIPS 180-2 / NIST
    const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    const EMPTY: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

    fn file_with(content: &[u8]) -> tempfile::NamedTempFile {
        let mut f = tempfile::NamedTempFile::new().unwrap();
        f.write_all(content).unwrap();
        f.flush().unwrap();
        f
    }

    #[test]
    fn hashes_known_vector() {
        assert_eq!(sha256_file(file_with(b"abc").path()).unwrap(), ABC);
    }

    #[test]
    fn hashes_empty_file() {
        assert_eq!(sha256_file(file_with(b"").path()).unwrap(), EMPTY);
    }

    #[test]
    fn hashes_files_larger_than_the_read_buffer() {
        // 1 juta 'a': vektor NIST
        let f = file_with(&vec![b'a'; 1_000_000]);
        assert_eq!(
            sha256_file(f.path()).unwrap(),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }

    #[test]
    fn missing_file_is_an_io_error() {
        let err = sha256_file(Path::new("/nonexistent/odl-test")).unwrap_err();
        assert!(matches!(err, Error::Io(_)), "dapat: {err:?}");
    }

    #[test]
    fn normalize_lowercases_and_trims() {
        let upper = format!("  {}  ", ABC.to_uppercase());
        assert_eq!(normalize_sha256(&upper).unwrap(), ABC);
    }

    #[test]
    fn normalize_rejects_wrong_length_and_non_hex() {
        for bad in ["", "abc", &ABC[..63], &format!("{ABC}0"), &format!("{}g", &ABC[..63])] {
            let err = normalize_sha256(bad).unwrap_err();
            assert!(matches!(err, Error::InvalidRequest(_)), "input {bad:?}: {err:?}");
        }
    }
}
