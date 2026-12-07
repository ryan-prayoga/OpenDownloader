//! Batas koneksi bersamaan per host yang dipelajari sendiri dari balasan HTTP 429.
//!
//! Sebagian host (mis. gofile) menolak klien yang membuka terlalu banyak koneksi sekaligus dan
//! tidak memberi tahu batasnya. Cara kerjanya, mirip AIMD pada TCP:
//!
//! - **Kontak pertama (slow start):** mulai dari `SLOW_START_INITIAL` koneksi, naik satu tiap
//!   `SLOW_START_STEP` selama tidak ada 429, sampai jumlah segmen yang direncanakan. Kenaikan yang
//!   ditolak memberi batas persisnya: kembali ke nilai sebelum kenaikan.
//! - **429 di luar kenaikan:** batas dipotong separuh. Satu gelombang 429 (beberapa balasan dalam
//!   `COOLDOWN`) hanya memotong sekali.
//! - **Sesudah itu:** batas dicoba naik satu tiap `PROBE_AFTER`, tidak sampai ke angka yang pernah
//!   ditolak.
//! - **Ingatan:** hasilnya disimpan di database (`Store::host_limit`) selama `LIMIT_MAX_AGE`, jadi
//!   unduhan berikutnya, juga sesudah aplikasi dibuka ulang, langsung mulai dari batas yang diketahui.
//!
//! Host yang tidak pernah membalas 429 hanya kehilangan beberapa detik awal untuk naik ke jumlah
//! segmen penuh.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tokio::sync::Notify;

use crate::storage::Store;

/// Beberapa 429 yang datang berdekatan berasal dari satu gelombang permintaan yang sama.
pub(crate) const COOLDOWN: Duration = Duration::from_secs(2);
/// Jumlah koneksi awal di kontak pertama.
pub(crate) const SLOW_START_INITIAL: usize = 4;
/// Jeda tiap kenaikan saat batas host belum diketahui.
pub(crate) const SLOW_START_STEP: Duration = Duration::from_secs(3);
/// Jeda tiap kenaikan saat batas host sudah pernah dipelajari.
pub(crate) const PROBE_AFTER: Duration = Duration::from_secs(20);
/// Batas yang tersimpan lebih tua dari ini diabaikan: kondisi server bisa berubah.
pub(crate) const LIMIT_MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);
/// Batas atas waktu tunggu dari `Retry-After`, supaya header aneh tidak membekukan unduhan.
pub(crate) const MAX_RETRY_AFTER: Duration = Duration::from_secs(60);

/// `Retry-After` dalam detik. Format tanggal HTTP diabaikan (jarang dipakai untuk 429).
pub(crate) fn parse_retry_after(value: &str) -> Option<Duration> {
    let seconds: u64 = value.trim().parse().ok()?;
    Some(Duration::from_secs(seconds).min(MAX_RETRY_AFTER))
}

/// Keadaan batas. Murni (waktu dikirim dari luar) supaya bisa dites tanpa menunggu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Limit {
    /// Segmen yang direncanakan; batas tidak pernah melebihi ini.
    planned: usize,
    limit: usize,
    /// Batas pada tingkat ini atau di atasnya pernah ditolak server.
    ceiling: usize,
    active: usize,
    last_cut: Option<Instant>,
    /// Waktu kenaikan terakhir; `None` kalau perubahan terakhir adalah pemotongan (atau belum ada).
    last_probe: Option<Instant>,
    /// Acuan hitung mundur `probe_after`.
    since: Instant,
    probe_after: Duration,
}

impl Limit {
    pub(crate) fn new(planned: usize, learned: Option<(usize, usize)>, now: Instant) -> Self {
        let planned = planned.max(1);
        let (limit, ceiling, probe_after) = match learned {
            Some((limit, ceiling)) => (limit.clamp(1, planned), ceiling, PROBE_AFTER),
            None => (SLOW_START_INITIAL.min(planned), usize::MAX, SLOW_START_STEP),
        };
        Limit { planned, limit, ceiling, active: 0, last_cut: None, last_probe: None, since: now, probe_after }
    }

    #[cfg(test)]
    pub(crate) fn limit(&self) -> usize {
        self.limit
    }

    /// Nilai yang layak diingat untuk unduhan berikutnya: (batas, tingkat yang pernah gagal).
    pub(crate) fn learned(&self) -> (usize, usize) {
        (self.limit, self.ceiling)
    }

    /// Ambil satu slot kalau masih ada.
    pub(crate) fn try_acquire(&mut self, now: Instant) -> bool {
        self.maybe_probe(now);
        if self.active < self.limit {
            self.active += 1;
            true
        } else {
            false
        }
    }

    pub(crate) fn release(&mut self, now: Instant) {
        self.active = self.active.saturating_sub(1);
        self.maybe_probe(now);
    }

    /// Server membalas 429. `true` = batas diturunkan (atau baru saja diturunkan oleh gelombang
    /// yang sama), jadi segmen boleh antre lagi tanpa dihitung gagal. `false` = sudah satu koneksi
    /// dan masih ditolak: itu pembatasan laju biasa, bukan batas koneksi.
    pub(crate) fn throttled(&mut self, now: Instant) -> bool {
        if self.last_cut.is_some_and(|cut| now.saturating_duration_since(cut) < COOLDOWN) {
            return true;
        }
        if self.limit <= 1 {
            return false;
        }
        self.ceiling = self.ceiling.min(self.limit);
        self.limit = if self.last_probe.is_some() { self.limit - 1 } else { (self.limit / 2).max(1) };
        self.last_cut = Some(now);
        self.last_probe = None;
        self.since = now;
        true
    }

    #[cfg(test)]
    pub(crate) fn set_probe_after(&mut self, probe_after: Duration) {
        self.probe_after = probe_after;
    }

    /// Berapa lama lagi sampai batas boleh dicoba naik; `None` kalau tidak akan naik lagi.
    pub(crate) fn next_probe_in(&self, now: Instant) -> Option<Duration> {
        (self.limit < self.planned && self.limit + 1 < self.ceiling)
            .then(|| self.probe_after.saturating_sub(now.saturating_duration_since(self.since)))
    }

    fn maybe_probe(&mut self, now: Instant) {
        if self.limit < self.planned
            && self.limit + 1 < self.ceiling
            && now.saturating_duration_since(self.since) >= self.probe_after
        {
            self.limit += 1;
            self.last_probe = Some(now);
            self.since = now;
        }
    }
}

/// `host:port` dari URL; kunci ingatan batas.
fn host_key(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    Some(format!("{}:{}", parsed.host_str()?.to_ascii_lowercase(), parsed.port_or_known_default()?))
}

fn unix_now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// Pintu koneksi satu unduhan: segmen mengambil slot sebelum membuka koneksi.
pub(crate) struct ConnectionGate {
    state: Mutex<Limit>,
    notify: Notify,
    key: Option<String>,
    store: Option<Arc<Store>>,
    last_saved: Mutex<Option<(usize, usize)>>,
}

/// Slot yang sedang dipakai; dikembalikan saat dilepas.
pub(crate) struct Slot(Arc<ConnectionGate>);

impl Drop for Slot {
    fn drop(&mut self) {
        let mut state = self.0.state.lock().unwrap();
        state.release(Instant::now());
        self.0.remember(&state);
        drop(state);
        self.0.notify.notify_waiters();
    }
}

impl ConnectionGate {
    /// Buka pintu untuk `url`, mulai dari batas yang tersimpan untuk host-nya kalau ada.
    pub(crate) async fn open(url: &str, planned: usize, store: Arc<Store>) -> Arc<Self> {
        let key = host_key(url);
        let learned = match key.clone() {
            Some(key) => {
                let store = Arc::clone(&store);
                let max_age = LIMIT_MAX_AGE.as_secs() as i64;
                tokio::task::spawn_blocking(move || store.host_limit(&key, unix_now(), max_age))
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .flatten()
            }
            None => None,
        };
        Arc::new(Self::with(key, planned, learned, Some(store)))
    }

    fn with(key: Option<String>, planned: usize, learned: Option<(usize, usize)>, store: Option<Arc<Store>>) -> Self {
        ConnectionGate {
            state: Mutex::new(Limit::new(planned, learned, Instant::now())),
            notify: Notify::new(),
            key,
            store,
            last_saved: Mutex::new(learned),
        }
    }

    pub(crate) async fn acquire(self: &Arc<Self>) -> Slot {
        loop {
            // Didaftarkan sebelum memeriksa slot supaya pelepasan di antaranya tidak terlewat.
            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let wait = {
                let mut state = self.state.lock().unwrap();
                let now = Instant::now();
                if state.try_acquire(now) {
                    return Slot(Arc::clone(self));
                }
                state.next_probe_in(now)
            };
            // Pada unduhan besar tidak ada segmen yang selesai (melepas slot) selama berjam-jam,
            // jadi kenaikan batas harus membangunkan penunggu sendiri.
            match wait {
                Some(wait) => {
                    let _ = tokio::time::timeout(wait.max(Duration::from_millis(10)), notified).await;
                }
                None => notified.await,
            }
        }
    }

    /// Dipanggil saat server membalas 429 pada sebuah segmen. Lihat `Limit::throttled`.
    pub(crate) fn throttled(&self) -> bool {
        let mut state = self.state.lock().unwrap();
        let handled = state.throttled(Instant::now());
        self.remember(&state);
        handled
    }

    /// Simpan ke database hanya kalau ada yang dipelajari (tingkat gagal diketahui) dan berubah.
    fn remember(&self, state: &Limit) {
        let (Some(key), Some(store)) = (&self.key, &self.store) else { return };
        let current = state.learned();
        if current.1 == usize::MAX {
            return;
        }
        let mut saved = self.last_saved.lock().unwrap();
        if *saved == Some(current) {
            return;
        }
        // Gagal menyimpan bukan alasan menggagalkan unduhan; batas tetap berlaku di proses ini.
        let _ = store.save_host_limit(key, current.0, current.1, unix_now(), LIMIT_MAX_AGE.as_secs() as i64);
        *saved = Some(current);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t0() -> Instant {
        Instant::now()
    }

    fn after(base: Instant, secs: u64) -> Instant {
        base + Duration::from_secs(secs)
    }

    /// Batas yang sudah dikenal penuh (bukan kontak pertama): tanpa slow start.
    fn established(planned: usize, now: Instant) -> Limit {
        Limit::new(planned, Some((planned, usize::MAX)), now)
    }

    #[test]
    fn starts_at_the_planned_segment_count_when_it_is_small_and_blocks_beyond_it() {
        let now = t0();
        let mut l = Limit::new(3, None, now);
        assert!(l.try_acquire(now) && l.try_acquire(now) && l.try_acquire(now));
        assert!(!l.try_acquire(now));
        l.release(now);
        assert!(l.try_acquire(now));
    }

    #[test]
    fn first_contact_starts_with_four_connections_not_the_full_plan() {
        assert_eq!(Limit::new(8, None, t0()).limit(), SLOW_START_INITIAL);
        assert_eq!(Limit::new(2, None, t0()).limit(), 2);
    }

    #[test]
    fn slow_start_climbs_one_step_per_interval_up_to_the_plan_when_nothing_throttles() {
        let now = t0();
        let mut l = Limit::new(8, None, now);
        let mut seen = vec![l.limit()];
        let mut at = now;
        for _ in 0..8 {
            at += SLOW_START_STEP;
            l.try_acquire(at);
            l.release(at);
            seen.push(l.limit());
        }
        assert_eq!(seen, vec![4, 5, 6, 7, 8, 8, 8, 8, 8]);
    }

    #[test]
    fn slow_start_finds_the_exact_limit_when_a_step_is_refused() {
        // Server melayani 6: langkah ke 7 ditolak, jadi batasnya persis 6.
        let now = t0();
        let mut l = Limit::new(8, None, now);
        let mut at = now;
        for _ in 0..3 {
            at += SLOW_START_STEP;
            l.try_acquire(at); // naik ke 5, 6, 7
        }
        assert_eq!(l.limit(), 7);
        assert!(l.throttled(at + Duration::from_millis(100)));
        assert_eq!(l.limit(), 6);
        assert_eq!(l.learned(), (6, 7));
        for _ in 0..10 {
            at += SLOW_START_STEP;
            l.try_acquire(at);
            l.release(at);
        }
        assert_eq!(l.limit(), 6, "7 sudah diketahui gagal: tidak dicoba lagi");
    }

    #[test]
    fn a_refusal_of_the_initial_burst_halves_and_then_probes_back_up_quickly() {
        let now = t0();
        let mut l = Limit::new(8, None, now);
        l.try_acquire(now);
        assert!(l.throttled(now)); // 4 -> 2, 4 gagal
        assert_eq!(l.limit(), 2);
        l.try_acquire(now + SLOW_START_STEP);
        assert_eq!(l.limit(), 3, "kontak pertama: probe naik tiap beberapa detik, bukan tiap 20 detik");
        l.try_acquire(now + SLOW_START_STEP * 3);
        assert_eq!(l.limit(), 3, "4 sudah diketahui gagal");
    }

    #[test]
    fn a_throttle_halves_an_established_limit() {
        let now = t0();
        let mut l = established(8, now);
        assert!(l.throttled(now));
        assert_eq!(l.limit(), 4);
    }

    #[test]
    fn one_wave_of_429s_cuts_only_once() {
        let now = t0();
        let mut l = established(8, now);
        assert!(l.throttled(now));
        for ms in [10, 200, 1500] {
            assert!(l.throttled(now + Duration::from_millis(ms)), "gelombang yang sama");
        }
        assert_eq!(l.limit(), 4);
    }

    #[test]
    fn later_throttles_cut_again_down_to_one_and_then_report_a_plain_rate_limit() {
        let now = t0();
        let mut l = established(8, now);
        assert!(l.throttled(now));
        assert!(l.throttled(after(now, 4)));
        assert!(l.throttled(after(now, 8)));
        assert_eq!(l.limit(), 1);
        assert!(!l.throttled(after(now, 12)), "satu koneksi masih ditolak: bukan batas koneksi");
        assert_eq!(l.limit(), 1);
    }

    #[test]
    fn a_learned_limit_probes_slowly_and_never_back_to_a_level_that_failed() {
        let now = t0();
        let mut l = established(8, now);
        assert!(l.throttled(now)); // 8 -> 4, 8 gagal
        let mut at = now;
        let mut seen = vec![l.limit()];
        for _ in 0..10 {
            at += PROBE_AFTER;
            l.try_acquire(at);
            l.release(at);
            seen.push(l.limit());
        }
        assert_eq!(seen[1], 5);
        assert_eq!(*seen.iter().max().unwrap(), 7, "tidak boleh kembali ke 8 yang pernah ditolak: {seen:?}");
    }

    #[test]
    fn a_failed_probe_steps_back_by_one_and_lowers_the_ceiling() {
        let now = t0();
        let mut l = established(8, now);
        assert!(l.throttled(now)); // 4
        let probe = after(now, PROBE_AFTER.as_secs());
        l.try_acquire(probe); // naik ke 5
        assert_eq!(l.limit(), 5);
        assert!(l.throttled(after(probe, 1)));
        assert_eq!(l.limit(), 4, "kembali ke nilai sebelum kenaikan");
        let mut at = probe;
        for _ in 0..5 {
            at += PROBE_AFTER;
            l.try_acquire(at);
            l.release(at);
        }
        assert_eq!(l.limit(), 4);
    }

    #[test]
    fn a_host_that_never_throttles_learns_nothing_to_remember() {
        let now = t0();
        let mut l = Limit::new(8, None, now);
        for s in 0..100 {
            let at = after(now, s);
            l.try_acquire(at);
            l.release(at);
        }
        assert_eq!(l.limit(), 8);
        assert_eq!(l.learned().1, usize::MAX);
    }

    #[test]
    fn a_learned_limit_seeds_the_next_download_and_is_clamped_to_its_plan() {
        let now = t0();
        assert_eq!(Limit::new(8, Some((4, 8)), now).limit(), 4);
        assert_eq!(Limit::new(2, Some((4, 8)), now).limit(), 2);
        assert_eq!(Limit::new(8, Some((0, 8)), now).limit(), 1);
    }

    #[test]
    fn retry_after_accepts_seconds_caps_huge_values_and_ignores_everything_else() {
        assert_eq!(parse_retry_after("5"), Some(Duration::from_secs(5)));
        assert_eq!(parse_retry_after(" 0 "), Some(Duration::ZERO));
        assert_eq!(parse_retry_after("86400"), Some(MAX_RETRY_AFTER));
        assert_eq!(parse_retry_after("Wed, 21 Oct 2026 07:28:00 GMT"), None);
        assert_eq!(parse_retry_after("-3"), None);
        assert_eq!(parse_retry_after(""), None);
    }

    #[test]
    fn host_key_includes_the_port_and_lowercases_the_host() {
        assert_eq!(host_key("https://Store10.GoFile.io/download/x").as_deref(), Some("store10.gofile.io:443"));
        assert_eq!(host_key("http://127.0.0.1:8080/a").as_deref(), Some("127.0.0.1:8080"));
        assert_eq!(host_key("bukan url"), None);
    }

    #[tokio::test]
    async fn the_gate_waits_for_a_free_slot() {
        let gate = Arc::new(ConnectionGate::with(None, 2, Some((2, usize::MAX)), None));
        let first = gate.acquire().await;
        let second = gate.acquire().await;
        let waiting = tokio::spawn({
            let gate = Arc::clone(&gate);
            async move { gate.acquire().await }
        });
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert!(!waiting.is_finished(), "dua slot terpakai, yang ketiga harus menunggu");
        drop(first);
        let third = waiting.await.unwrap();
        drop((second, third));
    }

    #[tokio::test]
    async fn a_waiting_segment_is_woken_by_the_ramp_even_when_no_slot_is_ever_released() {
        // Unduhan besar: semua segmen yang jalan bertahan berjam-jam, tidak ada slot yang dilepas.
        let gate = Arc::new(ConnectionGate::with(None, 6, None, None));
        gate.state.lock().unwrap().set_probe_after(Duration::from_millis(60));
        let mut held = Vec::new();
        for _ in 0..SLOW_START_INITIAL {
            held.push(gate.acquire().await);
        }
        let started = Instant::now();
        let extra = tokio::time::timeout(Duration::from_secs(2), gate.acquire()).await;
        assert!(extra.is_ok(), "segmen kelima harus mendapat slot lewat kenaikan batas");
        assert!(started.elapsed() < Duration::from_secs(1));
        drop(held);
    }

    #[test]
    fn next_probe_in_reports_when_the_ramp_can_next_raise_the_limit() {
        let now = t0();
        let mut l = Limit::new(8, None, now);
        assert_eq!(l.next_probe_in(now), Some(SLOW_START_STEP));
        assert_eq!(l.next_probe_in(now + Duration::from_secs(1)), Some(SLOW_START_STEP - Duration::from_secs(1)));
        assert_eq!(l.next_probe_in(now + SLOW_START_STEP * 2), Some(Duration::ZERO));
        // Sudah penuh, atau tinggal selangkah di bawah tingkat yang gagal: tidak ada yang ditunggu.
        assert_eq!(Limit::new(4, None, now).next_probe_in(now), None);
        l.try_acquire(now);
        l.throttled(now); // 4 -> 2, 4 gagal
        l.try_acquire(now + SLOW_START_STEP);
        assert_eq!(l.limit(), 3);
        assert_eq!(l.next_probe_in(now + SLOW_START_STEP), None);
    }

    #[tokio::test]
    async fn what_a_gate_learns_is_saved_and_seeds_the_next_one_across_reopened_stores() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.db");
        let url = "http://limiter-test.invalid:8080/file.bin";
        {
            let store = Arc::new(Store::open(&path).unwrap());
            let gate = ConnectionGate::open(url, 8, Arc::clone(&store)).await;
            let slot = gate.acquire().await;
            assert!(gate.throttled()); // 4 -> 2, tingkat 4 ditolak
            drop(slot);
            assert_eq!(store.host_limit("limiter-test.invalid:8080", unix_now(), 60).unwrap(), Some((2, 4)));
        }
        // Proses baru: database dibuka ulang, batas langsung dipakai tanpa belajar lagi.
        let store = Arc::new(Store::open(&path).unwrap());
        let next = ConnectionGate::open(url, 8, Arc::clone(&store)).await;
        assert_eq!(next.state.lock().unwrap().limit(), 2);
        // Host lain tidak terpengaruh.
        let other = ConnectionGate::open("http://another-host.invalid:8080/x", 8, store).await;
        assert_eq!(other.state.lock().unwrap().limit(), SLOW_START_INITIAL);
    }
}
