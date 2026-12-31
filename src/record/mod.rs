//! Key recorder. Runs in a terminal or as the kbopt service, keeps only sequence counts, never touches the network.
use crate::data::{self, Chain, Log};
use crate::day;
use crate::keys::{self, A, C, G, S};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod os;
#[cfg(target_os = "linux")]
mod guard;
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod os;
#[cfg(target_os = "windows")]
#[path = "windows.rs"]
mod os;

/// A pause this long ends the sequence; the next key starts a new one.
const BREAK_MS: u64 = 1500;
/// The whole file is written this often; the newest keys every minute.
const FULL_SAVE: Duration = Duration::from_secs(3600);

pub struct Recorder {
    /// what the file held at the last full save
    saved: Log,
    full: Instant,
    /// `saved` could not be written, so the file is older than it
    behind: bool,
    /// the keys since then
    log: Log,
    chain: Chain,
    last_ms: u64,
    pub paused: bool,
    dirty: bool,
    /// Says when keys must not be counted, for example at a password prompt.
    blocked: Box<dyn FnMut() -> bool + Send>,
    /// Exists while a service is paused, so that a restart does not resume it.
    pause_file: Option<PathBuf>,
    /// Tell the person once, when they are back at the keyboard, that a pause is still on.
    remind: bool,
}
impl Recorder {
    fn new(saved: Log) -> Self { Recorder { saved, full: Instant::now(), behind: false, log: Log::default(), chain: Chain::default(), last_ms: 0, paused: false, dirty: false, blocked: Box::new(|| false), pause_file: None, remind: false } }

    /// One real key press (no auto-repeat). `mods` are the modifiers held at that moment.
    pub fn press(&mut self, sym: &str, mods: u8, ms: u64) {
        if sym == "p" && mods == C | S | A {
            self.paused = !self.paused;
            self.remind = false;
            self.chain.reset();
            let text = if self.paused { "paused (Ctrl+Alt+Shift+P to resume)" } else { "recording" };
            eprintln!("{text}");
            if let Some(f) = &self.pause_file {
                let r = if self.paused { std::fs::write(f, "") } else { std::fs::remove_file(f) };
                if let Err(e) = r { eprintln!("cannot remember the pause in {}: {e}", f.display()) }
                notify(text);
            }
            return;
        }
        if self.paused {
            if self.remind && !(self.blocked)() {
                self.remind = false;
                notify("still paused (Ctrl+Alt+Shift+P to resume)");
            }
            return;
        }
        if (self.blocked)() { self.chain.reset(); return }
        let gap = ms.saturating_sub(self.last_ms);
        if gap > BREAK_MS { self.chain.reset() }
        self.last_ms = ms;
        self.chain.push(self.log.day(day::today()), keys::token(mods, sym), Some(gap));
        self.dirty = true;
    }
    /// Something happened that is not a counted key, so the next key does not follow the last one.
    #[allow(dead_code)]
    pub fn interrupt(&mut self) { self.chain.reset() }
    fn total(&self) -> f64 { self.saved.total() + self.log.total() }
    fn save(&mut self, path: &Path, all: bool) {
        if !self.dirty && !self.behind && !(all && self.log.total() > 0.0) { return }
        let r = if all || self.behind || self.full.elapsed() >= FULL_SAVE {
            self.saved.merge(&std::mem::take(&mut self.log));
            self.saved.compact();
            self.full = Instant::now();
            let r = self.saved.save(path);
            self.behind = r.is_err();
            r
        } else { self.log.save_part(path, self.saved.total()) };
        match r {
            Ok(()) => self.dirty = false,
            Err(e) => eprintln!("cannot save {}: {e}", path.display()),
        }
    }
}

/// Shows a desktop message, if the desktop can.
fn notify(text: &str) {
    let mut c = std::process::Command::new("notify-send");
    // A system service is not told where the desktop listens; this is where systemd puts it.
    #[cfg(target_os = "linux")]
    if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none() {
        c.env("DBUS_SESSION_BUS_ADDRESS", format!("unix:path=/run/user/{}/bus", unsafe { libc::getuid() }));
    }
    let child = c.args(["-a", "kbopt", "-h", "string:x-canonical-private-synchronous:kbopt", "Key recorder", text])
        .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
    if let Ok(mut c) = child { std::thread::spawn(move || c.wait()); }
}

/// Held by the one program that may change a recording. Two would overwrite each other's keys.
/// Err means that another program has it; the lock ends with the program.
pub fn lock(path: &Path) -> Result<std::fs::File, String> {
    let p = path.with_extension("lock");
    // An existing file of another user can still be locked when it is only readable.
    let f = std::fs::OpenOptions::new().write(true).create(true).truncate(false).open(&p).or_else(|_| std::fs::File::open(&p)).map_err(|e| format!("{}: {e}", p.display()))?;
    crate::data::give_back(&p);
    match f.try_lock() {
        Ok(()) => Ok(f),
        Err(std::fs::TryLockError::WouldBlock) => Err(format!("a recorder is already writing to {}", path.display())),
        Err(std::fs::TryLockError::Error(e)) => Err(format!("{}: {e}", p.display())),
    }
}

pub fn pause_file(path: &Path) -> PathBuf { path.with_extension("paused") }

/// Tracks left/right modifiers for systems that report plain key up/down.
#[derive(Default)]
#[allow(dead_code)]
pub struct Mods(u8, u8);
#[allow(dead_code)]
impl Mods {
    /// Returns true when the key was a modifier.
    pub fn update(&mut self, name: &str, down: bool) -> bool {
        let (right, bit) = match name {
            "lctrl" => (false, C), "rctrl" => (true, C), "lshift" => (false, S), "rshift" => (true, S),
            "lalt" => (false, A), "ralt" => (true, A), "lgui" => (false, G), "rgui" => (true, G),
            _ => return false,
        };
        let side = if right { &mut self.1 } else { &mut self.0 };
        if down { *side |= bit } else { *side &= !bit }
        true
    }
    pub fn mask(&self) -> u8 { self.0 | self.1 }
}

pub fn run(path: PathBuf, opts: Vec<String>) -> Result<(), String> {
    let service = opts.iter().any(|o| o == "--service");
    let _lock = lock(&path)?;
    let log = if data::exists(&path) {
        let (log, undated) = Log::load(&path).map_err(|e| e.to_string())?;
        if let Some(d) = undated { eprintln!("The older data in this file has no dates; it now counts as typed on {}.", day::format(d)) }
        // the newest keys of a recorder that was killed
        if data::part(&path).exists() { log.save(&path).map_err(|e| e.to_string())? }
        log
    } else { Log::default() };
    eprintln!("Recording key statistics to {} ({} keys so far).", path.display(), log.total());
    eprintln!("Pause/resume: Ctrl+Alt+Shift+P (do this before typing passwords).{}", if service { "" } else { " Stop: Ctrl+C here." });
    let mut r = Recorder::new(log);
    #[cfg(target_os = "linux")]
    { let mut g = guard::Guard::new(service); r.blocked = Box::new(move || g.blocked()); }
    if service {
        let f = pause_file(&path);
        r.paused = f.exists();
        r.pause_file = Some(f);
        if r.paused { eprintln!("still paused (Ctrl+Alt+Shift+P to resume)"); r.remind = true }
    }
    let rec = Arc::new(Mutex::new(r));
    let (r, p) = (rec.clone(), path.clone());
    ctrlc::set_handler(move || {
        let mut r = r.lock().unwrap();
        r.save(&p, true);
        eprintln!("\nsaved, {} keys in total", r.total());
        std::process::exit(0);
    }).map_err(|e| e.to_string())?;
    let r = rec.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(60));
        r.lock().unwrap().save(&path, false);
    });
    os::listen(rec, &opts)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn blocked_keys_leave_no_trace() {
        let mut r = Recorder::new(Log::default());
        r.press("a", 0, 1000);
        r.blocked = Box::new(|| true);
        r.press("x", 0, 1100);
        r.blocked = Box::new(|| false);
        r.press("b", 0, 1200);
        let st = r.log.weighted(0.0, None);
        assert_eq!((st.total(), st.bi.len()), (2.0, 0)); // a and b are not a pair
    }
    #[test]
    fn a_failed_or_partial_save_loses_nothing() {
        let p = std::env::temp_dir().join(format!("kbopt-save-{}.tsv", std::process::id()));
        let total = || Log::load(&p).unwrap().0.total();
        let mut r = Recorder::new(Log::default());
        r.press("a", 0, 1000);
        r.save(&p, false);
        assert!(!p.exists() && total() == 1.0);
        r.press("b", 0, 1100);
        r.save(Path::new("/nowhere/x.tsv"), true); // disk trouble
        r.press("c", 0, 1200);
        r.save(&p, false); // must write everything, because the last full save failed
        assert_eq!((total(), r.total()), (3.0, 3.0));
        r.press("d", 0, 1300);
        r.save(&p, false);
        assert_eq!(total(), 4.0);
        let st = Log::load(&p).unwrap().0.weighted(0.0, None);
        assert_eq!((st.bi.len(), st.tri.len()), (3, 2)); // sequences go on across saves
        std::fs::remove_file(data::part(&p)).unwrap();
        std::fs::remove_file(&p).unwrap();
    }
    #[test]
    fn one_writer() {
        let p = std::env::temp_dir().join(format!("kbopt-lock-{}.tsv", std::process::id()));
        let a = lock(&p).unwrap();
        assert!(lock(&p).is_err());
        drop(a);
        assert!(lock(&p).is_ok());
        std::fs::remove_file(p.with_extension("lock")).unwrap();
    }
    #[test]
    fn pause_and_break() {
        let mut r = Recorder::new(Log::default());
        r.press("a", 0, 5000);
        r.press("1", S, 5100);
        r.press("p", C | S | A, 5200);
        r.press("x", 0, 5300);
        r.press("p", C | S | A, 5400);
        r.press("b", 0, 5500);
        r.press("c", 0, 9999);
        assert_eq!(r.log.total(), 4.0);
        let st = r.log.weighted(0.0, None);
        assert!(!st.uni.contains_key("x"));
        assert_eq!(st.bi.len(), 1);
        assert_eq!(st.bi[&("a".into(), "!".into())].timed(), 1.0);
    }
}
