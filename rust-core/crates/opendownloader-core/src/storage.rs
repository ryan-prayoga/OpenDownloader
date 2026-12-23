//! Penyimpanan checkpoint unduhan di SQLite, dipakai untuk resume.
//!
//! Hanya unduhan yang belum selesai yang disimpan. Catatan dihapus saat unduhan
//! selesai atau dibatalkan. URL disimpan apa adanya karena dibutuhkan untuk resume
//! (bisa memuat token, jadi berkas database diperlakukan sebagai data pengguna).

use std::path::Path;
use std::sync::Mutex;

use rusqlite::Connection;

use crate::error::{Error, Result};
use crate::plan::SegmentRange;

/// Versi skema yang dikenal. Database dengan versi lebih tinggi ditolak.
pub const SCHEMA_VERSION: i64 = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SegmentState {
    pub range: SegmentRange,
    /// Jumlah byte yang sudah tertulis dari awal segmen (0..=range.len()).
    pub done: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadRecord {
    pub id: i64,
    pub url: String,
    pub dest: String,
    pub total: u64,
    /// ETag kuat atau Last-Modified, dipakai sebagai `If-Range` saat resume.
    pub validator: Option<String>,
    pub segments: Vec<SegmentState>,
}

pub struct Store {
    conn: Mutex<Connection>,
}

const SCHEMA: &str = "
CREATE TABLE downloads (
    id        INTEGER PRIMARY KEY AUTOINCREMENT,
    url       TEXT    NOT NULL,
    dest      TEXT    NOT NULL UNIQUE,
    total     INTEGER NOT NULL,
    validator TEXT
);
CREATE TABLE segments (
    download_id INTEGER NOT NULL REFERENCES downloads(id) ON DELETE CASCADE,
    idx         INTEGER NOT NULL,
    start_byte  INTEGER NOT NULL,
    end_byte    INTEGER NOT NULL,
    done        INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (download_id, idx)
);
";

/// v1 -> v2: batas koneksi bersamaan yang dipelajari per host (`host:port`).
const HOST_LIMITS: &str = "
CREATE TABLE host_limits (
    host       TEXT    PRIMARY KEY,
    max_conns  INTEGER NOT NULL,
    ceiling    INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
";

fn to_sql_int(value: u64, what: &str) -> Result<i64> {
    i64::try_from(value)
        .map_err(|_| Error::InvalidRequest(format!("{what} {value} does not fit in an SQLite integer")))
}

fn from_sql_int(value: i64, what: &str) -> Result<u64> {
    u64::try_from(value).map_err(|_| Error::Storage(format!("negative {what} in the database: {value}")))
}

impl Store {
    pub fn open(path: &Path) -> Result<Store> {
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        Self::init(conn)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Result<Store> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(mut conn: Connection) -> Result<Store> {
        conn.pragma_update(None, "foreign_keys", true)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;

        let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version > SCHEMA_VERSION {
            return Err(Error::Storage(format!(
                "the database (v{version}) was made by a newer version of OpenDownloader (this one knows v{SCHEMA_VERSION})"
            )));
        }
        if version < SCHEMA_VERSION {
            let tx = conn.transaction()?;
            if version == 0 {
                tx.execute_batch(SCHEMA)?;
            }
            tx.execute_batch(HOST_LIMITS)?;
            tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            tx.commit()?;
        }
        Ok(Store { conn: Mutex::new(conn) })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Connection> {
        // Mutex teracuni berarti ada panic di tengah transaksi; transaksi itu sudah
        // di-rollback saat di-drop, jadi koneksinya tetap konsisten.
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Batas koneksi yang pernah dipelajari untuk `host` (`host:port`): (batas, tingkat yang ditolak).
    /// Catatan yang lebih tua dari `max_age_secs` diabaikan karena kondisi server bisa berubah.
    pub fn host_limit(&self, host: &str, now: i64, max_age_secs: i64) -> Result<Option<(usize, usize)>> {
        let conn = self.lock();
        let row: Option<(i64, i64)> = conn
            .query_row(
                "SELECT max_conns, ceiling FROM host_limits WHERE host = ?1 AND updated_at >= ?2",
                rusqlite::params![host, now.saturating_sub(max_age_secs)],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map(Some)
            .or_else(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                other => Err(other),
            })?;
        row.map(|(limit, ceiling)| {
            Ok((from_sql_int(limit, "connection limit")? as usize, from_sql_int(ceiling, "connection level")? as usize))
        })
        .transpose()
    }

    /// Simpan batas koneksi `host`, sekaligus membuang catatan yang lebih tua dari `max_age_secs`.
    pub fn save_host_limit(&self, host: &str, limit: usize, ceiling: usize, now: i64, max_age_secs: i64) -> Result<()> {
        let (limit, ceiling) = (to_sql_int(limit as u64, "connection limit")?, to_sql_int(ceiling as u64, "connection level")?);
        let conn = self.lock();
        conn.execute("DELETE FROM host_limits WHERE updated_at < ?1", [now.saturating_sub(max_age_secs)])?;
        conn.execute(
            "INSERT INTO host_limits (host, max_conns, ceiling, updated_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(host) DO UPDATE SET max_conns = ?2, ceiling = ?3, updated_at = ?4",
            rusqlite::params![host, limit, ceiling, now],
        )?;
        Ok(())
    }

    /// Buat catatan baru untuk `dest`. Catatan lama untuk `dest` yang sama (beserta
    /// segmennya) diganti.
    pub fn create(
        &self,
        url: &str,
        dest: &str,
        total: u64,
        validator: Option<&str>,
        segments: &[SegmentRange],
    ) -> Result<DownloadRecord> {
        let total_sql = to_sql_int(total, "total size")?;
        let mut rows = Vec::with_capacity(segments.len());
        for s in segments {
            if s.end >= total || s.start > s.end {
                return Err(Error::InvalidRequest(format!(
                    "invalid segment {}: {}-{} of total {total}",
                    s.index, s.start, s.end
                )));
            }
            rows.push((i64::from(s.index), to_sql_int(s.start, "segment start")?, to_sql_int(s.end, "segment end")?));
        }

        let mut conn = self.lock();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM downloads WHERE dest = ?1", [dest])?;
        tx.execute(
            "INSERT INTO downloads (url, dest, total, validator) VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![url, dest, total_sql, validator],
        )?;
        let id = tx.last_insert_rowid();
        {
            let mut insert = tx.prepare(
                "INSERT INTO segments (download_id, idx, start_byte, end_byte) VALUES (?1, ?2, ?3, ?4)",
            )?;
            for (idx, start, end) in &rows {
                insert.execute(rusqlite::params![id, idx, start, end])?;
            }
        }
        tx.commit()?;

        Ok(DownloadRecord {
            id,
            url: url.to_owned(),
            dest: dest.to_owned(),
            total,
            validator: validator.map(str::to_owned),
            segments: segments.iter().map(|&range| SegmentState { range, done: 0 }).collect(),
        })
    }

    /// Catatan untuk `dest` kalau URL-nya sama; `None` kalau tidak ada atau URL berbeda.
    pub fn find_resumable(&self, url: &str, dest: &str) -> Result<Option<DownloadRecord>> {
        use rusqlite::OptionalExtension;

        let conn = self.lock();
        let header = conn
            .query_row(
                "SELECT id, total, validator FROM downloads WHERE dest = ?1 AND url = ?2",
                [dest, url],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, Option<String>>(2)?)),
            )
            .optional()?;
        let Some((id, total, validator)) = header else {
            return Ok(None);
        };
        let total = from_sql_int(total, "total")?;

        let mut stmt = conn.prepare(
            "SELECT idx, start_byte, end_byte, done FROM segments WHERE download_id = ?1 ORDER BY idx",
        )?;
        let raw = stmt
            .query_map([id], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;

        let mut segments = Vec::with_capacity(raw.len());
        for (idx, start, end, done) in raw {
            let range = SegmentRange {
                index: u32::try_from(idx)
                    .map_err(|_| Error::Storage(format!("invalid segment index: {idx}")))?,
                start: from_sql_int(start, "segment start")?,
                end: from_sql_int(end, "segment end")?,
            };
            let done = from_sql_int(done, "segment progress")?;
            if range.start > range.end || range.end >= total || done > range.len() {
                return Err(Error::Storage(format!("segment {idx} is damaged in the database")));
            }
            segments.push(SegmentState { range, done });
        }

        Ok(Some(DownloadRecord { id, url: url.to_owned(), dest: dest.to_owned(), total, validator, segments }))
    }

    /// Simpan `(index_segmen, byte_selesai)`. Nilai tidak pernah turun (checkpoint basi
    /// diabaikan) dan ditolak kalau melebihi panjang segmen atau indeks tidak ada.
    pub fn checkpoint(&self, id: i64, progress: &[(u32, u64)]) -> Result<()> {
        use rusqlite::OptionalExtension;

        let mut conn = self.lock();
        let tx = conn.transaction()?;
        for &(idx, done) in progress {
            let bounds = tx
                .query_row(
                    "SELECT start_byte, end_byte FROM segments WHERE download_id = ?1 AND idx = ?2",
                    rusqlite::params![id, i64::from(idx)],
                    |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
                )
                .optional()?;
            let Some((start, end)) = bounds else {
                return Err(Error::InvalidRequest(format!("segment {idx} does not exist for download {id}")));
            };
            let len = from_sql_int(end, "segment end")?
                .checked_sub(from_sql_int(start, "segment start")?)
                .and_then(|d| d.checked_add(1))
                .ok_or_else(|| Error::Storage(format!("segment {idx} is damaged in the database")))?;
            if done > len {
                return Err(Error::InvalidRequest(format!(
                    "progress {done} exceeds the length of segment {idx} ({len})"
                )));
            }
            tx.execute(
                "UPDATE segments SET done = MAX(done, ?3) WHERE download_id = ?1 AND idx = ?2",
                rusqlite::params![id, i64::from(idx), to_sql_int(done, "progres")?],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn delete(&self, id: i64) -> Result<()> {
        self.lock().execute("DELETE FROM downloads WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Hapus catatan untuk `dest` berapa pun URL-nya. Tidak error kalau tidak ada.
    pub fn delete_by_dest(&self, dest: &str) -> Result<()> {
        self.lock().execute("DELETE FROM downloads WHERE dest = ?1", [dest])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "https://example.com/a.bin";
    const DEST: &str = "/tmp/a.bin";

    fn ranges() -> Vec<SegmentRange> {
        vec![
            SegmentRange { index: 0, start: 0, end: 499 },
            SegmentRange { index: 1, start: 500, end: 999 },
        ]
    }

    fn store() -> Store {
        Store::open_in_memory().unwrap()
    }

    #[test]
    fn create_then_find_returns_the_same_record_with_zero_progress() {
        let s = store();
        let created = s.create(URL, DEST, 1000, Some("\"etag1\""), &ranges()).unwrap();
        let found = s.find_resumable(URL, DEST).unwrap().unwrap();
        assert_eq!(found, created);
        assert_eq!(found.total, 1000);
        assert_eq!(found.validator.as_deref(), Some("\"etag1\""));
        assert_eq!(found.segments.len(), 2);
        assert!(found.segments.iter().all(|s| s.done == 0));
        assert_eq!(found.segments[1].range, ranges()[1]);
    }

    #[test]
    fn missing_validator_roundtrips_as_none() {
        let s = store();
        s.create(URL, DEST, 1000, None, &ranges()).unwrap();
        assert_eq!(s.find_resumable(URL, DEST).unwrap().unwrap().validator, None);
    }

    #[test]
    fn find_returns_none_when_nothing_stored_or_url_differs() {
        let s = store();
        assert!(s.find_resumable(URL, DEST).unwrap().is_none());
        s.create(URL, DEST, 1000, None, &ranges()).unwrap();
        assert!(s.find_resumable("https://example.com/other.bin", DEST).unwrap().is_none());
        assert!(s.find_resumable(URL, "/tmp/other.bin").unwrap().is_none());
    }

    #[test]
    fn checkpoint_updates_progress() {
        let s = store();
        let rec = s.create(URL, DEST, 1000, None, &ranges()).unwrap();
        s.checkpoint(rec.id, &[(0, 120), (1, 500)]).unwrap();
        let found = s.find_resumable(URL, DEST).unwrap().unwrap();
        assert_eq!(found.segments[0].done, 120);
        assert_eq!(found.segments[1].done, 500);
    }

    #[test]
    fn checkpoint_never_moves_progress_backwards() {
        let s = store();
        let rec = s.create(URL, DEST, 1000, None, &ranges()).unwrap();
        s.checkpoint(rec.id, &[(0, 300)]).unwrap();
        s.checkpoint(rec.id, &[(0, 100)]).unwrap();
        assert_eq!(s.find_resumable(URL, DEST).unwrap().unwrap().segments[0].done, 300);
    }

    #[test]
    fn checkpoint_rejects_progress_beyond_segment_length() {
        let s = store();
        let rec = s.create(URL, DEST, 1000, None, &ranges()).unwrap();
        let err = s.checkpoint(rec.id, &[(0, 501)]).unwrap_err();
        assert!(matches!(err, Error::InvalidRequest(_)), "dapat: {err:?}");
        assert_eq!(s.find_resumable(URL, DEST).unwrap().unwrap().segments[0].done, 0);
    }

    #[test]
    fn checkpoint_rejects_unknown_segment_and_is_atomic() {
        let s = store();
        let rec = s.create(URL, DEST, 1000, None, &ranges()).unwrap();
        let err = s.checkpoint(rec.id, &[(0, 50), (7, 1)]).unwrap_err();
        assert!(matches!(err, Error::InvalidRequest(_)), "dapat: {err:?}");
        // segmen 0 tidak boleh ikut berubah ketika batch gagal
        assert_eq!(s.find_resumable(URL, DEST).unwrap().unwrap().segments[0].done, 0);
    }

    #[test]
    fn create_for_same_dest_replaces_the_old_record() {
        let s = store();
        let old = s.create(URL, DEST, 1000, None, &ranges()).unwrap();
        s.checkpoint(old.id, &[(0, 200)]).unwrap();
        let new = s.create("https://example.com/b.bin", DEST, 1000, None, &ranges()).unwrap();
        assert_ne!(old.id, new.id);
        assert!(s.find_resumable(URL, DEST).unwrap().is_none());
        let found = s.find_resumable("https://example.com/b.bin", DEST).unwrap().unwrap();
        assert!(found.segments.iter().all(|s| s.done == 0));
    }

    #[test]
    fn delete_removes_the_record() {
        let s = store();
        let rec = s.create(URL, DEST, 1000, None, &ranges()).unwrap();
        s.delete(rec.id).unwrap();
        assert!(s.find_resumable(URL, DEST).unwrap().is_none());
        // checkpoint ke catatan yang sudah hilang adalah error, bukan diam-diam sukses
        assert!(s.checkpoint(rec.id, &[(0, 1)]).is_err());
    }

    #[test]
    fn delete_by_dest_removes_record_and_segments_and_is_idempotent() {
        let s = store();
        let rec = s.create(URL, DEST, 1000, None, &ranges()).unwrap();
        s.create(URL, "/tmp/other.bin", 1000, None, &ranges()).unwrap();
        s.delete_by_dest(DEST).unwrap();
        s.delete_by_dest(DEST).unwrap();
        assert!(s.find_resumable(URL, DEST).unwrap().is_none());
        assert!(s.checkpoint(rec.id, &[(0, 1)]).is_err());
        assert!(s.find_resumable(URL, "/tmp/other.bin").unwrap().is_some(), "dest lain tidak boleh ikut terhapus");
    }

    #[test]
    fn progress_survives_reopening_the_database_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.db");
        {
            let s = Store::open(&path).unwrap();
            let rec = s.create(URL, DEST, 1000, Some("v"), &ranges()).unwrap();
            s.checkpoint(rec.id, &[(1, 250)]).unwrap();
        }
        let s = Store::open(&path).unwrap();
        let found = s.find_resumable(URL, DEST).unwrap().unwrap();
        assert_eq!(found.segments[1].done, 250);
        assert_eq!(found.validator.as_deref(), Some("v"));
    }

    #[test]
    fn host_limits_roundtrip_expire_and_update() {
        let s = store();
        assert_eq!(s.host_limit("a:443", 1000, 100).unwrap(), None);
        s.save_host_limit("a:443", 4, 8, 1000, 100).unwrap();
        assert_eq!(s.host_limit("a:443", 1050, 100).unwrap(), Some((4, 8)));
        assert_eq!(s.host_limit("b:443", 1050, 100).unwrap(), None, "host lain tidak ikut");
        assert_eq!(s.host_limit("a:443", 1101, 100).unwrap(), None, "catatan basi diabaikan");
        s.save_host_limit("a:443", 5, 6, 1200, 100).unwrap();
        assert_eq!(s.host_limit("a:443", 1200, 100).unwrap(), Some((5, 6)), "disimpan ulang menimpa");
    }

    #[test]
    fn saving_drops_expired_host_limits() {
        let s = store();
        s.save_host_limit("old:80", 2, 4, 100, 50).unwrap();
        s.save_host_limit("new:80", 3, 5, 1000, 50).unwrap();
        assert_eq!(s.host_limit("old:80", 100, 1_000_000).unwrap(), None, "dibuang saat menyimpan yang baru");
    }

    #[test]
    fn a_v1_database_is_migrated_and_keeps_its_downloads() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.db");
        {
            let c = Connection::open(&path).unwrap();
            c.execute_batch(SCHEMA).unwrap();
            c.execute("INSERT INTO downloads (url, dest, total) VALUES ('u', 'd', 10)", []).unwrap();
            c.pragma_update(None, "user_version", 1).unwrap();
        }
        let s = Store::open(&path).unwrap();
        s.save_host_limit("h:1", 2, 3, 10, 100).unwrap();
        assert_eq!(s.host_limit("h:1", 10, 100).unwrap(), Some((2, 3)));
        let version: i64 = s.lock().pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        let kept: i64 = s.lock().query_row("SELECT COUNT(*) FROM downloads", [], |r| r.get(0)).unwrap();
        assert_eq!(kept, 1, "unduhan lama tidak hilang");
    }

    #[test]
    fn database_from_a_newer_schema_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.db");
        {
            let c = Connection::open(&path).unwrap();
            c.pragma_update(None, "user_version", SCHEMA_VERSION + 1).unwrap();
        }
        let err = Store::open(&path).err().expect("harus ditolak");
        assert!(matches!(err, Error::Storage(_)), "dapat: {err:?}");
    }

    #[test]
    fn totals_that_do_not_fit_sqlite_integers_are_rejected() {
        let s = store();
        let err = s.create(URL, DEST, u64::MAX, None, &[]).unwrap_err();
        assert!(matches!(err, Error::InvalidRequest(_)), "dapat: {err:?}");
    }

    #[test]
    fn corrupt_negative_values_in_the_file_surface_as_errors_not_panics() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.db");
        {
            let s = Store::open(&path).unwrap();
            s.create(URL, DEST, 1000, None, &ranges()).unwrap();
        }
        {
            let c = Connection::open(&path).unwrap();
            c.execute("UPDATE segments SET done = -5 WHERE idx = 0", []).unwrap();
        }
        let s = Store::open(&path).unwrap();
        let err = s.find_resumable(URL, DEST).unwrap_err();
        assert!(matches!(err, Error::Storage(_)), "dapat: {err:?}");
    }
}
