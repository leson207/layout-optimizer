//! Decides when the recorder must look away: at password prompts in a terminal, and while the
//! screen is locked or nobody is logged in.
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// An answer that is reused for a short time, so that fast typing does not repeat slow checks.
struct Cached { at: Option<Instant>, keep: Duration, value: bool }
impl Cached {
    fn new(ms: u64) -> Self { Cached { at: None, keep: Duration::from_millis(ms), value: false } }
    fn get(&mut self, f: impl FnOnce() -> bool) -> bool {
        if self.at.map_or(true, |t| t.elapsed() >= self.keep) {
            self.value = f();
            self.at = Some(Instant::now());
        }
        self.value
    }
}

pub struct Guard { uid: u32, session: Option<Cached>, asking: Cached, last: Option<String> }
impl Guard {
    /// `sessions`: also stop while the user's screen is locked or the user is not logged in.
    pub fn new(sessions: bool) -> Self {
        // Under sudo the terminals belong to the person who ran it.
        let uid = std::env::var("SUDO_UID").ok().and_then(|v| v.parse().ok()).unwrap_or(unsafe { libc::getuid() });
        Guard { uid, session: sessions.then(|| Cached::new(500)), asking: Cached::new(200), last: None }
    }
    pub fn blocked(&mut self) -> bool {
        if let Some(c) = &mut self.session {
            let (uid, last) = (self.uid, &mut self.last);
            if c.get(|| {
                let why = away(uid);
                if *last != why {
                    eprintln!("{}", why.as_ref().map_or("recording".into(), |w| format!("not recording: {w}")));
                    *last = why.clone();
                }
                why.is_some()
            }) { return true }
        }
        match prompt(self.uid) {
            Tty::Hidden => true,
            Tty::Raw => self.asking.get(sudo_in_front),
            Tty::Plain => false,
        }
    }
}

#[derive(PartialEq, Debug)]
enum Tty { Plain, Raw, Hidden }

/// Looks at the user's terminals. A password prompt turns echo off but still reads whole lines.
/// Shells and editors read key by key, and so do prompts that show asterisks: those are `Raw`.
fn prompt(uid: u32) -> Tty {
    let mut r = Tty::Plain;
    let list = |d: &str| std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).collect::<Vec<_>>();
    for p in list("/dev/pts").into_iter().chain((1..=12).map(|n| format!("/dev/tty{n}").into())) {
        if p.ends_with("ptmx") || !p.metadata().is_ok_and(|m| m.uid() == uid) { continue }
        let Ok(f) = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOCTTY | libc::O_NONBLOCK).open(&p) else { continue };
        let mut t: libc::termios = unsafe { std::mem::zeroed() };
        if unsafe { libc::tcgetattr(f.as_raw_fd(), &mut t) } != 0 || t.c_lflag & libc::ECHO != 0 { continue }
        if t.c_lflag & libc::ICANON != 0 { return Tty::Hidden }
        if t.c_lflag & libc::ISIG != 0 { r = Tty::Raw }
    }
    r
}

/// Is sudo or a similar program in the foreground of a terminal? sudo-rs, the default in
/// Ubuntu 26.04, shows asterisks and so looks like a shell to `prompt`.
fn sudo_in_front() -> bool {
    std::fs::read_dir("/proc").into_iter().flatten().flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(|c: char| c.is_ascii_digit()))
        .filter_map(|e| std::fs::read_to_string(e.path().join("stat")).ok())
        .any(|s| asks(&s))
}
fn asks(stat: &str) -> bool {
    let (Some(a), Some(b)) = (stat.find('('), stat.rfind(')')) else { return false };
    let f: Vec<&str> = stat[b + 1..].split_whitespace().collect(); // state ppid pgrp session tty tpgid
    ["sudo", "sudo-rs", "su", "su-rs", "doas", "run0", "passwd"].contains(&&stat[a + 1..b]) && f.len() > 5 && f[4] != "0" && f[2] == f[5]
}

fn ask(args: &[&str]) -> Option<String> {
    let o = Command::new("loginctl").args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).into_owned())
}
/// Why nothing should be recorded now, or None. When in doubt it does not record.
fn away(uid: u32) -> Option<String> {
    let Some(ids) = ask(&["show-user", &uid.to_string(), "-p", "Sessions", "--value"]) else { return Some("you are not logged in, or loginctl does not answer".into()) };
    let mut seen = "no session of yours is in front";
    for id in ids.split_whitespace() {
        let Some(s) = ask(&["show-session", id, "-p", "Class", "-p", "Active", "-p", "Remote", "-p", "LockedHint"]) else { continue };
        match session(&s) { None => return None, Some(w) => if w == LOCKED { seen = w } }
    }
    Some(seen.into())
}
const LOCKED: &str = "the screen is locked";
fn session(props: &str) -> Option<&'static str> {
    let has = |x: &str| props.lines().any(|l| l == x);
    if !(props.lines().any(|l| l.starts_with("Class=user")) && has("Active=yes") && has("Remote=no")) { return Some("not in front") }
    (!has("LockedHint=no")).then_some(LOCKED)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sessions() {
        assert_eq!(session("Remote=no\nClass=user\nActive=yes\nLockedHint=no\n"), None);
        assert_eq!(session("Remote=no\nClass=user\nActive=yes\nLockedHint=yes\n"), Some(LOCKED));
        assert!(session("Remote=no\nClass=greeter\nActive=yes\nLockedHint=no\n").is_some());
        assert!(session("Remote=yes\nClass=user\nActive=yes\nLockedHint=no\n").is_some());
        assert!(session("Remote=no\nClass=user\nActive=no\nLockedHint=no\n").is_some());
        assert!(session("").is_some());
    }
    #[test]
    fn asking() {
        assert!(asks("70 (sudo) S 60 70 60 34816 70 0"));
        assert!(!asks("70 (sudo) S 60 70 60 34816 99 0")); // in the background
        assert!(!asks("70 (bash) S 60 70 60 34816 70 0"));
        assert!(!asks("70 (sudo) S 60 70 60 0 70 0")); // no terminal
    }
    #[test]
    fn terminals() {
        // A terminal of our own: its settings decide what `prompt` sees.
        let (mut a, mut b) = (0, 0);
        assert_eq!(unsafe { libc::openpty(&mut a, &mut b, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) }, 0);
        let mut t: libc::termios = unsafe { std::mem::zeroed() };
        let uid = unsafe { libc::getuid() };
        unsafe { libc::tcgetattr(b, &mut t); }
        assert_ne!(prompt(uid), Tty::Hidden);
        t.c_lflag &= !libc::ECHO;
        unsafe { libc::tcsetattr(b, libc::TCSANOW, &t); }
        assert_eq!(prompt(uid), Tty::Hidden);
        t.c_lflag &= !libc::ICANON;
        unsafe { libc::tcsetattr(b, libc::TCSANOW, &t); }
        assert_eq!(prompt(uid), Tty::Raw);
        unsafe { libc::close(b); libc::close(a); }
    }
}
