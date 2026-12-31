//! Symbol names. A "symbol" is something a layout has to place; a "token" is a
//! symbol plus the modifiers held with it, written `C-S-left`, `S-a`, `!`.

pub const C: u8 = 1;
pub const S: u8 = 2;
pub const A: u8 = 4;
pub const G: u8 = 8;

const UNSHIFTED: &str = "`1234567890-=[]\\;',./";
const SHIFTED: &str = "~!@#$%^&*()_+{}|:\"<>?";

/// `!` -> `1`
pub fn unshift(sym: &str) -> Option<String> {
    let c = single(sym)?;
    SHIFTED.chars().position(|x| x == c).map(|i| UNSHIFTED.chars().nth(i).unwrap().to_string())
}
/// `1` -> `!`
pub fn shift(sym: &str) -> Option<String> {
    let c = single(sym)?;
    UNSHIFTED.chars().position(|x| x == c).map(|i| SHIFTED.chars().nth(i).unwrap().to_string())
}
fn single(s: &str) -> Option<char> {
    let mut it = s.chars();
    let c = it.next()?;
    if it.next().is_some() { None } else { Some(c) }
}
pub fn is_letter(sym: &str) -> bool {
    single(sym).is_some_and(|c| c.is_ascii_lowercase())
}

/// Every symbol a layout must be able to produce, even if it was never recorded.
pub fn default_symbols() -> Vec<String> {
    let mut v: Vec<String> = ('a'..='z').map(|c| c.to_string()).collect();
    v.extend(UNSHIFTED.chars().chain(SHIFTED.chars()).map(|c| c.to_string()));
    v.extend("spc ent tab esc bspc del left down up right home end pgup pgdn".split(' ').map(String::from));
    v.extend((1..=12).map(|i| format!("f{i}")));
    v
}
/// Only placed when they show up in the recording.
pub const OPTIONAL: &[&str] = &["ins", "caps", "prtsc", "menu", "mute", "volup", "voldn", "play", "next", "prev"];

pub fn token(mods: u8, sym: &str) -> String {
    // Shift is part of the character for symbols (S-1 is `!`), but a real modifier elsewhere.
    let (mods, sym) = match shift(sym) {
        Some(s) if mods & S != 0 => (mods & !S, s),
        _ => (mods, sym.to_string()),
    };
    let mut out = String::new();
    for (bit, n) in [(C, "C-"), (S, "S-"), (A, "A-"), (G, "G-")] {
        if mods & bit != 0 { out.push_str(n) }
    }
    out + &sym
}
pub fn parse_token(t: &str) -> (u8, &str) {
    let (mut mods, mut rest) = (0, t);
    'outer: loop {
        for (bit, n) in [(C, "C-"), (S, "S-"), (A, "A-"), (G, "G-")] {
            if rest.len() > 2 && rest.starts_with(n) {
                mods |= bit;
                rest = &rest[2..];
                continue 'outer;
            }
        }
        return (mods, rest);
    }
}
/// Character typed on a US layout -> token.
pub fn from_char(c: char) -> Option<String> {
    Some(match c {
        ' ' => "spc".into(),
        '\n' => "ent".into(),
        '\t' => "tab".into(),
        'A'..='Z' => format!("S-{}", c.to_ascii_lowercase()),
        '!'..='~' => c.to_string(),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tokens() {
        assert_eq!(token(S, "1"), "!");
        assert_eq!(token(C | S, "="), "C-+");
        assert_eq!(token(S, "a"), "S-a");
        assert_eq!(token(C | S, "left"), "C-S-left");
        assert_eq!(parse_token("C--"), (C, "-"));
        assert_eq!(parse_token("C-S-left"), (C | S, "left"));
        assert_eq!(parse_token("-"), (0, "-"));
        assert_eq!(unshift("\"").unwrap(), "'");
    }
}
