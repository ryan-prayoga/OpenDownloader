//! Framing Chrome Native Messaging: 4 byte panjang (native-endian) + payload JSON.
//!
//! Di macOS (Intel dan Apple Silicon) native-endian sama dengan little-endian.

use std::fmt;
use std::io::{self, Read, Write};

/// Batas pesan masuk dari Chrome. Chrome mengizinkan sampai 4 GB, host membatasi
/// lebih ketat supaya panjang yang rusak tidak memicu alokasi besar.
pub const MAX_INCOMING_BYTES: u32 = 8 * 1024 * 1024;

/// Batas pesan keluar ke Chrome. Chrome menolak pesan host lebih dari 1 MB.
pub const MAX_OUTGOING_BYTES: usize = 1024 * 1024;

#[derive(Debug)]
pub enum FrameError {
    Io(io::Error),
    /// Stream putus di tengah header atau di tengah payload.
    Truncated,
    /// Panjang yang dideklarasikan melebihi batas. Body tidak dibaca, jadi
    /// stream tidak bisa disinkronkan ulang dan sesi harus diakhiri.
    TooLarge { declared: u64, max: u64 },
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FrameError::Io(e) => write!(f, "I/O error: {e}"),
            FrameError::Truncated => write!(f, "the stream ended in the middle of a frame"),
            FrameError::TooLarge { declared, max } => {
                write!(f, "a frame of {declared} bytes exceeds the limit of {max} bytes")
            }
        }
    }
}

impl std::error::Error for FrameError {}

impl From<io::Error> for FrameError {
    fn from(e: io::Error) -> Self {
        FrameError::Io(e)
    }
}

/// Baca satu frame. `Ok(None)` berarti EOF bersih tepat di batas frame
/// (Chrome menutup port); EOF di tengah frame adalah `Truncated`.
pub fn read_frame<R: Read>(reader: &mut R, max: u32) -> Result<Option<Vec<u8>>, FrameError> {
    let mut header = [0u8; 4];
    let mut filled = 0;
    while filled < header.len() {
        match reader.read(&mut header[filled..]) {
            Ok(0) if filled == 0 => return Ok(None),
            Ok(0) => return Err(FrameError::Truncated),
            Ok(n) => filled += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        }
    }

    let declared = u32::from_ne_bytes(header);
    if declared > max {
        return Err(FrameError::TooLarge {
            declared: u64::from(declared),
            max: u64::from(max),
        });
    }

    // take() menghindari alokasi `declared` byte di muka: buffer tumbuh sesuai
    // data yang benar-benar datang.
    let mut payload = Vec::new();
    reader.by_ref().take(u64::from(declared)).read_to_end(&mut payload)?;
    if payload.len() != declared as usize {
        return Err(FrameError::Truncated);
    }
    Ok(Some(payload))
}

/// Tulis satu frame lalu flush. Ditolak kalau payload melebihi batas Chrome.
pub fn write_frame<W: Write>(writer: &mut W, payload: &[u8]) -> Result<(), FrameError> {
    if payload.len() > MAX_OUTGOING_BYTES {
        return Err(FrameError::TooLarge {
            declared: payload.len() as u64,
            max: MAX_OUTGOING_BYTES as u64,
        });
    }
    let len = payload.len() as u32; // aman: sudah dibatasi 1 MiB di atas
    let mut buf = Vec::with_capacity(4 + payload.len());
    buf.extend_from_slice(&len.to_ne_bytes());
    buf.extend_from_slice(payload);
    writer.write_all(&buf)?;
    writer.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn frame(payload: &[u8]) -> Vec<u8> {
        let mut v = (payload.len() as u32).to_ne_bytes().to_vec();
        v.extend_from_slice(payload);
        v
    }

    #[test]
    fn roundtrip() {
        let mut out = Vec::new();
        write_frame(&mut out, br#"{"a":1}"#).unwrap();
        let got = read_frame(&mut Cursor::new(out), MAX_INCOMING_BYTES).unwrap();
        assert_eq!(got.as_deref(), Some(&br#"{"a":1}"#[..]));
    }

    #[test]
    fn clean_eof_is_none() {
        let got = read_frame(&mut Cursor::new(Vec::new()), MAX_INCOMING_BYTES).unwrap();
        assert!(got.is_none());
    }

    #[test]
    fn two_frames_back_to_back() {
        let mut data = frame(b"one");
        data.extend(frame(b"two"));
        let mut cur = Cursor::new(data);
        assert_eq!(read_frame(&mut cur, 64).unwrap().unwrap(), b"one");
        assert_eq!(read_frame(&mut cur, 64).unwrap().unwrap(), b"two");
        assert!(read_frame(&mut cur, 64).unwrap().is_none());
    }

    #[test]
    fn empty_payload_is_a_valid_frame() {
        let got = read_frame(&mut Cursor::new(frame(b"")), 64).unwrap();
        assert_eq!(got, Some(Vec::new()));
    }

    #[test]
    fn truncated_header_is_error() {
        let err = read_frame(&mut Cursor::new(vec![1, 0]), 64).unwrap_err();
        assert!(matches!(err, FrameError::Truncated));
    }

    #[test]
    fn truncated_payload_is_error() {
        let mut data = frame(b"hello");
        data.truncate(data.len() - 2);
        let err = read_frame(&mut Cursor::new(data), 64).unwrap_err();
        assert!(matches!(err, FrameError::Truncated));
    }

    #[test]
    fn oversized_declared_length_is_rejected_without_reading_body() {
        let data = (u32::MAX).to_ne_bytes().to_vec();
        let err = read_frame(&mut Cursor::new(data), 1024).unwrap_err();
        assert!(matches!(err, FrameError::TooLarge { .. }));
    }

    #[test]
    fn outgoing_over_chrome_limit_is_rejected() {
        let big = vec![b'x'; MAX_OUTGOING_BYTES + 1];
        let err = write_frame(&mut Vec::new(), &big).unwrap_err();
        assert!(matches!(err, FrameError::TooLarge { .. }));
    }
}
