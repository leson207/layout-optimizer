//! Magic key: one key whose output depends on the key before it (QMK: Alternate Repeat Key).
//! Finds, for a finished layout, where such a key helps most and which rules to give it.
//! A rule `x -> y` means: after x, the magic key types y.
use crate::data::Stats;
use crate::keys;
use crate::model::*;
use crate::score::*;
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct Rule { pub after: String, pub types: String, pub gain: f64, pub share: f64, pub same_finger: bool }
#[derive(Clone, Debug)]
pub struct Magic {
    pub key: usize,
    /// ms per symbol saved by all rules together
    pub gain: f64,
    pub rules: Vec<Rule>,
}

/// The key a firmware rule is written for: capitals follow the same rule as small letters.
fn after(tok: &str) -> Option<&str> {
    let (mods, sym) = keys::parse_token(tok);
    (mods & !keys::S == 0 && (sym == "spc" || sym.chars().count() == 1)).then_some(sym)
}
/// Only single characters without Ctrl and the like can be typed by a rule.
fn typed(tok: &str) -> bool { tok.chars().count() == 1 }

/// What the magic key saves at `key` with at most `max` rules, each worth at least `min` ms per symbol.
pub fn rules(l: &Layout, st: &Stats, w: &Weights, key: usize, max: usize, min: f64) -> Result<Magic, String> {
    let (sc, f) = (scorer(l)?, Finder::new(l));
    let total = st.total().max(1e-9);
    let m = State { layer: 0, key: key as u16, mods: 0 };
    let fid = |s: State| l.board.keys[s.key as usize].fid() as u8;
    let turn = |a: State, b: State, c: State| w.points_ms * match redirect(fid(a), fid(b), fid(c)) { 0 => 0.0, 1 => w.redirect, _ => w.redirect + w.weak_redirect };
    let pair = |a: State, b: State| sc.pair(a, b).cost(w);
    let states: HashMap<&str, State> = st.uni.keys().filter_map(|k| Some((k.as_str(), f.find(k)?))).collect();
    let get = |t: &str| states.get(t).copied();
    // (after, typed) -> saved ms per symbol, how often, how much of that directly follows another typed character
    let mut save: HashMap<(&str, &str), (f64, f64)> = HashMap::new();
    for ((x, y), p) in &st.bi {
        let (Some(a), true, Some(sx), Some(sy)) = (after(x), typed(y), get(x), get(y)) else { continue };
        let n = p.n / total;
        let e = save.entry((a, y)).or_default();
        e.0 += n * (pair(sx, sy) + sc.unary(sy).cost(w) - pair(sx, m) - sc.unary(m).cost(w)) as f64;
        e.1 += n;
    }
    for ((x, y, z), n) in &st.tri {
        let (Some(sx), Some(sy), Some(sz)) = (get(x), get(y), get(z)) else { continue };
        let n = n / total;
        // the magic key is the second of the three
        if let (Some(a), true) = (after(x), typed(y)) {
            if let Some(e) = save.get_mut(&(a, y.as_str())) { e.0 += n * (pair(sy, sz) - pair(m, sz) + turn(sx, sy, sz) - turn(sx, m, sz)) as f64 }
        }
        // or the third
        if let (Some(a), true) = (after(y), typed(z)) {
            if let Some(e) = save.get_mut(&(a, z.as_str())) { e.0 += n * (sc.skip(sx, sz).cost(w) - sc.skip(sx, m).cost(w) + turn(sx, sy, sz) - turn(sx, sy, m)) as f64 }
        }
    }
    // The best output for every key, best keys first.
    let mut best: HashMap<&str, (&str, f64, f64)> = HashMap::new();
    for ((a, y), (g, n)) in &save {
        let e = best.entry(a).or_insert((y, *g, *n));
        if (*g, *y) > (e.1, e.0) { *e = (y, *g, *n) }
    }
    let mut v: Vec<_> = best.into_iter().filter(|b| b.1.1 >= min).collect();
    v.sort_by(|a, b| b.1.1.total_cmp(&a.1.1).then(a.0.cmp(b.0)));
    v.truncate(max);
    // The firmware still remembers x after `x magic`, so a character that came from the magic key
    // cannot start another rule. Take those cases out again.
    let chosen: HashMap<&str, &str> = v.iter().map(|b| (b.0, b.1.0)).collect();
    let mut lost: HashMap<&str, f64> = HashMap::new();
    for ((x, y, z), n) in &st.tri {
        let (Some(a), Some(b)) = (after(x), after(y)) else { continue };
        if chosen.get(a) == Some(&y.as_str()) && chosen.get(b) == Some(&z.as_str()) { *lost.entry(b).or_default() += n / total }
    }
    let mut rules: Vec<Rule> = v.into_iter().map(|(a, (y, g, n))| {
        let left = (1.0 - lost.get(a).unwrap_or(&0.0) / n).max(0.0);
        let same_finger = f.find(a).zip(f.find(y)).is_some_and(|(p, q)| p.key != q.key && fid(p) == fid(q));
        Rule { after: a.into(), types: y.into(), gain: g * left, share: n * left, same_finger }
    }).collect();
    rules.retain(|r| r.gain >= min);
    rules.sort_by(|a, b| b.gain.total_cmp(&a.gain));
    Ok(Magic { key, gain: rules.iter().map(|r| r.gain).sum(), rules })
}

/// Keys on layer 0 that could become the magic key: empty ones, and those whose symbol is rare.
/// Text contains no Backspace, arrows and so on; without them in the data nobody knows how rare they are.
pub fn places(l: &Layout, st: &Stats) -> Vec<usize> {
    let total = st.total().max(1e-9);
    let recorded = st.uni.contains_key("bspc");
    let mut use_of: HashMap<&str, f64> = HashMap::new();
    for (t, n) in &st.uni { *use_of.entry(keys::parse_token(t).1).or_default() += n / total }
    (0..l.board.keys.len()).filter(|k| !l.board.keys[*k].nosym && !l.holds.contains(&Hold::Key(*k))
        && l.cells[0][*k].sym().is_none_or(|s| !keys::is_letter(s) && (recorded || s.chars().count() == 1) && use_of.get(s).copied().unwrap_or(0.0) < 0.005)).collect()
}

/// The function QMK calls for its Alternate Repeat Key.
pub fn qmk(m: &Magic) -> String {
    let mut o = String::from("uint16_t get_alt_repeat_key_keycode_user(uint16_t keycode, uint8_t mods) {\n    if (mods & ~MOD_MASK_SHIFT) return KC_TRNS;\n    switch (keycode) {\n");
    // `1` and `!` are one key to the firmware, so their rules share a case.
    let mut cases: Vec<(String, [Option<&Rule>; 2])> = vec![];
    for r in &m.rules {
        let (base, shifted) = match keys::unshift(&r.after) { Some(b) => (b, 1), None => (r.after.clone(), 0) };
        let i = cases.iter().position(|c| c.0 == base).unwrap_or_else(|| { cases.push((base, [None; 2])); cases.len() - 1 });
        cases[i].1[shifted] = Some(r);
    }
    let out = |r: &Rule| match keys::unshift(&r.types) { Some(b) => format!("S({})", keycode(&b)), None => keycode(&r.types) };
    for (base, c) in &cases {
        let what = match c {
            [Some(a), Some(b)] => format!("return (mods & MOD_MASK_SHIFT) ? {} : {};", out(b), out(a)),
            [Some(a), None] if keys::shift(base).is_some() => format!("return (mods & MOD_MASK_SHIFT) ? KC_TRNS : {};", out(a)),
            [Some(a), None] => format!("return {};", out(a)),
            [None, Some(b)] => format!("return (mods & MOD_MASK_SHIFT) ? {} : KC_TRNS;", out(b)),
            _ => continue,
        };
        let note = c.iter().flatten().map(|r| format!("{} then {}", r.after, r.types)).collect::<Vec<_>>().join(", ");
        // a comment that ends in a backslash would swallow the next line
        o += &format!("        case {}: {what} // {note}.\n", keycode(base));
    }
    o + "    }\n    return KC_TRNS;\n}\n"
}
fn keycode(s: &str) -> String {
    let n = match s {
        "spc" => "SPC", "`" => "GRV", "-" => "MINS", "=" => "EQL", "[" => "LBRC", "]" => "RBRC", "\\" => "BSLS",
        ";" => "SCLN", "'" => "QUOT", "," => "COMM", "." => "DOT", "/" => "SLSH",
        x => return format!("KC_{}", x.to_uppercase()),
    };
    format!("KC_{n}")
}

#[cfg(test)]
mod tests {
    use super::*;
    const TEXT: &str = "Education needs a decade of unused produce; the queue was reduced under the desk.\nHe swam across, used the deep end, and unwound. \"Ease\" and {braces}, 1 + 2 = 3.\n";
    fn layout() -> Layout { Layout::parse(include_str!("../compare/qwerty.txt")).unwrap() }

    /// Cost per symbol of typing the text press by press, with the rules applied as the firmware does.
    /// Leaves out the one thing counts of triples cannot tell: a magic press two keys before.
    fn replay(l: &Layout, w: &Weights, key: usize, rules: &[Rule]) -> f64 {
        let (sc, f) = (scorer(l).unwrap(), Finder::new(l));
        let (mut cost, mut n) = (0.0, 0.0);
        let mut last: Vec<(State, State, String, bool)> = vec![]; // real press, normal press, token, magic
        for c in TEXT.repeat(4).lines().flat_map(|l| l.chars().chain(['\n'])) {
            let tok = keys::from_char(c).unwrap();
            let plain = f.find(&tok).unwrap();
            let magic = last.last().is_some_and(|p| !p.3 && rules.iter().any(|r| Some(r.after.as_str()) == after(&p.2) && r.types == tok));
            let s = if magic { State { layer: 0, key: key as u16, mods: 0 } } else { plain };
            cost += sc.unary(s).cost(w) as f64;
            n += 1.0;
            match last.last() { None => cost += sc.start(s).cost(w) as f64, Some(p) => cost += sc.pair(p.0, s).cost(w) as f64 }
            if last.len() > 1 {
                let (a, b) = (&last[last.len() - 2], &last[last.len() - 1]);
                cost += sc.skip(a.1, s).cost(w) as f64;
                let id = |s: State| l.board.keys[s.key as usize].fid() as u8;
                cost += (w.points_ms * [0.0, w.redirect, w.redirect + w.weak_redirect][redirect(id(a.1), id(b.0), id(s))]) as f64;
            }
            last.push((s, plain, tok, magic));
        }
        cost / n
    }
    #[test]
    fn predicted_gain_matches_replay() {
        let (l, w) = (layout(), Weights::default());
        let mut st = Stats::default();
        st.import_text(&TEXT.repeat(4));
        for key in ["RT1", "R25", "L25"].map(|k| l.board.key(k).unwrap()) {
            let before = replay(&l, &w, key, &[]);
            for max in [1, 5] {
                let m = rules(&l, &st, &w, key, max, 0.001).unwrap();
                assert!(!m.rules.is_empty() && m.rules.len() <= max);
                let real = before - replay(&l, &w, key, &m.rules);
                assert!((real - m.gain).abs() < 0.06 * real.abs().max(0.1), "{max} rules at {key}: predicted {}, replay {real}", m.gain);
            }
        }
    }
    #[test]
    fn fixes_same_finger_pairs() {
        let (l, w) = (layout(), Weights::default());
        let mut st = Stats::default();
        st.import_text(&TEXT.repeat(4));
        let m = rules(&l, &st, &w, l.board.key("RT1").unwrap(), 12, 0.0).unwrap();
        // d and e share a finger on QWERTY
        assert!(m.rules.iter().any(|r| r.after == "e" && r.types == "d" && r.same_finger), "{:?}", m.rules);
        assert!(places(&l, &st).iter().all(|k| l.cells[0][*k].sym().is_none_or(|s| !keys::is_letter(s) && s != "spc" && s != "bspc")));
        st.uni.insert("bspc".into(), 1.0);
        assert!(places(&l, &st).contains(&l.cells[0].iter().position(|c| c.sym() == Some("bspc")).unwrap()));
    }
    #[test]
    fn firmware_code() {
        let r = |a: &str, t: &str| Rule { after: a.into(), types: t.into(), gain: 1.0, share: 0.1, same_finger: false };
        let q = qmk(&Magic { key: 0, gain: 1.0, rules: vec![r("e", "d"), r(";", ":"), r("!", "="), r("1", "0"), r("(", ")")] });
        assert!(q.contains("case KC_E: return KC_D;"), "{q}");
        assert!(q.contains("case KC_SCLN: return (mods & MOD_MASK_SHIFT) ? KC_TRNS : S(KC_SCLN);"), "{q}");
        assert!(q.contains("case KC_1: return (mods & MOD_MASK_SHIFT) ? KC_EQL : KC_0;"), "{q}");
        assert!(q.contains("case KC_9: return (mods & MOD_MASK_SHIFT) ? S(KC_0) : KC_TRNS;"), "{q}");
        assert_eq!(q.matches("case KC_1:").count(), 1);
    }
}
