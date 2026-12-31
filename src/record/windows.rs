//! Low-level keyboard hook (WH_KEYBOARD_LL).
use super::{Mods, Recorder};
use std::collections::HashSet;
use std::ffi::c_void;
use std::sync::{Arc, Mutex, OnceLock};

#[repr(C)]
struct KbdHook { vk: u32, scan: u32, flags: u32, time: u32, extra: usize }
#[repr(C)]
struct Msg { hwnd: *mut c_void, message: u32, wparam: usize, lparam: isize, time: u32, x: i32, y: i32, private: u32 }
type HookProc = unsafe extern "system" fn(i32, usize, isize) -> isize;
#[link(name = "user32")]
extern "system" {
    fn SetWindowsHookExW(id: i32, f: HookProc, module: *mut c_void, thread: u32) -> *mut c_void;
    fn CallNextHookEx(h: *mut c_void, code: i32, w: usize, l: isize) -> isize;
    fn GetMessageW(m: *mut Msg, hwnd: *mut c_void, min: u32, max: u32) -> i32;
}
#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(name: *const u16) -> *mut c_void;
}

struct State { rec: Arc<Mutex<Recorder>>, mods: Mods, down: HashSet<u32>, injected: bool }
static STATE: OnceLock<Mutex<State>> = OnceLock::new();

fn name(vk: u32) -> Option<String> {
    let s = match vk {
        0x30..=0x39 | 0x41..=0x5A => return Some((vk as u8 as char).to_ascii_lowercase().to_string()),
        0x60..=0x69 => return Some((vk - 0x60).to_string()),
        0x70..=0x7B => return Some(format!("f{}", vk - 0x6F)),
        0x08 => "bspc", 0x09 => "tab", 0x0D => "ent", 0x14 => "caps", 0x1B => "esc", 0x20 => "spc", 0x21 => "pgup",
        0x22 => "pgdn", 0x23 => "end", 0x24 => "home", 0x25 => "left", 0x26 => "up", 0x27 => "right", 0x28 => "down",
        0x2C => "prtsc", 0x2D => "ins", 0x2E => "del", 0x5B => "lgui", 0x5C => "rgui", 0x5D => "menu", 0x6A => "*",
        0x6B => "+", 0x6D => "-", 0x6E => ".", 0x6F => "/", 0xA0 => "lshift", 0xA1 => "rshift", 0xA2 => "lctrl",
        0xA3 => "rctrl", 0xA4 => "lalt", 0xA5 => "ralt", 0xAD => "mute", 0xAE => "voldn", 0xAF => "volup", 0xB0 => "next",
        0xB1 => "prev", 0xB3 => "play", 0xBA => ";", 0xBB => "=", 0xBC => ",", 0xBD => "-", 0xBE => ".", 0xBF => "/",
        0xC0 => "`", 0xDB => "[", 0xDC | 0xE2 => "\\", 0xDD => "]", 0xDE => "'",
        _ => return None,
    };
    Some(s.into())
}

unsafe extern "system" fn hook(code: i32, w: usize, l: isize) -> isize {
    if code >= 0 {
        let k = &*(l as *const KbdHook);
        if let Some(st) = STATE.get() {
            let mut st = st.lock().unwrap();
            // 0x10 = sent by another program (for example an input method correcting text)
            if k.flags & 0x10 == 0 || st.injected {
                let down = k.flags & 0x80 == 0;
                if let Some(n) = name(k.vk) {
                    let fresh = if down { st.down.insert(k.vk) } else { st.down.remove(&k.vk); false };
                    if !st.mods.update(&n, down) && fresh {
                        let m = st.mods.mask();
                        st.rec.lock().unwrap().press(&n, m, k.time as u64);
                    }
                }
            }
        }
    }
    CallNextHookEx(std::ptr::null_mut(), code, w, l)
}

pub fn listen(rec: Arc<Mutex<Recorder>>, opts: &[String]) -> Result<(), String> {
    let injected = opts.iter().any(|o| o == "--include-injected");
    let _ = STATE.set(Mutex::new(State { rec, mods: Mods::default(), down: HashSet::new(), injected }));
    unsafe {
        if SetWindowsHookExW(13, hook, GetModuleHandleW(std::ptr::null()), 0).is_null() {
            return Err("could not install the keyboard hook".into());
        }
        let mut m: Msg = std::mem::zeroed();
        while GetMessageW(&mut m, std::ptr::null_mut(), 0, 0) > 0 {}
    }
    Ok(())
}
