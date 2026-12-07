//! Perencanaan segmen: fungsi murni yang membagi ukuran file menjadi rentang byte.

/// Satu segmen unduhan. `end` inklusif, sama seperti header `Range: bytes=start-end`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SegmentRange {
    pub index: u32,
    pub start: u64,
    pub end: u64,
}

impl SegmentRange {
    /// Jumlah byte, selalu >= 1: `end` inklusif, jadi segmen tidak bisa kosong.
    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> u64 {
        self.end - self.start + 1
    }
}

/// Bagi `total` byte menjadi paling banyak `max_segments` segmen yang masing-masing
/// minimal `min_segment_size` byte (kecuali file lebih kecil dari itu).
///
/// Segmen berurutan, tidak tumpang tindih, menutup `0..total` persis, dan selisih
/// panjang antar segmen paling besar 1 byte. `total == 0` menghasilkan daftar kosong.
pub fn plan_segments(total: u64, max_segments: u32, min_segment_size: u64) -> Vec<SegmentRange> {
    if total == 0 {
        return Vec::new();
    }
    let min = min_segment_size.max(1);
    let max = u64::from(max_segments.max(1));
    let count = (total / min).clamp(1, max);
    let base = total / count;
    let remainder = total % count;

    let mut start = 0u64;
    (0..count)
        .map(|i| {
            let len = base + u64::from(i < remainder);
            let segment = SegmentRange {
                index: i as u32, // count <= max_segments (u32)
                start,
                end: start + len - 1,
            };
            start += len;
            segment
        })
        .collect()
}

/// Koneksi paralel maksimum yang diterima host tertentu. `None` = tidak ada batas khusus.
///
/// Gofile membalas 429 begitu lebih dari beberapa koneksi aktif per klien: diukur 4 koneksi
/// bersamaan lolos semua, 8 koneksi bersamaan menghasilkan 429 pada 3 dari 8.
pub fn host_connection_cap(url: &str) -> Option<usize> {
    let host = url::Url::parse(url).ok()?.host_str()?.to_ascii_lowercase();
    (host == "gofile.io" || host.ends_with(".gofile.io")).then_some(GOFILE_CONNECTIONS)
}

const GOFILE_CONNECTIONS: usize = 4;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gofile_hosts_are_capped_and_others_are_not() {
        assert_eq!(host_connection_cap("https://store10.gofile.io/download/web/x/a.7z"), Some(4));
        assert_eq!(host_connection_cap("https://GOFILE.io/d/x"), Some(4));
        assert_eq!(host_connection_cap("https://gofile.io.evil.test/a"), None);
        assert_eq!(host_connection_cap("https://example.com/a.bin"), None);
        assert_eq!(host_connection_cap("bukan url"), None);
    }

    const MIB: u64 = 1024 * 1024;

    fn assert_exact_cover(total: u64, segs: &[SegmentRange]) {
        assert!(!segs.is_empty());
        assert_eq!(segs[0].start, 0);
        assert_eq!(segs.last().unwrap().end, total - 1);
        for (i, s) in segs.iter().enumerate() {
            assert_eq!(s.index as usize, i);
            assert!(s.start <= s.end, "segmen kosong: {s:?}");
            if i > 0 {
                assert_eq!(s.start, segs[i - 1].end + 1, "celah/tumpang tindih di {i}");
            }
        }
        let min = segs.iter().map(SegmentRange::len).min().unwrap();
        let max = segs.iter().map(SegmentRange::len).max().unwrap();
        assert!(max - min <= 1, "segmen tidak seimbang: {min}..{max}");
    }

    #[test]
    fn empty_file_has_no_segments() {
        assert!(plan_segments(0, 8, MIB).is_empty());
    }

    #[test]
    fn file_smaller_than_min_size_is_one_segment() {
        let segs = plan_segments(10, 8, MIB);
        assert_eq!(segs, vec![SegmentRange { index: 0, start: 0, end: 9 }]);
    }

    #[test]
    fn large_file_is_split_into_max_segments() {
        let segs = plan_segments(100 * MIB, 8, MIB);
        assert_eq!(segs.len(), 8);
        assert_exact_cover(100 * MIB, &segs);
    }

    #[test]
    fn segment_count_is_limited_by_min_segment_size() {
        // 3.5 MiB dengan minimum 1 MiB per segmen hanya cukup untuk 3 segmen.
        let total = 3 * MIB + MIB / 2;
        let segs = plan_segments(total, 32, MIB);
        assert_eq!(segs.len(), 3);
        assert_exact_cover(total, &segs);
    }

    #[test]
    fn zero_max_segments_is_treated_as_one() {
        assert_eq!(plan_segments(50 * MIB, 0, MIB).len(), 1);
    }

    #[test]
    fn zero_min_segment_size_does_not_divide_by_zero() {
        let segs = plan_segments(5, 3, 0);
        assert_eq!(segs.len(), 3);
        assert_exact_cover(5, &segs);
    }

    #[test]
    fn covers_exactly_for_many_sizes() {
        for total in [1, 2, 3, 7, 1023, 1024, 1025, 7 * MIB + 13, 10 * MIB - 1] {
            for max in [1, 2, 3, 5, 8, 32] {
                let segs = plan_segments(total, max, 1);
                assert!(segs.len() <= max as usize);
                assert_exact_cover(total, &segs);
            }
        }
    }

    #[test]
    fn huge_totals_do_not_overflow() {
        let segs = plan_segments(u64::MAX, 32, MIB);
        assert_eq!(segs.len(), 32);
        assert_exact_cover(u64::MAX, &segs);
    }
}
