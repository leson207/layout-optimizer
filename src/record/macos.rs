//! Listen-only event tap. Needs System Settings > Privacy & Security > Input Monitoring for the terminal.
//! macOS itself hides password fields from it (secure input).
use super::Recorder;
use crate::keys::{A, C, G, S};
use std::ffi::c_void;
use std::sync::{Arc, Mutex};

type Ref = *mut c_void;
type Callback = extern "C" fn(Ref, u32, Ref, Ref) -> Ref;
#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn CGEventTapCreate(tap: u32, place: u32, options: u32, mask: u64, cb: Callback, info: Ref) -> Ref;
    fn CGEventTapEnable(tap: Ref, enable: bool);
    fn CGEventGetIntegerValueField(ev: Ref, field: u32) -> i64;
    fn CGEventGetFlags(ev: Ref) -> u64;
}
#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    static kCFRunLoopCommonModes: Ref;
    fn CFMachPortCreateRunLoopSource(alloc: Ref, port: Ref, order: isize) -> Ref;
    fn CFRunLoopGetCurrent() -> Ref;
    fn CFRunLoopAddSource(rl: Ref, src: Ref, mode: Ref);
    fn CFRunLoopRun();
}

fn name(code: i64) -> Option<&'static str> {
    const LOW: [&str; 54] = [
        "a", "s", "d", "f", "h", "g", "z", "x", "c", "v", "`", "b", "q", "w", "e", "r", "y", "t", "1", "2", "3", "4", "6",
        "5", "=", "9", "7", "-", "8", "0", "]", "o", "u", "[", "i", "p", "ent", "l", "j", "'", "k", ";", "\\", ",", "/", "n",
        "m", ".", "tab", "spc", "`", "bspc", "", "esc",
    ];
    let n = match code {
        0..=53 => LOW[code as usize],
        65 => ".", 67 => "*", 69 => "+", 75 => "/", 76 => "ent", 78 => "-", 82 => "0", 83 => "1", 84 => "2", 85 => "3",
        86 => "4", 87 => "5", 88 => "6", 89 => "7", 91 => "8", 92 => "9", 96 => "f5", 97 => "f6", 98 => "f7", 99 => "f3",
        100 => "f8", 101 => "f9", 103 => "f11", 109 => "f10", 111 => "f12", 114 => "ins", 115 => "home", 116 => "pgup",
        117 => "del", 118 => "f4", 119 => "end", 120 => "f2", 121 => "pgdn", 122 => "f1", 123 => "left", 124 => "right",
        125 => "down", 126 => "up",
        _ => "",
    };
    (!n.is_empty()).then_some(n)
}

struct Ctx { rec: Arc<Mutex<Recorder>>, tap: Ref, start: std::time::Instant }

extern "C" fn on_event(_: Ref, kind: u32, ev: Ref, info: Ref) -> Ref {
    unsafe {
        let ctx = &*(info as *const Ctx);
        if kind >= 0xFFFF_FFFE {
            CGEventTapEnable(ctx.tap, true); // macOS switches slow taps off
        } else if kind == 10 && CGEventGetIntegerValueField(ev, 8) == 0 {
            // key down, not auto-repeat
            let f = CGEventGetFlags(ev);
            let mut m = 0;
            for (bit, q) in [(0x4_0000, C), (0x2_0000, S), (0x8_0000, A), (0x10_0000, G)] {
                if f & bit != 0 { m |= q }
            }
            if let Some(n) = name(CGEventGetIntegerValueField(ev, 9)) {
                ctx.rec.lock().unwrap().press(n, m, ctx.start.elapsed().as_millis() as u64 + 10_000);
            }
        }
        ev
    }
}

pub fn listen(rec: Arc<Mutex<Recorder>>, _: &[String]) -> Result<(), String> {
    let ctx = Box::into_raw(Box::new(Ctx { rec, tap: std::ptr::null_mut(), start: std::time::Instant::now() }));
    unsafe {
        let tap = CGEventTapCreate(1, 0, 1, 1 << 10, on_event, ctx as Ref);
        if tap.is_null() {
            return Err("macOS refused. Allow your terminal in System Settings > Privacy & Security > Input Monitoring, then restart it.".into());
        }
        (*ctx).tap = tap;
        let src = CFMachPortCreateRunLoopSource(std::ptr::null_mut(), tap, 0);
        CFRunLoopAddSource(CFRunLoopGetCurrent(), src, kCFRunLoopCommonModes);
        CGEventTapEnable(tap, true);
        CFRunLoopRun();
    }
    Ok(())
}
