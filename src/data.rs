//! Typing statistics: counts of 1, 2 and 3 key sequences. The text itself is never stored.
use std::collections::{BTreeMap, HashMap};
use std::io::{self, Write};
use std::path::Path;

use crate::day;

/// Gaps longer than this are thinking, not typing, and get no time.
pub const MAX_MS: u64 = 700;
const BUCKET: u64 = 10;

/// How often two keys followed each other, and a histogram of the time between the two presses.
#[derive(Default, Clone, PartialEq, Debug)]
pub struct Pair { pub n: f64, pub ms: BTreeMap<u16, f64> }
impl Pair {
    fn time(&mut self, ms: u64) { if ms <= MAX_MS { *self.ms.entry((ms / BUCKET) as u16).or_default() += 1.0 } }
    pub fn timed(&self) -> f64 { self.ms.values().sum() }
    /// Median in ms; a few long pauses do not move it.
    pub fn median(&self) -> Option<f64> {
        let (half, mut seen) = (self.timed() as f64 / 2.0, 0.0);
        for (b, n) in &self.ms {
            if seen + *n as f64 >= half { return Some((*b as f64 + (half - seen) / *n as f64) * BUCKET as f64) }
            seen += *n as f64;
        }
        None
    }
}

#[derive(Default, Clone)]
pub struct Stats {
    pub uni: HashMap<String, f64>,
    pub bi: HashMap<(String, String), Pair>,
    pub tri: HashMap<(String, String, String), f64>,
}

/// Feeds tokens in and remembers only the last two.
#[derive(Default)]
pub struct Chain {
    last: Option<String>,
    before: Option<String>,
}
impl Chain {
    pub fn reset(&mut self) { *self = Chain::default() }
    pub fn push(&mut self, st: &mut Stats, tok: String, gap_ms: Option<u64>) {
        *st.uni.entry(tok.clone()).or_default() += 1.0;
        if let Some(l) = self.last.take() {
            let e = st.bi.entry((l.clone(), tok.clone())).or_default();
            e.n += 1.0;
            if let Some(ms) = gap_ms { e.time(ms) }
            if let Some(b) = self.before.take() {
                *st.tri.entry((b, l.clone(), tok.clone())).or_default() += 1.0;
            }
            self.before = Some(l);
        }
        self.last = Some(tok);
    }
}

impl Stats {
    pub fn total(&self) -> f64 { self.uni.values().sum::<f64>() + 0.0 }

    /// Adds `o`, every count multiplied by `w`.
    pub fn add(&mut self, o: &Stats, w: f64) {
        for (k, v) in &o.uni { *self.uni.entry(k.clone()).or_default() += v * w }
        for (k, v) in &o.bi {
            let e = self.bi.entry(k.clone()).or_default();
            e.n += v.n * w;
            for (b, n) in &v.ms { *e.ms.entry(*b).or_default() += n * w }
        }
        for (k, v) in &o.tri { *self.tri.entry(k.clone()).or_default() += v * w }
    }
    /// Count n-grams of plain text. Leading indentation is skipped because editors insert it.
    pub fn import_text(&mut self, text: &str) {
        let mut ch = Chain::default();
        for line in text.lines() {
            for c in line.trim().chars().chain(['\n']) {
                match crate::keys::from_char(c) {
                    Some(t) => ch.push(self, t, None),
                    None => ch.reset(),
                }
            }
        }
    }
}

/// Days older than this are joined into months, to keep the file small.
const KEEP_DAYS: i32 = 60;

/// A recording: statistics per day.
#[derive(Default, Clone)]
pub struct Log { pub days: BTreeMap<i32, Stats> }

impl Log {
    pub fn day(&mut self, d: i32) -> &mut Stats { self.days.entry(d).or_default() }
    pub fn total(&self) -> f64 { self.days.values().map(|s| s.total()).sum::<f64>() + 0.0 }

    /// Reads a recording. The second value is the day given to data from versions before 0.3,
    /// which stored none: the date in the file name, else the day the file was last written.
    pub fn load(path: &Path) -> io::Result<(Log, Option<i32>)> {
        let text = std::fs::read_to_string(path)?;
        let undated = match day::in_name(&path.file_name().unwrap_or_default().to_string_lossy()) {
            Some(d) => d,
            None => day::of(std::fs::metadata(path)?.modified()?),
        };
        let mut log = Log::default();
        let (mut now, mut dated, mut used) = (undated, false, None);
        for (i, line) in text.lines().enumerate() {
            if i == 0 && line.starts_with("#kbopt") { continue }
            let f: Vec<&str> = line.split('\t').collect();
            let bad = || io::Error::new(io::ErrorKind::InvalidData, format!("{}:{}: bad line", path.display(), i + 1));
            let n = |s: &str| s.parse::<f64>().ok().filter(|x| x.is_finite() && *x >= 0.0).ok_or_else(bad);
            if let ["day", d] = f.as_slice() { now = day::parse(d).ok_or_else(bad)?; dated = true; continue }
            if !dated { used = Some(undated) }
            let st = log.days.entry(now).or_default();
            match f.as_slice() {
                ["1", a, c] => *st.uni.entry(a.to_string()).or_default() += n(c)?,
                // files from version 0.1 have averages here; the counts are still good
                ["2", a, b, c, _, _] => st.bi.entry((a.to_string(), b.to_string())).or_default().n += n(c)?,
                ["2", a, b, c, h] => {
                    let e = st.bi.entry((a.to_string(), b.to_string())).or_default();
                    e.n += n(c)?;
                    for x in h.split(' ').filter(|x| !x.is_empty()) {
                        let (k, v) = x.split_once(':').ok_or_else(bad)?;
                        *e.ms.entry(k.parse().map_err(|_| bad())?).or_default() += n(v)?;
                    }
                }
                ["3", a, b, c, k] => *st.tri.entry((a.to_string(), b.to_string(), c.to_string())).or_default() += n(k)?,
                _ => return Err(bad()),
            }
        }
        Ok((log, used))
    }

    pub fn merge(&mut self, o: &Log) { for (d, s) in &o.days { self.day(*d).add(s, 1.0) } }

    /// Joins old days into the 15th of their month.
    pub fn compact(&mut self) {
        let Some(last) = self.days.keys().next_back().copied() else { return };
        for d in self.days.keys().copied().filter(|d| last - d > KEEP_DAYS && *d != day::mid_month(*d)).collect::<Vec<_>>() {
            let s = self.days.remove(&d).unwrap();
            self.day(day::mid_month(d)).add(&s, 1.0);
        }
    }

    /// One set of counts in which a day loses half its weight every `half_life` days before the
    /// newest one (0 = all days equal). Days before `since` are left out.
    pub fn weighted(&self, half_life: f64, since: Option<i32>) -> Stats {
        let mut st = Stats::default();
        for (d, s) in self.days.range(since.unwrap_or(i32::MIN)..) { st.add(s, self.weight(*d, half_life)) }
        st
    }
    pub fn weight(&self, d: i32, half_life: f64) -> f64 {
        let last = self.days.keys().next_back().copied().unwrap_or(d);
        if half_life > 0.0 { 0.5f64.powf((last - d) as f64 / half_life) } else { 1.0 }
    }

    /// Drop rare sequences: a password typed once or twice only leaves rare ones.
    pub fn scrub(&mut self, min: f64) -> (usize, usize) {
        let all = self.weighted(0.0, None);
        for s in self.days.values_mut() {
            s.bi.retain(|k, _| all.bi[k].n >= min);
            s.tri.retain(|k, _| all.tri[k] >= min);
        }
        (all.bi.values().filter(|p| p.n < min).count(), all.tri.values().filter(|n| **n < min).count())
    }

    /// Written atomically, owner-only on Unix. Sorted, so within a day nothing shows when a key was typed.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let mut out = String::from("#kbopt v3\n");
        for (d, s) in &self.days {
            out += &format!("day\t{}\n", day::format(*d));
            let mut u: Vec<_> = s.uni.iter().collect(); u.sort_by(|a, b| a.0.cmp(b.0));
            for (a, c) in u { out += &format!("1\t{a}\t{c}\n") }
            let mut b: Vec<_> = s.bi.iter().collect(); b.sort_by(|a, b| a.0.cmp(b.0));
            for ((x, y), p) in b {
                let h: Vec<String> = p.ms.iter().map(|(k, v)| format!("{k}:{v}")).collect();
                out += &format!("2\t{x}\t{y}\t{}\t{}\n", p.n, h.join(" "));
            }
            let mut t: Vec<_> = s.tri.iter().collect(); t.sort_by(|a, b| a.0.cmp(b.0));
            for ((x, y, z), c) in t { out += &format!("3\t{x}\t{y}\t{z}\t{c}\n") }
        }
        let tmp = path.with_extension("tmp");
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
        let mut f = o.open(&tmp)?;
        f.write_all(out.as_bytes())?;
        f.sync_all()?;
        drop(f);
        give_back(&tmp);
        std::fs::rename(tmp, path)
    }
}

/// Under sudo a file should still belong to the person who ran it.
pub fn give_back(_p: &Path) {
    #[cfg(unix)]
    if let (Some(u), Some(g)) = (id("SUDO_UID"), id("SUDO_GID")) { let _ = std::os::unix::fs::chown(_p, Some(u), Some(g)); }
}
#[cfg(unix)]
fn id(name: &str) -> Option<u32> { std::env::var(name).ok()?.parse().ok() }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip() {
        let mut s = Stats::default();
        s.import_text("Hi there!\n  a\tb -> c # d");
        assert_eq!(s.bi[&("S-h".into(), "i".into())].n, 1.0);
        s.bi.get_mut(&("S-h".into(), "i".into())).unwrap().time(123);
        assert_eq!(s.bi[&("S-h".into(), "i".into())].median(), Some(125.0));
        let d = day::parse("2026-12-31").unwrap();
        let mut log = Log::default();
        *log.day(d) = s.clone();
        *log.day(d - 1) = s.clone();
        let p = std::env::temp_dir().join(format!("kbopt-{}.tsv", std::process::id()));
        log.save(&p).unwrap();
        let (r, undated) = Log::load(&p).unwrap();
        std::fs::remove_file(&p).unwrap();
        assert_eq!(undated, None);
        assert_eq!(r.days.len(), 2);
        assert_eq!((&s.uni, &s.bi, &s.tri), (&r.days[&d].uni, &r.days[&d].bi, &r.days[&d].tri));
    }
    fn one(tok: &str, n: f64) -> Stats { let mut s = Stats::default(); s.uni.insert(tok.into(), n); s }
    #[test]
    fn older_days_count_less() {
        let mut l = Log::default();
        *l.day(1000) = one("a", 8.0);
        *l.day(910) = one("a", 8.0);
        *l.day(820) = one("b", 8.0);
        let w = l.weighted(90.0, None);
        assert_eq!((w.uni["a"], w.uni["b"]), (12.0, 2.0));
        assert_eq!(l.weighted(0.0, None).total(), 24.0);
        assert_eq!(l.weighted(0.0, Some(910)).total(), 16.0);
        l.compact();
        l.compact();
        assert_eq!((l.days.len(), l.total()), (3, 24.0));
        assert!(l.days.contains_key(&1000) && l.days.contains_key(&day::mid_month(910)));
    }
    #[test]
    fn files_without_days_get_the_date_in_their_name() {
        let p = std::env::temp_dir().join(format!("kbopt-{}-2026-12-31.tsv", std::process::id()));
        std::fs::write(&p, "#kbopt v2\n1\ta\t5\n2\ta\tb\t3\t12:3\n").unwrap();
        let (l, undated) = Log::load(&p).unwrap();
        std::fs::remove_file(&p).unwrap();
        assert_eq!(undated.map(day::format).as_deref(), Some("2026-12-31"));
        assert_eq!(l.total(), 5.0);
        assert_eq!(l.days.len(), 1);
    }
}
