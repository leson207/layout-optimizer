//! Key recorder. Runs in a terminal or as the kbopt service, keeps only sequence counts, never touches the network.
use crate::data::{Chain, Log};
use crate::day;
use crate::keys::{self, A, C, G, S};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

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

pub struct Recorder {
    log: Log,
    chain: Chain,
    last_ms: u64,
    pub paused: bool,
    dirty: bool,
    /// Says when keys must not be counted, for example at a password prompt.
    blocked: Box<dyn FnMut() -> bool + Send>,
    /// Exists while a service is paused, so that a restart does not resume it.
    pause_file: Option<PathBuf>,
}
impl Recorder {
    fn new(log: Log) -> Self { Recorder { log, chain: Chain::default(), last_ms: 0, paused: false, dirty: false, blocked: Box::new(|| false), pause_file: None } }

    /// One real key press (no auto-repeat). `mods` are the modifiers held at that moment.
    pub fn press(&mut self, sym: &str, mods: u8, ms: u64) {
        if sym == "p" && mods == C | S | A {
            self.paused = !self.paused;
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
        if self.paused { return }
        if (self.blocked)() { self.chain.reset(); return }
        let gap = ms.saturating_sub(self.last_ms);
        if gap > BREAK_MS { self.chain.reset() }
        self.last_ms = ms;
        self.chain.push(self.log.day(day::today()), keys::token(mods, sym), Some(gap));
        self.dirty = true;
    }
    fn save(&mut self, path: &Path) {
        if !self.dirty { return }
        self.log.compact();
        match self.log.save(path) {
            Ok(()) => self.dirty = false,
            Err(e) => eprintln!("cannot save {}: {e}", path.display()),
        }
    }
}

/// Shows a desktop message, if the desktop can.
fn notify(text: &str) {
    let child = std::process::Command::new("notify-send").args(["-a", "kbopt", "-h", "string:x-canonical-private-synchronous:kbopt", "Key recorder", text])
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
    let log = if path.exists() {
        let (log, undated) = Log::load(&path).map_err(|e| e.to_string())?;
        if let Some(d) = undated { eprintln!("The older data in this file has no dates; it now counts as typed on {}.", day::format(d)) }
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
        if r.paused { eprintln!("still paused (Ctrl+Alt+Shift+P to resume)"); notify("still paused (Ctrl+Alt+Shift+P to resume)") }
    }
    let rec = Arc::new(Mutex::new(r));
    let (r, p) = (rec.clone(), path.clone());
    ctrlc::set_handler(move || {
        let mut r = r.lock().unwrap();
        r.save(&p);
        eprintln!("\nsaved, {} keys in total", r.log.total());
        std::process::exit(0);
    }).map_err(|e| e.to_string())?;
    let r = rec.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(60));
        r.lock().unwrap().save(&path);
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
