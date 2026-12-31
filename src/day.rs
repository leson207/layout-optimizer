//! Calendar days as plain numbers (days since 1970-01-01), in the computer's local time.

pub fn format(d: i32) -> String { let (y, m, d) = civil(d); format!("{y:04}-{m:02}-{d:02}") }

/// `2026-12-31` -> day number. Anything else, and dates that do not exist, give None.
pub fn parse(s: &str) -> Option<i32> {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' || !b.iter().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit()) { return None }
    let d = number(s[..4].parse().ok()?, s[5..7].parse().ok()?, s[8..].parse().ok()?);
    (format(d) == s).then_some(d)
}
/// First date inside a file name such as `keys-2026-12-31.tsv`.
pub fn in_name(s: &str) -> Option<i32> { (0..s.len()).find_map(|i| parse(s.get(i..i + 10)?)) }

/// The 15th of the month that `d` is in.
pub fn mid_month(d: i32) -> i32 { let (y, m, _) = civil(d); number(y, m, 15) }

// Howard Hinnant's algorithms, https://howardhinnant.github.io/date_algorithms.html
fn number(y: i32, m: i32, d: i32) -> i32 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468
}
fn civil(z: i32) -> (i32, i32, i32) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + (m <= 2) as i32, m, doy - (153 * mp + 2) / 5 + 1)
}

pub fn today() -> i32 { of(std::time::SystemTime::now()) }

#[cfg(unix)]
pub fn of(t: std::time::SystemTime) -> i32 {
    let s = t.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()) as libc::time_t;
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&s, &mut tm).is_null() { return (s / 86400) as i32 }
        number(tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday)
    }
}
#[cfg(windows)]
pub fn of(t: std::time::SystemTime) -> i32 {
    #[link(name = "kernel32")]
    extern "system" {
        fn FileTimeToLocalFileTime(utc: *const u64, local: *mut u64) -> i32;
    }
    // FILETIME counts 100 ns steps since 1601
    let secs = t.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (utc, mut local) = ((secs + 11_644_473_600) * 10_000_000, 0u64);
    if unsafe { FileTimeToLocalFileTime(&utc, &mut local) } == 0 { local = utc }
    ((local / 10_000_000) as i64 - 11_644_473_600).div_euclid(86400) as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dates() {
        assert_eq!(parse("1970-01-01"), Some(0));
        assert_eq!(parse("2024-03-01").unwrap() - parse("2024-02-28").unwrap(), 2);
        assert_eq!(parse("2026-02-29"), None);
        assert_eq!(in_name("keys-2026-12-31.tsv").map(format).as_deref(), Some("2026-12-31"));
        assert_eq!(in_name("keys.tsv"), None);
        assert_eq!(format(mid_month(parse("2026-12-31").unwrap())), "2026-12-15");
        for d in -1000..40000 { assert_eq!(parse(&format(d)), Some(d)) }
    }
}
