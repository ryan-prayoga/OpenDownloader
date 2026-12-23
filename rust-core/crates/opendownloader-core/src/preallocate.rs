//! Pemesanan ruang disk di muka (`fcntl(F_PREALLOCATE)` di macOS) agar unduhan besar
//! tidak terfragmentasi dan kehabisan disk terdeteksi sebelum byte pertama diunduh.

use std::fs::File;

use crate::error::{Error, Result};

/// Seberapa jauh ruang berhasil dipesan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reservation {
    /// Blok disk sudah dipesan (`F_PREALLOCATE`).
    Reserved,
    /// Berkas hanya diperpanjang (sparse): filesystem tidak mendukung `F_PREALLOCATE`
    /// atau platform bukan macOS.
    LengthOnly,
    /// Berkas sudah sebesar atau lebih besar dari yang diminta; tidak ada yang dipesan.
    NotNeeded,
}

/// Pastikan `file` berukuran `len` byte dan, kalau bisa, blok disknya sudah dipesan.
///
/// Isi yang sudah ada tidak diubah (berkas hanya diperpanjang, tidak pernah dipotong
/// di bawah `len` lama yang lebih besar). Gagal dengan `Error::NoSpace` kalau disk
/// tidak cukup, dan `Error::InvalidRequest` kalau `len` tidak muat di `off_t`.
pub fn preallocate(file: &File, len: u64) -> Result<Reservation> {
    let target = i64::try_from(len)
        .map_err(|_| Error::InvalidRequest(format!("a size of {len} bytes exceeds the off_t limit")))?;
    let current = file.metadata()?.len();
    if current >= len {
        return Ok(Reservation::NotNeeded);
    }

    // `target - current` selalu positif dan muat di i64.
    let outcome = match reserve(file, target - current as i64) {
        Ok(()) => Reservation::Reserved,
        Err(e) if is_no_space(&e) => return Err(Error::NoSpace { needed: len - current }),
        Err(e) if is_unsupported(&e) => Reservation::LengthOnly,
        Err(e) => return Err(e.into()),
    };
    file.set_len(len)?;
    Ok(outcome)
}

/// ENOSPC (disk penuh), EDQUOT (kuota), EFBIG (melebihi batas ukuran berkas filesystem).
fn is_no_space(e: &std::io::Error) -> bool {
    matches!(
        e.raw_os_error(),
        Some(libc::ENOSPC | libc::EDQUOT | libc::EFBIG)
    )
}

fn is_unsupported(e: &std::io::Error) -> bool {
    matches!(
        e.raw_os_error(),
        Some(libc::ENOTSUP | libc::EINVAL | libc::ENOTTY)
    )
}

/// Pesan `bytes` blok baru mulai dari EOF fisik. Coba kontigu dulu, lalu non-kontigu.
#[cfg(target_os = "macos")]
fn reserve(file: &File, bytes: i64) -> std::io::Result<()> {
    use std::os::fd::AsRawFd;

    let mut store = libc::fstore_t {
        fst_flags: libc::F_ALLOCATECONTIG | libc::F_ALLOCATEALL,
        fst_posmode: libc::F_PEOFPOSMODE,
        fst_offset: 0,
        fst_length: bytes,
        fst_bytesalloc: 0,
    };
    let fd = file.as_raw_fd();
    // SAFETY: `fd` hidup selama `file` dipinjam; `store` adalah fstore_t yang valid.
    if unsafe { libc::fcntl(fd, libc::F_PREALLOCATE, &mut store) } == -1 {
        store.fst_flags = libc::F_ALLOCATEALL;
        // SAFETY: sama seperti di atas.
        if unsafe { libc::fcntl(fd, libc::F_PREALLOCATE, &mut store) } == -1 {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn reserve(_file: &File, _bytes: i64) -> std::io::Result<()> {
    Err(std::io::Error::from_raw_os_error(libc::ENOTSUP))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Seek, SeekFrom, Write};

    const MIB: u64 = 1024 * 1024;

    fn temp_file() -> File {
        tempfile::tempfile().expect("tempfile")
    }

    #[test]
    fn sets_the_requested_length() {
        let f = temp_file();
        preallocate(&f, 4 * MIB).unwrap();
        assert_eq!(f.metadata().unwrap().len(), 4 * MIB);
    }

    #[test]
    fn zero_length_is_a_noop() {
        let f = temp_file();
        preallocate(&f, 0).unwrap();
        assert_eq!(f.metadata().unwrap().len(), 0);
    }

    #[test]
    fn existing_content_is_preserved() {
        let mut f = temp_file();
        f.write_all(b"abc").unwrap();
        preallocate(&f, 4 * MIB).unwrap();
        f.seek(SeekFrom::Start(0)).unwrap();
        let mut head = [0u8; 3];
        f.read_exact(&mut head).unwrap();
        assert_eq!(&head, b"abc");
        assert_eq!(f.metadata().unwrap().len(), 4 * MIB);
    }

    #[test]
    fn never_truncates_a_larger_file() {
        let f = temp_file();
        f.set_len(8 * MIB).unwrap();
        preallocate(&f, 4 * MIB).unwrap();
        assert_eq!(f.metadata().unwrap().len(), 8 * MIB);
    }

    #[test]
    fn repeated_calls_do_not_grow_allocation() {
        let f = temp_file();
        preallocate(&f, 4 * MIB).unwrap();
        preallocate(&f, 4 * MIB).unwrap();
        assert_eq!(f.metadata().unwrap().len(), 4 * MIB);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_reserves_physical_blocks_not_just_a_sparse_length() {
        use std::os::unix::fs::MetadataExt;
        let f = temp_file();
        let outcome = preallocate(&f, 16 * MIB).unwrap();
        assert_eq!(outcome, Reservation::Reserved);
        let allocated = f.metadata().unwrap().blocks() * 512;
        assert!(
            allocated >= 16 * MIB,
            "hanya {allocated} byte dialokasikan untuk 16 MiB"
        );
    }

    #[test]
    fn length_beyond_off_t_is_invalid() {
        let f = temp_file();
        let err = preallocate(&f, u64::MAX).unwrap_err();
        assert!(matches!(err, Error::InvalidRequest(_)), "dapat: {err:?}");
        assert_eq!(f.metadata().unwrap().len(), 0);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn size_beyond_filesystem_limit_reports_no_space_and_leaves_file_untouched() {
        // macOS menjawab EFBIG untuk ukuran sebesar ini.
        let f = temp_file();
        let err = preallocate(&f, 1 << 60).unwrap_err();
        assert!(matches!(err, Error::NoSpace { .. }), "dapat: {err:?}");
        assert_eq!(f.metadata().unwrap().len(), 0);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn size_beyond_free_disk_reports_no_space_and_leaves_file_untouched() {
        // 1 PiB: di bawah batas ukuran berkas, jauh di atas disk mana pun.
        let f = temp_file();
        let err = preallocate(&f, 1 << 50).unwrap_err();
        assert!(matches!(err, Error::NoSpace { needed } if needed == 1 << 50), "dapat: {err:?}");
        assert_eq!(f.metadata().unwrap().len(), 0);
    }
}
