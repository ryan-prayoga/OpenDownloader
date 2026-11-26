//! Pengukur kecepatan unduh: rata-rata bergerak eksponensial dari sampel jumlah byte.
//! Waktu diberikan pemanggil (bukan dibaca dari jam) sehingga bisa dites deterministik.

use std::time::Duration;

#[derive(Debug, Default)]
pub struct SpeedMeter {
    last: Option<(Duration, u64)>,
    bytes_per_sec: f64,
    /// `true` setelah kecepatan pertama diukur; itu dipakai langsung sebagai nilai awal EMA.
    seeded: bool,
}

impl SpeedMeter {
    /// Konstanta waktu penghalusan. Setelah selang ini, perubahan kecepatan sudah ~63% terserap.
    pub const TIME_CONSTANT: Duration = Duration::from_secs(3);
    /// Sampel yang lebih rapat dari ini digabung ke sampel berikutnya (menghindari lonjakan).
    pub const MIN_INTERVAL: Duration = Duration::from_millis(50);

    pub fn new() -> Self {
        Self::default()
    }

    /// Catat jumlah byte total `downloaded` pada waktu `at` (selang sejak titik acuan apa pun
    /// yang konsisten) dan kembalikan kecepatan terhalus dalam byte/detik.
    ///
    /// Total yang turun (unduhan diulang dari awal) mengatur ulang pengukur ke 0.
    pub fn sample(&mut self, at: Duration, downloaded: u64) -> u64 {
        let Some((last_at, last_bytes)) = self.last else {
            self.last = Some((at, downloaded));
            return 0;
        };

        if downloaded < last_bytes {
            *self = SpeedMeter { last: Some((at, downloaded)), ..SpeedMeter::default() };
            return 0;
        }
        // Jam mundur atau sampel terlalu rapat: titik acuan dibiarkan, byte-nya
        // dihitung pada sampel berikutnya yang cukup jauh.
        let Some(elapsed) = at.checked_sub(last_at).filter(|d| *d >= Self::MIN_INTERVAL) else {
            return self.current();
        };

        let secs = elapsed.as_secs_f64();
        let instant = (downloaded - last_bytes) as f64 / secs;
        if self.seeded {
            let alpha = 1.0 - (-secs / Self::TIME_CONSTANT.as_secs_f64()).exp();
            self.bytes_per_sec += alpha * (instant - self.bytes_per_sec);
        } else {
            self.bytes_per_sec = instant;
            self.seeded = true;
        }
        self.last = Some((at, downloaded));
        self.current()
    }

    fn current(&self) -> u64 {
        self.bytes_per_sec.round() as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(s: f64) -> Duration {
        Duration::from_secs_f64(s)
    }

    fn close(actual: u64, expected: f64, tolerance: f64) -> bool {
        (actual as f64 - expected).abs() <= expected * tolerance
    }

    #[test]
    fn first_sample_reports_zero() {
        assert_eq!(SpeedMeter::new().sample(secs(0.0), 0), 0);
    }

    #[test]
    fn constant_rate_is_reported_exactly_after_the_second_sample() {
        let mut m = SpeedMeter::new();
        m.sample(secs(0.0), 0);
        assert!(close(m.sample(secs(1.0), 1000), 1000.0, 0.001));
        for i in 2..=10u32 {
            let speed = m.sample(secs(f64::from(i)), 1000 * u64::from(i));
            assert!(close(speed, 1000.0, 0.001), "detik {i}: {speed}");
        }
    }

    #[test]
    fn rate_change_is_smoothed_with_the_time_constant() {
        let mut m = SpeedMeter::new();
        m.sample(secs(0.0), 0);
        m.sample(secs(1.0), 1000); // 1000 B/s
        // Naik ke 2000 B/s selama 3 detik (satu konstanta waktu): ~1000 + 1000 * (1 - e^-1) = ~1632.
        let mut total = 1000;
        let mut speed = 0;
        for i in 1..=30 {
            total += 200;
            speed = m.sample(secs(1.0 + f64::from(i) * 0.1), total);
        }
        assert!(close(speed, 1632.0, 0.03), "didapat {speed}");
    }

    #[test]
    fn stalled_download_decays_towards_zero() {
        let mut m = SpeedMeter::new();
        m.sample(secs(0.0), 0);
        m.sample(secs(1.0), 5000);
        let mut speed = 5000;
        for i in 2..=30 {
            speed = m.sample(secs(f64::from(i)), 5000);
        }
        assert!(speed < 10, "kecepatan harus turun mendekati 0, didapat {speed}");
    }

    #[test]
    fn samples_closer_than_min_interval_are_coalesced() {
        let mut m = SpeedMeter::new();
        m.sample(secs(0.0), 0);
        let steady = m.sample(secs(1.0), 1000);
        // Sampel 10 ms kemudian dengan lonjakan 500 byte tidak boleh membuat kecepatan meledak.
        let burst = m.sample(secs(1.01), 1500);
        assert_eq!(burst, steady);
        // Byte-nya tetap terhitung di sampel berikutnya yang cukup jauh.
        let next = m.sample(secs(2.0), 2000);
        assert!(close(next, 1000.0, 0.01), "didapat {next}");
    }

    #[test]
    fn identical_timestamp_does_not_divide_by_zero() {
        let mut m = SpeedMeter::new();
        m.sample(secs(1.0), 0);
        assert_eq!(m.sample(secs(1.0), 100), 0);
    }

    #[test]
    fn decreasing_total_resets_the_meter() {
        let mut m = SpeedMeter::new();
        m.sample(secs(0.0), 0);
        m.sample(secs(1.0), 4000);
        assert_eq!(m.sample(secs(2.0), 0), 0, "total turun = unduhan diulang");
        let after = m.sample(secs(3.0), 500);
        assert!(close(after, 500.0, 0.001), "didapat {after}");
    }

    #[test]
    fn time_going_backwards_is_ignored() {
        let mut m = SpeedMeter::new();
        m.sample(secs(5.0), 0);
        let before = m.sample(secs(6.0), 1000);
        assert_eq!(m.sample(secs(4.0), 2000), before);
    }
}
