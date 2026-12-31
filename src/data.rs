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

    /// Reads a recording, with the newest keys that a running recorder keeps beside it. The second
    /// value is the day given to data from versions before 0.3, which stored none: the date in the
    /// file name, else the day the file was last written.
    pub fn load(path: &Path) -> io::Result<(Log, Option<i32>)> {
        let mut log = Log::default();
        let newest = std::fs::read_to_string(part(path)).ok();
        let mut used = None;
        match std::fs::read_to_string(path) {
            Ok(text) => {
                let undated = match day::in_name(&path.file_name().unwrap_or_default().to_string_lossy()) {
                    Some(d) => d,
                    None => day::of(std::fs::metadata(path)?.modified()?),
                };
                if log.parse(&text, path, undated)? { used = Some(undated) }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound && newest.is_some() => {}
            Err(e) => return Err(e),
        }
        if let Some(text) = newest {
            // It belongs to one state of the main file. After a crash right after a full save its keys are in there already.
            let base = text.lines().next().and_then(|l| l.strip_prefix("#kbopt part\t")).and_then(|n| n.parse::<f64>().ok());
            if base.is_some_and(|n| (n - log.total()).abs() < 0.5) { log.parse(&text, &part(path), 0)?; }
        }
        Ok((log, used))
    }
    /// Adds the lines of a file. Returns true when some of them had no day.
    fn parse(&mut self, text: &str, path: &Path, undated: i32) -> io::Result<bool> {
        let (mut now, mut dated, mut used) = (undated, false, false);
        for (i, line) in text.lines().enumerate() {
            if i == 0 && line.starts_with("#kbopt") { continue }
            let f: Vec<&str> = line.split('\t').collect();
            let bad = || io::Error::new(io::ErrorKind::InvalidData, format!("{}:{}: bad line", path.display(), i + 1));
            let n = |s: &str| s.parse::<f64>().ok().filter(|x| x.is_finite() && *x >= 0.0).ok_or_else(bad);
            if let ["day", d] = f.as_slice() { now = day::parse(d).ok_or_else(bad)?; dated = true; continue }
            used |= !dated;
            let st = self.days.entry(now).or_default();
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
        Ok(used)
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

    /// How many days it takes for old typing to lose half its value in predicting your next day,
    /// measured on this recording: each day is predicted from the days before it, once per half-life.
    /// Returns the longest half-life that is not clearly worse than the best (0 = never), or None
    /// when there are too few days.
    pub fn measure_half_life(&self) -> Option<f64> {
        const TRY: [f64; 8] = [0.0, 365.0, 180.0, 90.0, 60.0, 30.0, 14.0, 7.0];
        const SMOOTH: f64 = 2000.0; // keys' worth of trust in single-key counts
        let days: Vec<_> = self.days.iter().filter(|(_, s)| s.total() >= 500.0).collect();
        if days.len() < 15 || days.last()?.0 - days[0].0 < 21 { return None }
        let mut ids: HashMap<&str, usize> = HashMap::new();
        for (_, s) in &days { for k in s.uni.keys() { let n = ids.len(); ids.entry(k).or_insert(n); } }
        let id = |k: &str| ids.get(k).copied().unwrap_or(0);
        // average surprise per key, for each half-life and predicted day
        let bits: Vec<Vec<f64>> = TRY.iter().map(|h| {
            let mut old = Counts { uni: vec![0.0; ids.len()], bi: HashMap::new(), n: 0.0, scale: 1.0 };
            let mut out = vec![];
            for (i, (d, s)) in days.iter().enumerate() {
                if i > 0 && *h > 0.0 { old.scale *= 0.5f64.powf((**d - days[i - 1].0) as f64 / h) }
                if i >= 5 {
                    let (mut sum, mut n) = (0.0, 0.0);
                    for ((a, b), p) in &s.bi {
                        let (a, b) = (id(a), id(b));
                        let u = |k: usize| (old.uni[k] * old.scale + 0.5) / (old.n * old.scale + 0.5 * ids.len() as f64);
                        let q = (old.bi.get(&(a, b)).unwrap_or(&0.0) * old.scale + SMOOTH * u(a) * u(b)) / (old.n * old.scale + SMOOTH);
                        sum -= p.n * q.ln();
                        n += p.n;
                    }
                    if n > 0.0 { out.push(sum / n) }
                }
                for (k, v) in &s.uni { old.uni[id(k)] += v / old.scale }
                for ((a, b), p) in &s.bi { *old.bi.entry((id(a), id(b))).or_default() += p.n / old.scale; old.n += p.n / old.scale }
            }
            out
        }).collect();
        let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
        let best = bits.iter().min_by(|a, b| mean(a).total_cmp(&mean(b)))?;
        TRY.iter().zip(&bits).find(|(_, v)| {
            let d: Vec<f64> = v.iter().zip(best).map(|(x, y)| x - y).collect();
            let (m, n) = (mean(&d), d.len() as f64);
            let se = (d.iter().map(|x| (x - m).powi(2)).sum::<f64>() / (n - 1.0) / n).sqrt();
            m <= se
        }).map(|x| *x.0)
    }

    /// Everything, in one file. Written atomically, owner-only on Unix. Sorted, so within a day
    /// nothing shows when a key was typed.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        self.write(path, "#kbopt v3\n".into())?;
        match std::fs::remove_file(part(path)) { Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e), _ => Ok(()) }
    }
    /// Only the newest keys, beside a main file that holds `base` keys. Small, so it can be written every minute.
    pub fn save_part(&self, path: &Path, base: f64) -> io::Result<()> { self.write(&part(path), format!("#kbopt part\t{base}\n")) }
    fn write(&self, path: &Path, mut out: String) -> io::Result<()> {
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
        let tmp = path.with_extension(if path.extension().is_some_and(|e| e == "part") { "part-tmp" } else { "tmp" });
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

/// Decayed counts; the real value of each is the number times `scale`.
struct Counts { uni: Vec<f64>, bi: HashMap<(usize, usize), f64>, n: f64, scale: f64 }

/// Where a running recorder keeps the keys since the last full save.
pub fn part(path: &Path) -> std::path::PathBuf { path.with_extension("part") }
pub fn exists(path: &Path) -> bool { path.exists() || part(path).exists() }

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
    #[test]
    fn newest_keys_are_read_once() {
        let p = std::env::temp_dir().join(format!("kbopt-part-{}.tsv", std::process::id()));
        let total = || Log::load(&p).unwrap().0.total();
        let (mut main, mut new) = (Log::default(), Log::default());
        *new.day(20001) = one("b", 3.0);
        new.save_part(&p, 0.0).unwrap();
        assert_eq!(total(), 3.0); // no main file yet
        *main.day(20000) = one("a", 5.0);
        main.save(&p).unwrap();
        assert!(!part(&p).exists());
        new.save_part(&p, 5.0).unwrap();
        assert_eq!(total(), 8.0);
        // crash between a full save and removing the part
        main.merge(&new);
        main.save(&p).unwrap();
        new.save_part(&p, 5.0).unwrap();
        assert_eq!(total(), 8.0);
        std::fs::remove_file(part(&p)).unwrap();
        std::fs::remove_file(&p).unwrap();
    }
    /// Types words from a list that is replaced step by step, or never.
    fn typist(days: i32, change_every: i32) -> Log {
        let (mut l, mut seed) = (Log::default(), 7u64);
        let mut next = |n: u64| { seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (seed >> 33) % n };
        for d in 0..days {
            let mut ch = Chain::default();
            for _ in 0..3000 {
                let era = if change_every > 0 { d / change_every } else { 0 } as u64;
                let r = next(40) + next(40);
                let c = (b'a' + ((r * (era * 7 + 3) + era * 5) % 26) as u8) as char;
                ch.push(l.day(20000 + d), c.to_string(), None);
            }
        }
        l
    }
    #[test]
    fn half_life_follows_the_typist() {
        assert_eq!(typist(10, 0).measure_half_life(), None);
        assert_eq!(typist(60, 0).measure_half_life(), Some(0.0));
        let h = typist(60, 12).measure_half_life().unwrap();
        assert!(h > 0.0 && h <= 14.0, "{h}");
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
