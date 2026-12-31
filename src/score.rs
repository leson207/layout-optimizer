//! What a sequence of keys costs on a given board, split into time (ms, from typing studies or from
//! your own recording) and comfort (points, mostly convention). Everything the optimizer minimizes
//! is defined here and printed by the report.
use crate::data::Stats;
use crate::keys;
use crate::model::*;
use std::collections::HashMap;

/// A concrete way to type one token: key, layer and modifiers.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct State { pub layer: u8, pub key: u16, pub mods: u8 }

macro_rules! terms {
    ($($n:ident),*) => {
        /// How often each event happens (or how much of it), per typed symbol.
        #[derive(Clone, Copy, Default, Debug)]
        pub struct Terms { $(pub $n: f32),* }
        impl Terms { pub fn add(&mut self, o: &Terms, k: f64) { $(self.$n += (o.$n as f64 * k) as f32;)* } }
    };
}
terms!(presses, alternate, // only reported
    same_hand, row, same_finger, same_finger_far, repeat, layer_enter, mod_enter, tap_hold, // time
    effort, thumb_effort, sf_comfort, sfs_comfort, sfs, repeat_comfort, neighbour, stretch, scissor, redirect, weak_redirect, roll_in, roll_out, same_hand_hold, conflict, missing);
impl Terms {
    /// Extra ms compared with alternating hands and no layers.
    pub fn time(&self, w: &Weights) -> f32 {
        self.same_hand * w.same_hand + self.row * w.row + self.same_finger * w.same_finger + self.same_finger_far * w.same_finger_far
            + self.repeat * w.repeat + self.layer_enter * w.layer_enter + self.mod_enter * w.mod_enter + self.tap_hold * w.tap_hold
    }
    pub fn comfort(&self, w: &Weights) -> f32 {
        self.effort * w.effort + self.thumb_effort * w.thumb * w.effort + self.sf_comfort * w.sf_comfort + self.sfs_comfort * w.sfs * w.sf_comfort + self.repeat_comfort * w.repeat_comfort
            + self.neighbour * w.neighbour + self.stretch * w.stretch + self.scissor * w.scissor + self.redirect * w.redirect
            + self.weak_redirect * w.weak_redirect + self.roll_in * w.roll_in + self.roll_out * w.roll_out
            + self.same_hand_hold * w.same_hand_hold + self.conflict * w.conflict + self.missing * w.missing
    }
    pub fn cost(&self, w: &Weights) -> f32 { self.time(w) + self.comfort(w) * w.points_ms }
}

/// Finger factors of the Colemak Mod-DH model, close to measured perceived exertion
/// (1.7 / 1.4 / 1.2 / 1.0). The thumb value is an assumption.
const WEAK: [f32; 5] = [1.6, 1.3, 1.1, 1.0, 1.1];

pub struct Scorer<'a> {
    pub board: &'a Board,
    /// Key that holds each layer (index 0 unused)
    pub act: Vec<usize>,
}

/// Up to one layer key and four modifiers.
#[derive(Clone, Copy)]
struct Held { k: [u16; 5], n: usize, layer: bool }
impl Held { fn list(&self) -> &[u16] { &self.k[..self.n] } }

impl Scorer<'_> {
    fn key(&self, k: u16) -> &Key { &self.board.keys[k as usize] }
    fn held(&self, s: State) -> Held {
        let mut h = Held { k: [0; 5], n: 0, layer: s.layer > 0 };
        if s.layer > 0 { h.k[0] = self.act[s.layer as usize] as u16; h.n = 1 }
        let right = self.key(s.key).right;
        for b in 0..4 {
            if s.mods >> b & 1 == 1 {
                // use the other hand when the board allows it, and a finger that is not busy
                let c = &self.board.mods[b];
                let fid = |k: usize| self.board.keys[k].fid();
                let free = |k: &&usize| fid(**k) != fid(s.key as usize) && !h.list().iter().any(|x| fid(*x as usize) == fid(**k));
                let other = |k: &&usize| self.board.keys[**k].right != right;
                h.k[h.n] = *c.iter().find(|k| other(k) && free(k)).or_else(|| c.iter().find(free)).or_else(|| c.iter().find(other)).unwrap_or(&c[0]) as u16;
                h.n += 1;
            }
        }
        h
    }
    /// Cost of the key itself, whatever came before.
    pub fn unary(&self, s: State) -> Terms {
        let k = self.key(s.key);
        let mut t = Terms { presses: 1.0, ..Default::default() };
        effort(k, &mut t);
        let h = self.held(s);
        for o in h.list() {
            let o = self.key(*o);
            if o.fid() == k.fid() { t.conflict += 1.0 } else if o.right == k.right { t.same_hand_hold += 1.0 }
        }
        for i in 0..h.n { for j in 0..i { if self.key(h.k[i]).fid() == self.key(h.k[j]).fid() { t.conflict += 1.0 } } }
        let dual = s.layer == 0 && self.act[1..].contains(&(s.key as usize));
        if dual || self.board.mods.iter().any(|m| m.contains(&(s.key as usize))) { t.tap_hold = 1.0 }
        t
    }
    /// One finger movement: key `b` pressed right after key `a`.
    fn step(&self, a: u16, b: u16, t: &mut Terms) {
        let (ka, kb) = (self.key(a), self.key(b));
        if a == b { t.repeat += 1.0; t.repeat_comfort += WEAK[kb.finger as usize]; return }
        if ka.right != kb.right { t.alternate += 1.0; return }
        if ka.fid() == kb.fid() {
            t.same_finger += 1.0;
            t.same_finger_far += (ka.dist(kb) - 1.0).max(0.0);
            t.sf_comfort += same_finger_points(ka, kb);
            return;
        }
        // Thumbs: only the hand counts. Ostry 1983 found letter to Space 17 ms slower on the same hand.
        t.same_hand += 1.0;
        if ka.finger == 4 || kb.finger == 4 { return }
        let rows = (ka.row - kb.row).abs();
        t.row += rows as f32;
        if ka.finger.abs_diff(kb.finger) == 1 {
            let r = rows.min(2) as f32;
            t.neighbour += match ka.finger.min(kb.finger) { 0 => 0.5 + 0.5 * r, 1 => 0.1 + 0.1 * r, _ => 0.0 };
            if rows >= 2 { t.scissor += 1.0 }
            if (ka.col - kb.col).abs() >= 2 { t.stretch += 1.0 }
        }
        if rows < 2 { if kb.finger > ka.finger { t.roll_in += 1.0 } else { t.roll_out += 1.0 } }
    }
    fn enter(&self, h: &Held, i: usize, t: &mut Terms) {
        effort(self.key(h.k[i]), t);
        t.presses += 1.0;
        if i == 0 && h.layer { t.layer_enter += 1.0 } else { t.mod_enter += 1.0 }
    }
    /// First key of a sequence: every hold has to be pressed.
    pub fn start(&self, s: State) -> Terms {
        let mut t = Terms::default();
        let h = self.held(s);
        for i in 0..h.n { self.enter(&h, i, &mut t) }
        t
    }
    /// Typing `b` right after `a` as real presses: last key, then new holds, then the key.
    /// Holds that stay down cost nothing again.
    pub fn pair(&self, a: State, b: State) -> Terms {
        let mut t = Terms::default();
        let (ha, hb) = (self.held(a), self.held(b));
        let mut prev = a.key;
        let mut press = |k: u16, t: &mut Terms| {
            self.step(prev, k, t);
            // the finger that was holding something has to let go first
            for r in ha.list() {
                if !hb.list().contains(r) && self.key(*r).fid() == self.key(k).fid() { t.same_finger += 1.0; t.sf_comfort += same_finger_points(self.key(*r), self.key(k)) }
            }
            prev = k;
        };
        for i in 0..hb.n { if !ha.list().contains(&hb.k[i]) { self.enter(&hb, i, &mut t); press(hb.k[i], &mut t) } }
        press(b.key, &mut t);
        t
    }
    /// Same finger with one key in between.
    pub fn skip(&self, a: State, b: State) -> Terms {
        let (ka, kb) = (self.key(a.key), self.key(b.key));
        if a.key != b.key && ka.fid() == kb.fid() { Terms { sfs: 1.0, sfs_comfort: same_finger_points(ka, kb), ..Default::default() } } else { Terms::default() }
    }
}

impl Scorer<'_> {
    /// A layer key or modifier has to be pressed between `a` and `b`.
    pub fn new_hold(&self, a: State, b: State) -> bool {
        let (ha, hb) = (self.held(a), self.held(b));
        hb.list().iter().any(|k| !ha.list().contains(k))
    }
    /// Everything that depends on how the key in the middle is typed.
    fn through(&self, a: State, b: State, c: State) -> Terms {
        let mut t = self.unary(b);
        for o in [self.pair(a, b), self.pair(b, c), self.triple(a, b, c)] { t.add(&o, 1.0) }
        t
    }
    /// What only shows over three keys. A hold pressed in between breaks the movement up, so
    /// then the three do not follow each other directly and nothing is counted.
    pub fn triple(&self, a: State, b: State, c: State) -> Terms {
        if self.new_hold(a, b) || self.new_hold(b, c) { return Terms::default() }
        let mut t = self.skip(a, c);
        let f = |s: State| self.key(s.key).fid() as u8;
        match redirect(f(a), f(b), f(c)) { 0 => {} n => { t.redirect = 1.0; t.weak_redirect = (n == 2) as u8 as f32 } }
        t
    }
}

fn effort(k: &Key, t: &mut Terms) { *(if k.finger == 4 { &mut t.thumb_effort } else { &mut t.effort }) += k.effort }

/// Colemak Mod-DH: 2.5, 3 and 4 points for 0, 1 and 2 rows apart, times the finger factor.
fn same_finger_points(a: &Key, b: &Key) -> f32 {
    WEAK[a.finger as usize] * match (a.row - b.row).abs() { 0 => 2.5, 1 => 3.0, _ => 4.0 }
}

/// 0 = nothing, 1 = redirect, 2 = redirect without index finger. Takes finger ids 0..=9.
#[inline]
pub fn redirect(a: u8, b: u8, c: u8) -> usize {
    if a / 5 != b / 5 || b / 5 != c / 5 { return 0 }
    let (a, b, c) = (a as i32 % 5, b as i32 % 5, c as i32 % 5);
    if a == 4 || b == 4 || c == 4 || (b - a) * (c - b) >= 0 { return 0 }
    if a == 3 || b == 3 || c == 3 { 1 } else { 2 }
}

/// Cost of a broken learnability pair, 0 (as wished) to 1.33 (different layers).
pub fn learn_cost(kb: &Board, a: (usize, usize), b: (usize, usize), dx: i32, dy: i32) -> f32 {
    if a.0 != b.0 { return 1.33 }
    let (ka, kb) = (&kb.keys[a.1], &kb.keys[b.1]);
    let d = (kb.col - ka.col - dx).abs() + (kb.row - ka.row - dy).abs();
    d.min(3) as f32 / 3.0
}

pub struct Report {
    pub t: Terms,
    /// Extra ms per symbol, comfort points per symbol, and both combined. Lower is better.
    pub time: f64,
    pub comfort: f64,
    pub cost: f64,
    pub learn: f64,
    /// Saved by keeping a layer key down for a key of another layer; already part of the cost.
    pub held_through: f64,
    pub finger: [f64; 10],
    pub layer: Vec<f64>,
    /// Same-finger pairs the way layout sites count them: only pairs of characters on the first
    /// layer, Shift ignored, no spaces, in percent.
    pub sfb_web: f64,
    pub missing: Vec<(String, f64)>,
}

/// Finds how a layout types a token.
pub struct Finder<'a> {
    l: &'a Layout,
    pos: HashMap<&'a str, (u8, u16)>,
    /// the same symbol on a higher layer as well
    copies: HashMap<(u8, &'a str), u16>,
}
impl<'a> Finder<'a> {
    pub fn new(l: &'a Layout) -> Self {
        let (mut pos, mut copies) = (HashMap::new(), HashMap::new());
        for (n, c) in l.cells.iter().enumerate() { for (k, s) in c.iter().enumerate() { if let Some(s) = s.sym() {
            if pos.contains_key(s) { copies.insert((n as u8, s), k as u16); } else { pos.insert(s, (n as u8, k as u16)); }
        } } }
        Finder { l, pos, copies }
    }
    pub fn find(&self, tok: &str) -> Option<State> {
        let (mods, sym) = keys::parse_token(tok);
        if let Some((layer, key)) = self.pos.get(sym) { return Some(State { layer: *layer, key: *key, mods }) }
        let u = keys::unshift(sym)?;
        self.pos.get(u.as_str()).map(|(layer, key)| State { layer: *layer, key: *key, mods: mods | keys::S })
    }
    /// How to type a token without letting go of `layer`: with a copy there, or through a `--` cell,
    /// which the firmware passes on to layer 0. `s` is the normal way to type it.
    pub fn stay(&self, layer: u8, s: State, tok: &str) -> Option<State> {
        let (mods, sym) = keys::parse_token(tok);
        if let Some(k) = self.copies.get(&(layer, sym)) { return Some(State { layer, key: *k, mods }) }
        if !self.pos.contains_key(sym) {
            if let Some(k) = keys::unshift(sym).and_then(|u| self.copies.get(&(layer, u.as_str())).copied()) { return Some(State { layer, key: k, mods: mods | keys::S }) }
        }
        let k = s.key as usize;
        (s.layer == 0 && self.l.cells[layer as usize][k] == Cell::Closed && self.l.holds[layer as usize] != Hold::Key(k)).then_some(State { layer, ..s })
    }
    /// One key between two of the same layer (`1.5`): the way to type it with the layer still held,
    /// if that is cheaper than letting go. Returns it with the cost saved.
    pub fn hold_through(&self, sc: &Scorer, w: &Weights, x: State, y: State, z: State, tok: &str) -> Option<(State, f64)> {
        if x.layer == 0 || x.layer != z.layer || y.layer == x.layer { return None }
        let s = self.stay(x.layer, y, tok)?;
        let gain = (sc.through(x, y, z).cost(w) - sc.through(x, s, z).cost(w)) as f64;
        (gain > 0.0).then_some((s, gain))
    }
}

pub fn scorer(l: &Layout) -> Result<Scorer<'_>, String> {
    let mut act = vec![0];
    for (n, h) in l.holds.iter().enumerate().skip(1) {
        match h { Hold::Key(k) => act.push(*k), _ => return Err(format!("layer {n} has no hold key; write `layer {n} hold <key>` or run optimize")) }
    }
    Ok(Scorer { board: &l.board, act })
}

/// Full evaluation of a finished layout, on all recorded sequences.
pub fn evaluate(l: &Layout, st: &Stats, w: &Weights) -> Result<Report, String> {
    let sc = scorer(l)?;
    let f = Finder::new(l);
    let total = st.total().max(1e-9);
    let mut r = Report { t: Terms::default(), time: 0.0, comfort: 0.0, cost: 0.0, learn: 0.0, held_through: 0.0, finger: [0.0; 10], layer: vec![0.0; l.cells.len()], sfb_web: 0.0, missing: vec![] };
    let mut starts: HashMap<&str, f64> = st.uni.iter().map(|(k, v)| (k.as_str(), *v as f64)).collect();
    for ((_, b), c) in &st.bi { if let Some(x) = starts.get_mut(b.as_str()) { *x -= c.n as f64 } }
    let st_of: HashMap<&str, Option<State>> = st.uni.keys().map(|k| (k.as_str(), f.find(k))).collect();
    let get = |k: &str| st_of.get(k).copied().flatten();
    // f64 sums: millions of small counts
    let mut parts: Vec<(Terms, f64)> = vec![];
    for (tok, c) in &st.uni {
        let c = *c as f64 / total;
        let Some(s) = get(tok) else { r.missing.push((tok.clone(), c)); parts.push((Terms { missing: 1.0, ..Default::default() }, c)); continue };
        parts.push((sc.unary(s), c));
        parts.push((sc.start(s), starts[tok.as_str()].max(0.0) / total));
        r.finger[l.board.keys[s.key as usize].fid()] += c;
        r.layer[s.layer as usize] += c;
    }
    let (mut web, mut web_sf) = (0.0, 0.0);
    for ((a, b), c) in &st.bi {
        let c = c.n as f64 / total;
        match (get(a), get(b)) {
            (Some(x), Some(y)) => {
                parts.push((sc.pair(x, y), c));
                let plain = |t: &str, s: State| s.layer == 0 && s.mods & !keys::S == 0 && keys::parse_token(t).1.len() == 1 && !keys::parse_token(t).1.starts_with(|c: char| c.is_ascii_digit());
                if plain(a, x) && plain(b, y) {
                    web += c;
                    let fid = |s: State| l.board.keys[s.key as usize].fid();
                    if x.key != y.key && fid(x) == fid(y) { web_sf += c }
                }
            }
            (None, Some(y)) => parts.push((sc.start(y), c)),
            _ => {}
        }
    }
    for ((a, b, d), c) in &st.tri {
        let c = *c as f64 / total;
        let (Some(x), Some(z)) = (get(a), get(d)) else { continue };
        let Some(y) = get(b) else { parts.push((sc.skip(x, z), c)); continue };
        parts.push((sc.triple(x, y, z), c));
        if let Some((s, gain)) = f.hold_through(&sc, w, x, y, z, b) {
            parts.push((sc.through(x, s, z), c));
            parts.push((sc.through(x, y, z), -c));
            r.held_through += gain * c;
        }
    }
    // smallest first keeps rounding errors small
    parts.sort_by(|a, b| a.1.abs().total_cmp(&b.1.abs()));
    for (t, c) in &parts { r.t.add(t, *c) }
    for (a, b, dx, dy) in learn_pairs() {
        if let (Some(x), Some(y)) = (f.pos.get(a.as_str()), f.pos.get(b.as_str())) {
            r.learn += (learn_cost(&l.board, (x.0 as usize, x.1 as usize), (y.0 as usize, y.1 as usize), dx, dy) * w.learn) as f64;
        }
    }
    r.time = r.t.time(w) as f64;
    r.comfort = r.t.comfort(w) as f64;
    r.cost = r.t.cost(w) as f64;
    r.sfb_web = web_sf / f64::max(web, 1e-9) * 100.0;
    r.missing.sort_by(|a, b| b.1.total_cmp(&a.1));
    Ok(r)
}

/// Draws every weight at random from its plausible range. For each layout: how often it is the best
/// (%), and how much worse than the best it is on average (%).
pub fn robustness(rs: &[Report], w: &Weights, rounds: usize) -> Vec<(f64, f64)> {
    let (mut wins, mut loss) = (vec![0usize; rs.len()], vec![0.0; rs.len()]);
    let mut x = 88172645463325252u64;
    for _ in 0..rounds {
        let mut v = w.clone();
        for i in INFO {
            x ^= x << 13; x ^= x >> 7; x ^= x << 17;
            let u = (x >> 11) as f32 / (1u64 << 53) as f32;
            // a weight set by the user or by `fit` moves by its own relative spread
            let (d, c) = (i.default, w.get(i.name));
            let (lo, hi) = if c == d || d == 0.0 { (i.lo, i.hi) } else { (c * 0.8, c * 1.25) };
            v.set(i.name, lo + (hi - lo) * u);
        }
        let c: Vec<f64> = rs.iter().map(|r| r.t.cost(&v) as f64).collect();
        let best = (0..c.len()).min_by(|a, b| c[*a].total_cmp(&c[*b])).unwrap();
        wins[best] += 1;
        for i in 0..c.len() { loss[i] += (c[i] / c[best] - 1.0) * 100.0 }
    }
    wins.iter().zip(loss).map(|(n, l)| (*n as f64 / rounds as f64 * 100.0, l / rounds as f64)).collect()
}

/// Side-by-side table; percentages are relative to the first column.
pub fn table(names: &[String], rs: &[Report], w: &Weights) -> String {
    let mut o = format!("{:<40}", "");
    for n in names { o += &format!("{:>16}", n.chars().rev().take(15).collect::<Vec<_>>().into_iter().rev().collect::<String>()) }
    o.push('\n');
    let mut row = |name: &str, f: &dyn Fn(&Report) -> String| {
        o += &format!("{name:<40}");
        for r in rs { o += &format!("{:>16}", f(r)) }
        o.push('\n');
    };
    let p = |v: f32| format!("{:.2}", v * 100.0);
    let many = rs.len() > 1;
    row("TIME, extra ms per symbol", &|r| format!("{:.1}", r.time));
    if many { row("  estimated typing time vs the first", &|r| format!("{:+.1}%", ((w.base as f64 + r.time) / (w.base as f64 + rs[0].time) - 1.0) * 100.0)) }
    row("DISCOMFORT, points per symbol", &|r| format!("{:.2}", r.comfort));
    if many { row("  vs the first", &|r| format!("{:+.1}%", (r.comfort / rs[0].comfort - 1.0) * 100.0)) }
    row("BOTH, what the optimizer minimizes", &|r| format!("{:.2}", r.cost));
    if many {
        let win = robustness(rs, w, 4000);
        o += &format!("{:<40}", "best when weights vary, % of 4000 tries");
        for x in &win { o += &format!("{:>16}", format!("{:.0}%", x.0)) }
        o += &format!("\n{:<40}", "  worse than the best of these by");
        for x in &win { o += &format!("{:>16}", format!("{:.1}%", x.1)) }
        o.push('\n');
        let top = win.iter().map(|x| x.0).fold(0.0, f64::max);
        let mut c: Vec<f64> = rs.iter().map(|r| r.cost).collect();
        c.sort_by(f64::total_cmp);
        if top < 90.0 || c[1] / c[0] < 1.01 { o += "  -> TOO CLOSE TO CALL between the leaders: the evidence does not pick a single winner\n" }
    }
    let mut row = |name: &str, f: &dyn Fn(&Report) -> String| {
        o += &format!("{name:<40}");
        for r in rs { o += &format!("{:>16}", f(r)) }
        o.push('\n');
    };
    row("\nper 100 symbols, all real key presses:", &|_| String::new());
    row("Key presses", &|r| p(r.t.presses));
    row("Layer key presses", &|r| p(r.t.layer_enter));
    row("Modifier presses", &|r| p(r.t.mod_enter));
    row("Same finger in a row", &|r| p(r.t.same_finger));
    row("Same finger, one key between", &|r| p(r.t.sfs));
    row("Same hand, other finger", &|r| p(r.t.same_hand));
    row("Hand changes", &|r| p(r.t.alternate));
    row("Rows crossed on one hand", &|r| p(r.t.row));
    row("Sideways stretches", &|r| p(r.t.stretch));
    row("Scissors (two rows, neighbour fingers)", &|r| p(r.t.scissor));
    row("Redirects", &|r| p(r.t.redirect));
    row("Rolls inward / outward", &|r| format!("{:.1} / {:.1}", r.t.roll_in * 100.0, r.t.roll_out * 100.0));
    row("Finger conflicts", &|r| p(r.t.conflict));
    row("Cannot be typed", &|r| p(r.t.missing));
    row("\nother:", &|_| String::new());
    row("Same-finger %, as layout sites count it", &|r| format!("{:.2}", r.sfb_web));
    row("Key effort, points per symbol", &|r| format!("{:.2}", r.t.effort + r.t.thumb_effort));
    row("Left hand share, %", &|r| p(r.finger[..5].iter().sum::<f64>() as f32));
    for (i, f) in ["pinky", "ring", "middle", "index", "thumb"].iter().enumerate() {
        row(&format!("  {f} left / right, %"), &|r| format!("{:.1} / {:.1}", r.finger[i] * 100.0, r.finger[i + 5] * 100.0));
    }
    row("Symbols per layer, %", &|r| r.layer.iter().map(|x| format!("{:.0}", x * 100.0)).collect::<Vec<_>>().join("/"));
    row("Saved by keeping a layer key down, ms", &|r| format!("{:.2}", r.held_through));
    row("Broken groups (learnability), ms", &|r| format!("{:.2}", r.learn));
    o
}
