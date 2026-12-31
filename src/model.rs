//! Keyboard geometry, layout files and scoring weights.
use crate::keys::{self};
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct Key {
    pub id: String,
    pub right: bool,
    /// 0 pinky .. 3 index, 4 thumb
    pub finger: u8,
    pub row: i32,
    pub col: i32,
    pub x: f32,
    pub y: f32,
    pub effort: f32,
    pub layer_ok: bool,
    pub nosym: bool,
}
impl Key {
    /// 0..=9, unique per hand and finger
    pub fn fid(&self) -> usize { self.right as usize * 5 + self.finger as usize }
    pub fn dist(&self, o: &Key) -> f32 { ((self.x - o.x).powi(2) + (self.y - o.y).powi(2)).sqrt() }
}

#[derive(Clone)]
pub struct Board {
    pub name: String,
    pub keys: Vec<Key>,
    /// Keys that give C, S, A, G (in bit order)
    pub mods: [Vec<usize>; 4],
}

impl Board {
    pub fn load(name: &str) -> Result<Board, String> {
        let text = match name {
            "split36" => include_str!("../data/split36.kb").to_string(),
            "split42" => include_str!("../data/split42.kb").to_string(),
            "sofle" => include_str!("../data/sofle.kb").to_string(),
            f => std::fs::read_to_string(f).map_err(|e| format!("board {f}: {e} (built in: sofle, split36, split42)"))?,
        };
        let mut b = Board { name: name.into(), keys: vec![], mods: Default::default() };
        for (i, l) in text.lines().enumerate() {
            let f: Vec<&str> = l.split_whitespace().collect();
            let bad = |m: &str| format!("board {name} line {}: {m}", i + 1);
            match f.first() {
                None => {}
                Some(x) if x.starts_with('#') => {}
                Some(&"key") if f.len() >= 9 => {
                    let n = |k: usize| f[k].parse::<f32>().map_err(|_| bad(&format!("`{}` is not a number", f[k])));
                    b.keys.push(Key {
                        id: f[1].into(),
                        right: match f[2] { "L" => false, "R" => true, _ => return Err(bad("hand must be L or R")) },
                        finger: "prmit".find(f[3]).ok_or_else(|| bad("finger must be p r m i t"))? as u8,
                        row: n(4)? as i32, col: n(5)? as i32, x: n(6)?, y: n(7)?, effort: n(8)?,
                        layer_ok: f[9..].contains(&"layer"),
                        nosym: f[9..].contains(&"nosym"),
                    })
                }
                Some(&"mod") if f.len() >= 3 => {
                    let m = "CSAG".find(f[1]).ok_or_else(|| bad("modifier must be C S A G"))?;
                    for id in &f[2..] { let k = b.key(id).ok_or_else(|| bad(&format!("no key {id}")))?; b.mods[m].push(k) }
                }
                _ => return Err(bad("expected `key` or `mod`")),
            }
        }
        if let Some(m) = b.mods.iter().position(|m| m.is_empty()) { return Err(format!("board {name}: no `mod {}` line", ["C", "S", "A", "G"][m])) }
        Ok(b)
    }
    pub fn key(&self, id: &str) -> Option<usize> { self.keys.iter().position(|k| k.id == id) }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hold { Base, Key(usize), Auto }

#[derive(Clone, PartialEq, Debug)]
pub enum Cell {
    /// Stays empty (transparent).
    Closed,
    /// The optimizer may put something here.
    Open,
    Fixed(String),
    /// Has a symbol, but the optimizer may move it.
    Free(String),
}
impl Cell {
    pub fn sym(&self) -> Option<&str> { match self { Cell::Fixed(s) | Cell::Free(s) => Some(s), _ => None } }
    pub fn movable(&self) -> bool { matches!(self, Cell::Open | Cell::Free(_)) }
}

#[derive(Clone)]
pub struct Layout {
    pub board: Board,
    pub holds: Vec<Hold>,
    /// layers x keys
    pub cells: Vec<Vec<Cell>>,
    /// Symbols the user does not want placed
    pub skip: Vec<String>,
}

impl Layout {
    pub fn load(path: &str) -> Result<Layout, String> {
        let t = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
        Layout::parse(&t).map_err(|e| format!("{path}: {e}"))
    }
    pub fn parse(text: &str) -> Result<Layout, String> {
        let mut board: Option<Board> = None;
        let (mut holds, mut cells, mut free, mut skip): (Vec<Hold>, Vec<Vec<Cell>>, bool, Vec<String>) = (vec![], vec![], false, vec![]);
        for (i, l) in text.lines().enumerate() {
            let f: Vec<&str> = l.split_whitespace().collect();
            let bad = |m: String| format!("line {}: {m}", i + 1);
            if f.is_empty() || f[0].starts_with("//") { continue }
            match f[0] {
                "board" if f.len() == 2 => board = Some(Board::load(f[1])?),
                "skip" => skip.extend(f[1..].iter().map(|s| s.to_string())),
                "layer" => {
                    let b = board.as_ref().ok_or_else(|| bad("`board` must come first".into()))?;
                    if f.get(1).and_then(|n| n.parse().ok()) != Some(cells.len()) { return Err(bad(format!("expected `layer {}`", cells.len()))) }
                    free = f.contains(&"free");
                    let hold = f.iter().position(|w| *w == "hold").and_then(|p| f.get(p + 1));
                    holds.push(match (cells.len(), hold) {
                        (0, _) => Hold::Base,
                        (_, None | Some(&"auto")) => Hold::Auto,
                        (_, Some(id)) => {
                            let k = b.key(id).ok_or_else(|| bad(format!("no key {id} on this board")))?;
                            if holds.contains(&Hold::Key(k)) { return Err(bad(format!("{id} already holds another layer"))) }
                            Hold::Key(k)
                        }
                    });
                    cells.push(vec![]);
                }
                _ => {
                    let c = cells.last_mut().ok_or_else(|| bad("expected `board` or `layer`".into()))?;
                    c.extend(f.iter().map(|w| match *w {
                        "--" => Cell::Closed,
                        "??" => Cell::Open,
                        w if free && w.len() > 1 && w.starts_with('@') => Cell::Fixed(w[1..].into()),
                        w if free => Cell::Free(w.into()),
                        w => Cell::Fixed(w.into()),
                    }));
                }
            }
        }
        let l = Layout { board: board.ok_or("no `board` line")?, holds, cells, skip };
        l.check()?;
        Ok(l)
    }
    fn check(&self) -> Result<(), String> {
        let mut seen = HashMap::new();
        let known: Vec<String> = keys::default_symbols().into_iter().chain(keys::OPTIONAL.iter().map(|s| s.to_string())).collect();
        if self.cells.is_empty() { return Err("no layers".into()) }
        for (n, c) in self.cells.iter().enumerate() {
            if c.len() != self.board.keys.len() {
                return Err(format!("layer {n} has {} cells, board {} has {} keys", c.len(), self.board.name, self.board.keys.len()));
            }
            for (k, s) in c.iter().enumerate().filter_map(|(k, c)| c.sym().map(|s| (k, s))) {
                if !known.iter().any(|x| x == s) { return Err(format!("layer {n}: unknown symbol `{s}`")) }
                if let Some(m) = seen.insert(s.to_string(), n) { return Err(format!("`{s}` is on layer {m} and layer {n}; each symbol may appear once")) }
                if self.board.keys[k].nosym { return Err(format!("layer {n}: `{s}` sits on modifier key {}", self.board.keys[k].id)) }
                if n > 0 && self.holds[n] == Hold::Key(k) { return Err(format!("layer {n}: `{s}` is on the key that holds the layer")) }
            }
        }
        Ok(())
    }
    /// Same text format as the input file, so the result can be edited and fed back in.
    pub fn render(&self) -> String {
        let mut o = format!("board {}\n", self.board.name);
        if !self.skip.is_empty() { o += &format!("skip {}\n", self.skip.join(" ")) }
        for (n, c) in self.cells.iter().enumerate() {
            o += &format!("\nlayer {n}");
            match self.holds[n] { Hold::Key(k) => o += &format!(" hold {}", self.board.keys[k].id), Hold::Auto => o += " hold auto", Hold::Base => {} }
            let mut prev: Option<&Key> = None;
            for (k, cell) in self.board.keys.iter().zip(c) {
                match prev {
                    Some(p) if p.row == k.row && p.col <= k.col => { if p.right != k.right { o += "   " } }
                    _ => { o += "\n"; if k.finger == 4 { o += &" ".repeat(k.col.max(0) as usize * 6 + if self.board.name == "split42" { 6 } else { 0 }) } }
                }
                o += &format!("{:<5} ", cell.sym().unwrap_or(if *cell == Cell::Open { "??" } else { "--" }));
                prev = Some(k);
            }
            o = o.lines().map(|l| l.trim_end()).collect::<Vec<_>>().join("\n") + "\n";
        }
        o
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind { Measured, Convention, Assumption }
/// One weight: name, default, plausible range, how well it is known, meaning and source.
pub struct Info { pub name: &'static str, pub default: f32, pub lo: f32, pub hi: f32, pub kind: Kind, pub text: &'static str }

macro_rules! weights {
    ($($n:ident = $v:expr, $lo:expr, $hi:expr, $k:ident, $d:expr;)*) => {
        #[derive(Clone)]
        pub struct Weights { $(pub $n: f32),* }
        impl Default for Weights { fn default() -> Self { Weights { $($n: $v),* } } }
        pub const INFO: &[Info] = &[$(Info { name: stringify!($n), default: $v, lo: $lo, hi: $hi, kind: Kind::$k, text: $d }),*];
        impl Weights {
            pub fn set(&mut self, k: &str, v: f32) -> bool { match k { $(stringify!($n) => self.$n = v,)* _ => return false } true }
            pub fn get(&self, k: &str) -> f32 { match k { $(stringify!($n) => self.$n,)* _ => f32::NAN } }
        }
    };
}
weights! {
    // Time, in milliseconds on top of a press by the other hand
    base = 200.0, 110.0, 480.0, Measured, "time per key when hands alternate; 198 average, 109 fast typists (Dhakal 2018). Does not change the ranking";
    same_hand = 15.0, 9.0, 46.0, Measured, "previous key by another finger of the same hand (Feit 2016 +11..20, Dhakal 2018 +9..16, Grudin 1982 +46)";
    row = 18.0, 10.0, 21.0, Measured, "each row crossed on one hand (Hiraga 1980, one typist only)";
    same_finger = 60.0, 44.0, 89.0, Measured, "previous key by the same finger (Feit 2016 +44/+61, Grudin 1982 +60, Dvorak +89)";
    same_finger_far = 20.0, 0.0, 30.0, Assumption, "same finger, per key width beyond the first (order measured by Gentner 1982, size not)";
    repeat = 30.0, -20.0, 40.0, Measured, "same key twice (Dhakal 2018: +36 for fast typists, faster than average for slow ones)";
    layer_enter = 100.0, 30.0, 200.0, Assumption, "pressing a layer key first. Nobody has measured this: use `kbopt fit`";
    mod_enter = 100.0, 30.0, 200.0, Assumption, "pressing Shift, Ctrl, Alt or Gui first. Not measured either";
    tap_hold = 20.0, 0.0, 100.0, Assumption, "tapping a key that also holds a layer or modifier";
    // Comfort, in points; 1 point = one press of the index finger's home key
    points_ms = 10.0, 4.0, 25.0, Convention, "how many ms one comfort point is worth: 0 = only speed, higher = more comfort";
    effort = 1.0, 0.5, 1.5, Convention, "effort of each key pressed (grid of the Colemak Mod-DH model, see the .kb files)";
    thumb = 1.0, 0.5, 2.0, Assumption, "effort of thumb keys, times the value in the .kb file. No study of thumb keys on split keyboards was found";
    sf_comfort = 1.0, 0.7, 1.5, Convention, "same finger, 2.5/3/4 points for 0/1/2 rows (Colemak Mod-DH model) x finger weakness";
    sfs = 0.2, 0.1, 0.5, Convention, "same finger with one key between, as a share of sf_comfort (Oxeylyzer 0.14, genkey 0.5)";
    repeat_comfort = 0.7, 0.0, 2.5, Convention, "same key twice x finger weakness (Oxeylyzer counts it like a same-finger pair)";
    neighbour = 1.0, 0.5, 2.0, Convention, "neighbouring fingers: pinky-ring 0.5/1/1.5, ring-middle 0.1/0.2/0.3 for 0/1/2 rows (Colemak Mod-DH model)";
    stretch = 0.8, 0.3, 1.5, Convention, "neighbouring fingers pulled sideways (keycraft: half a same-finger pair, Cyanophage: an eighth)";
    scissor = 0.8, 0.3, 1.5, Convention, "neighbouring fingers two rows apart (keycraft: a third of a same-finger pair)";
    redirect = 0.6, 0.0, 1.0, Convention, "three keys on one hand that change direction (Oxeylyzer: 0.3 of a same-finger pair)";
    weak_redirect = 0.4, 0.0, 1.0, Convention, "the same without the index finger, on top of redirect";
    roll_in = 0.0, -0.4, 0.0, Convention, "roll towards the index finger; negative = you like it. Not faster than changing hands in any study";
    roll_out = 0.0, -0.4, 0.0, Convention, "roll towards the pinky; negative = you like it";
    same_hand_hold = 0.3, 0.0, 1.0, Assumption, "typing with the hand that also holds a layer key or modifier; designers disagree";
    conflict = 10.0, 10.0, 10.0, Convention, "one finger would have to hold one key and press another";
    missing = 20.0, 20.0, 20.0, Convention, "a recorded symbol the layout cannot type (scoring only)";
    learn = 0.2, 0.2, 0.2, Convention, "breaking up 789/456/123, arrows and bracket pairs, in ms (0 = ignore). Never part of the score";
}
impl Weights {
    pub fn describe(&self) -> String {
        let mut o = String::from("# name value   # range, how well it is known: meaning\n");
        for i in INFO { o += &format!("{:<16} {:<6} # {}..{}, {}: {}\n", i.name, self.get(i.name), i.lo, i.hi, format!("{:?}", i.kind).to_lowercase(), i.text) }
        o
    }
}
impl Weights {
    pub fn load(path: Option<&str>) -> Result<Weights, String> {
        let mut w = Weights::default();
        let Some(p) = path else { return Ok(w) };
        for (i, l) in std::fs::read_to_string(p).map_err(|e| format!("{p}: {e}"))?.lines().enumerate() {
            let l = l.split('#').next().unwrap().trim();
            if l.is_empty() { continue }
            let ok = l.split_once(char::is_whitespace).and_then(|(k, v)| Some(w.set(k, v.trim().parse().ok()?)));
            if ok != Some(true) { return Err(format!("{p} line {}: cannot read `{l}`", i + 1)) }
        }
        Ok(w)
    }
}

/// Pairs that are easier to remember side by side: (a, b, columns right, rows down).
pub fn learn_pairs() -> Vec<(String, String, i32, i32)> {
    let mut v = vec![];
    let mut add = |a: &str, b: &str, dx, dy| v.push((a.to_string(), b.to_string(), dx, dy));
    for (p, n) in [("", 9), ("f", 9)] {
        for i in 1..=n {
            if i % 3 != 0 { add(&format!("{p}{i}"), &format!("{p}{}", i + 1), 1, 0) }
            if i <= 6 { add(&format!("{p}{}", i + 3), &format!("{p}{i}"), 0, 1) }
        }
    }
    for (a, b) in [("(", ")"), ("[", "]"), ("{", "}"), ("<", ">"), ("left", "down"), ("down", "right"), ("home", "end"), ("f10", "f11"), ("f11", "f12")] { add(a, b, 1, 0) }
    add("up", "down", 0, 1);
    add("pgup", "pgdn", 0, 1);
    v
}
