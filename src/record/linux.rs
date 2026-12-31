//! Reads /dev/input directly, so it works on X11, Wayland and the console.
//! Needs read access: run with sudo, or join the `input` group (which lets every program of yours read all keys).
use super::{Mods, Recorder};
use std::collections::HashSet;
use std::io::Read;
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn name(code: u16) -> Option<&'static str> {
    const LOW: [&str; 89] = [
        "", "esc", "1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "-", "=", "bspc", "tab", "q", "w", "e", "r", "t", "y",
        "u", "i", "o", "p", "[", "]", "ent", "lctrl", "a", "s", "d", "f", "g", "h", "j", "k", "l", ";", "'", "`", "lshift",
        "\\", "z", "x", "c", "v", "b", "n", "m", ",", ".", "/", "rshift", "*", "lalt", "spc", "caps", "f1", "f2", "f3", "f4",
        "f5", "f6", "f7", "f8", "f9", "f10", "", "", "7", "8", "9", "-", "4", "5", "6", "+", "1", "2", "3", "0", ".", "", "",
        "\\", "f11", "f12",
    ];
    let n = match code {
        0..=88 => LOW[code as usize],
        96 => "ent", 97 => "rctrl", 98 => "/", 99 => "prtsc", 100 => "ralt", 102 => "home", 103 => "up", 104 => "pgup",
        105 => "left", 106 => "right", 107 => "end", 108 => "down", 109 => "pgdn", 110 => "ins", 111 => "del",
        113 => "mute", 114 => "voldn", 115 => "volup", 125 => "lgui", 126 => "rgui", 127 | 139 => "menu",
        163 => "next", 164 => "play", 165 => "prev",
        _ => "",
    };
    (!n.is_empty()).then_some(n)
}

/// Event devices the kernel's keyboard handler is attached to.
fn keyboards() -> Vec<String> {
    let text = std::fs::read_to_string("/proc/bus/input/devices").unwrap_or_default();
    text.lines()
        .filter_map(|l| l.strip_prefix("H: Handlers="))
        .filter(|l| l.split_whitespace().any(|w| w == "kbd"))
        .flat_map(|l| l.split_whitespace().filter(|w| w.starts_with("event")).map(|w| format!("/dev/input/{w}")).collect::<Vec<_>>())
        .collect()
}

const EVENT: usize = std::mem::size_of::<usize>() * 2 + 8;

fn read_device(mut f: std::fs::File, rec: &Mutex<Recorder>, mods: &Mutex<Mods>) {
    let mut b = [0u8; EVENT];
    let w = EVENT - 8;
    while f.read_exact(&mut b).is_ok() {
        let word = |o: usize| usize::from_ne_bytes(b[o..o + w / 2].try_into().unwrap()) as u64;
        let ms = word(0) * 1000 + word(w / 2) / 1000;
        let kind = u16::from_ne_bytes([b[w], b[w + 1]]);
        let code = u16::from_ne_bytes([b[w + 2], b[w + 3]]);
        let val = i32::from_ne_bytes(b[w + 4..].try_into().unwrap());
        if kind == 0 && code == 3 {
            // SYN_DROPPED: events were lost, so what we think is held may be wrong
            *mods.lock().unwrap() = Mods::default();
            rec.lock().unwrap().interrupt();
            continue;
        }
        if kind != 1 || val == 2 { continue } // only key events, no auto-repeat
        let Some(n) = name(code) else { if val == 1 { rec.lock().unwrap().interrupt() } continue };
        let mut m = mods.lock().unwrap();
        if m.update(n, val == 1) || val != 1 { continue }
        rec.lock().unwrap().press(n, m.mask(), ms);
    }
}

pub fn listen(rec: Arc<Mutex<Recorder>>, opts: &[String]) -> Result<(), String> {
    let fixed: Vec<String> = opts.windows(2).filter(|w| w[0] == "--device").map(|w| w[1].clone()).collect();
    let open: Arc<Mutex<HashSet<String>>> = Default::default();
    let mods: Arc<Mutex<Mods>> = Default::default();
    // A service waits for a keyboard to be plugged in; in a terminal the reason is more useful.
    let mut first = !opts.iter().any(|o| o == "--service");
    let mut told = String::new();
    loop {
        // Rescan so that unplugged and Bluetooth keyboards come back.
        let mut err = String::new();
        for d in if fixed.is_empty() { keyboards() } else { fixed.clone() } {
            if open.lock().unwrap().contains(&d) { continue }
            match std::fs::File::open(&d) {
                Ok(f) => {
                    open.lock().unwrap().insert(d.clone());
                    let (rec, open, mods) = (rec.clone(), open.clone(), mods.clone());
                    std::thread::spawn(move || {
                        read_device(f, &rec, &mods);
                        *mods.lock().unwrap() = Mods::default();
                        open.lock().unwrap().remove(&d);
                    });
                }
                Err(e) => err = format!("{d}: {e}"),
            }
        }
        if first && open.lock().unwrap().is_empty() {
            return Err(format!("no readable keyboard found. {err}\nReading the keyboard needs root: sudo kbopt record keys.tsv"));
        }
        first = false;
        if err != told { if !err.is_empty() { eprintln!("cannot read {err}") } told = err }
        std::thread::sleep(Duration::from_secs(3));
    }
}
