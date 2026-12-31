//! Simulated annealing over all layers at once. A symbol may sit on any open cell of any layer,
//! and shifted symbols may also stay off the layout and be typed as Shift + their base key.
use crate::data::Stats;
use crate::keys;
use crate::model::*;
use crate::score::*;
use std::collections::HashMap;

pub struct Options { pub seconds: f64, pub threads: usize, pub seed: u64, pub thumb_letters: bool, pub layer_letters: bool,
    /// layer keys may also type a symbol when tapped
    pub tap_hold: bool,
    /// iterated local search instead of annealing
    pub ils: bool,
    /// start from the given layout and move at most this many symbols
    pub budget: Option<usize> }

/// Search settings, found by comparing 16 to 32 runs per setting on English and on code.
/// Temperatures are shares of the cost of a typical worsening move.
const HOT: f64 = 0.3;
const COLD: f64 = HOT * 0.02;
/// Share of moves that swap two columns, and of the others that start on layer 0, where most typing happens.
const COLUMN_MOVES: f64 = 0.03;
const BASE_MOVES: f64 = 0.3;
/// With a budget, ms per symbol a moved key has to earn, so that none moves for nothing.
const MOVED: f64 = 0.02;
const POOL: u16 = u16::MAX;
const NONE: u16 = u16::MAX;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize { ((self.next() >> 32) * n as u64 >> 32) as usize }
    fn unit(&mut self) -> f64 { (self.next() >> 11) as f64 / (1u64 << 53) as f64 }
}

struct Tok { sym: u16, mods: u8 }

/// The data side: which symbols exist and how often sequences occur (independent of hold keys).
struct Problem<'a> {
    l: &'a Layout,
    w: &'a Weights,
    syms: Vec<String>,
    /// base symbol for shifted ones, else NONE
    base: Vec<u16>,
    /// the reverse: `1` -> `!`
    shifted: Vec<u16>,
    toks: Vec<Tok>,
    uni: Vec<(f32, f32)>, // weight, weight at sequence start
    /// a, b, weight, is_skip
    pairs: Vec<(u16, u16, f32, bool)>,
    tris: Vec<([u16; 3], f32)>,
    learn: Vec<(u16, u16, i32, i32)>,
    /// for each symbol: touched items by kind
    by_sym: Vec<Touch>,
    modsets: Vec<u8>,
    mod_ix: [u8; 16],
    nkeys: usize,
    letter: Vec<bool>,
}
#[derive(Default, Clone)]
struct Touch { toks: Vec<u32>, pairs: Vec<u32>, tris: Vec<u32>, learn: Vec<u32> }

/// Shares for keys that plain text cannot contain, used only when the data has no Backspace.
/// Backspace: 6.5% in a one-year Linux log (daniel.haxx.se, 2015). The others are guesses; people differ a lot.
const EDITING: &[(&str, f64)] = &[("bspc", 0.065), ("left", 0.008), ("right", 0.008), ("up", 0.01), ("down", 0.012), ("esc", 0.005),
    ("tab", 0.005), ("del", 0.002), ("home", 0.002), ("end", 0.003), ("pgup", 0.001), ("pgdn", 0.001)];

impl<'a> Problem<'a> {
    fn letter_ok(&self, s: u16, o: &Options) -> bool {
        let s = s as usize;
        (o.layer_letters || s < self.nkeys) && (o.thumb_letters || self.l.board.keys[s % self.nkeys].finger < 4)
    }
    fn new(l: &'a Layout, st: &Stats, w: &'a Weights) -> Result<Self, String> {
        let mut syms: Vec<String> = keys::default_symbols();
        let total = st.total().max(1e-9);
        for s in keys::OPTIONAL {
            if st.uni.iter().any(|(t, _)| keys::parse_token(t).1 == *s) || l.cells.iter().flatten().any(|c| c.sym() == Some(s)) { syms.push(s.to_string()) }
        }
        syms.retain(|s| !l.skip.contains(s));
        let ix: HashMap<&str, u16> = syms.iter().enumerate().map(|(i, s)| (s.as_str(), i as u16)).collect();
        let base: Vec<u16> = syms.iter().map(|s| keys::unshift(s).and_then(|u| ix.get(u.as_str()).copied()).unwrap_or(NONE)).collect();
        let mut shifted = vec![NONE; syms.len()];
        for (i, b) in base.iter().enumerate() { if *b != NONE { shifted[*b as usize] = i as u16 } }
        let (mut toks, mut uni, mut tix): (Vec<Tok>, Vec<(f32, f32)>, HashMap<&str, u16>) = (vec![], vec![], HashMap::new());
        for (t, c) in &st.uni {
            let (mods, s) = keys::parse_token(t);
            if let Some(&sym) = ix.get(s) { tix.insert(t, toks.len() as u16); toks.push(Tok { sym, mods }); let v = (*c as f64 / total) as f32; uni.push((v, v)) }
        }
        // Give every symbol a tiny weight so unused ones still land somewhere sensible.
        let plain = !st.uni.contains_key("bspc");
        for (i, s) in syms.iter().enumerate() {
            let e = if plain { EDITING.iter().find(|e| e.0 == s).map_or(0.0, |e| e.1) } else { 0.0 };
            let v = e.max(2e-5) as f32;
            toks.push(Tok { sym: i as u16, mods: 0 });
            uni.push((v, v));
        }
        let mut pairs = vec![];
        for ((a, b), c) in &st.bi {
            let v = (c.n as f64 / total) as f32;
            if let Some(&b) = tix.get(b.as_str()) { if let Some(&a) = tix.get(a.as_str()) { uni[b as usize].1 -= v; pairs.push((a, b, v, false)) } }
        }
        let mut skips: HashMap<(u16, u16), f64> = HashMap::new();
        let mut tris = vec![];
        for ((a, b, c), n) in &st.tri {
            if let (Some(&a), Some(&c)) = (tix.get(a.as_str()), tix.get(c.as_str())) {
                *skips.entry((a, c)).or_default() += *n as f64 / total;
                if let Some(&b) = tix.get(b.as_str()) { tris.push(([a, b, c], (*n as f64 / total) as f32)) }
            }
        }
        // The search keeps the most frequent sequences; the final report always uses everything.
        tris.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        tris.truncate(12000);
        // These carry their own skip cost, because it depends on the key in the middle.
        for ([a, _, c], v) in &tris { *skips.get_mut(&(*a, *c)).unwrap() -= *v as f64 }
        pairs.extend(skips.into_iter().filter(|s| s.1 > 1e-9).map(|((a, b), v)| (a, b, v as f32, true)));
        pairs.sort_by(|a, b| b.2.total_cmp(&a.2).then((a.0, a.1).cmp(&(b.0, b.1))));
        pairs.truncate(12000);
        let learn: Vec<_> = learn_pairs().iter().filter_map(|(a, b, x, y)| Some((*ix.get(a.as_str())?, *ix.get(b.as_str())?, *x, *y))).collect();
        let mut by_sym = vec![Touch::default(); syms.len()];
        for (i, t) in toks.iter().enumerate() { by_sym[t.sym as usize].toks.push(i as u32) }
        let uniq = |v: &[u16]| { let mut v = v.to_vec(); v.sort(); v.dedup(); v };
        for (i, p) in pairs.iter().enumerate() { for s in uniq(&[toks[p.0 as usize].sym, toks[p.1 as usize].sym]) { by_sym[s as usize].pairs.push(i as u32) } }
        for (i, t) in tris.iter().enumerate() { for s in uniq(&t.0.map(|t| toks[t as usize].sym)) { by_sym[s as usize].tris.push(i as u32) } }
        for (i, p) in learn.iter().enumerate() { by_sym[p.0 as usize].learn.push(i as u32); by_sym[p.1 as usize].learn.push(i as u32) }
        let mut modsets = vec![];
        for t in &toks {
            let extra = if base[t.sym as usize] != NONE { keys::S } else { 0 };
            for m in [t.mods, t.mods | extra] { if !modsets.contains(&m) { modsets.push(m) } }
        }
        let mut mod_ix = [0; 16];
        for (i, m) in modsets.iter().enumerate() { mod_ix[*m as usize] = i as u8 }
        let letter = syms.iter().map(|s| keys::is_letter(s)).collect();
        Ok(Problem { l, w, base, shifted, toks, uni, pairs, tris, learn, by_sym, modsets, mod_ix, nkeys: l.board.keys.len(), letter, syms })
    }
}

/// Costs precomputed for one choice of hold keys.
struct Tables { n: usize, uni: Vec<f32>, start: Vec<f32>, pair: Vec<f32>, skip: Vec<f32>, new_hold: Vec<bool>, fid: Vec<u8>, turn: Vec<f32>, nslots: usize, act: Vec<usize> }
impl Tables {
    fn new(p: &Problem, act: &[usize]) -> Tables {
        let sc = Scorer { board: &p.l.board, act: act.to_vec() };
        let nslots = p.nkeys * p.l.cells.len();
        let n = nslots * p.modsets.len();
        let st = |i: usize| State { layer: (i % nslots / p.nkeys) as u8, key: (i % nslots % p.nkeys) as u16, mods: p.modsets[i / nslots] };
        let mut t = Tables { n, uni: vec![], start: vec![], pair: Vec::with_capacity(n * n), skip: Vec::with_capacity(p.nkeys * p.nkeys), new_hold: Vec::with_capacity(n * n), fid: vec![], turn: vec![], nslots, act: act.to_vec() };
        for i in 0..n {
            t.uni.push(sc.unary(st(i)).cost(p.w));
            t.start.push(sc.start(st(i)).cost(p.w));
            for j in 0..n { t.pair.push(sc.pair(st(i), st(j)).cost(p.w)); t.new_hold.push(sc.new_hold(st(i), st(j))) }
        }
        for i in 0..p.nkeys { for j in 0..p.nkeys { t.skip.push(sc.skip(st(i), st(j)).cost(p.w)) } }
        t.fid = p.l.board.keys.iter().map(|k| k.fid() as u8).collect();
        // cost of three fingers in a row, indexed by their ids as a decimal number
        let c = [0.0, p.w.redirect, p.w.redirect + p.w.weak_redirect].map(|c| c * p.w.points_ms);
        t.turn = (0..1000).map(|i| c[redirect((i / 100) as u8, (i / 10 % 10) as u8, (i % 10) as u8)]).collect();
        t
    }
}

/// Current placement plus the cost of every sequence, so a move only recomputes what it touches.
struct Search<'a> {
    p: &'a Problem<'a>,
    t: &'a Tables,
    slot: Vec<u16>,       // symbol -> slot or POOL
    at: Vec<u16>,         // slot -> symbol or NONE
    open: Vec<u16>,       // slots that may change, layer 0 first
    base_open: usize,     // how many of them are on layer 0
    is_open: Vec<bool>,
    pool: Vec<u16>,       // symbols that may be off the layout
    state: Vec<u32>,      // token -> table index
    key: Vec<u16>,        // token -> key
    c_uni: Vec<f32>, c_pair: Vec<f32>, c_tri: Vec<f32>, c_learn: Vec<f32>,
    stamp: Vec<u32>, now: u32,
    /// new costs of the move being tried, written only if it is kept
    todo: Vec<(u8, u32, f32)>,
    /// symbol -> cost of all triples it is part of; no move can save more than that on triples
    tri_sum: Vec<f64>,
    /// With a budget: where every symbol was, and how many are somewhere else now.
    home: Vec<u16>, away: usize, budget: Option<usize>,
}

impl<'a> Search<'a> {
    fn new(p: &'a Problem<'a>, t: &'a Tables, o: &Options, rng: &mut Rng, keep_start: bool) -> Result<Self, String> {
        let ns = t.nslots;
        let mut slot = vec![POOL; p.syms.len()];
        let mut at = vec![NONE; ns];
        let mut open = vec![];
        let ix: HashMap<&str, usize> = p.syms.iter().enumerate().map(|(i, s)| (s.as_str(), i)).collect();
        for s in 0..ns {
            let (l, k) = (s / p.nkeys, s % p.nkeys);
            let c = &p.l.cells[l][k];
            let blocked = p.l.board.keys[k].nosym || (l > 0 && t.act[l] == k) || (l == 0 && !o.tap_hold && t.act[1..].contains(&k));
            if c.movable() && !blocked { open.push(s as u16) }
            if let Cell::Fixed(x) = c { if let Some(&i) = ix.get(x.as_str()) { if slot[i] == POOL { slot[i] = s as u16; at[s] = i as u16 } } }
        }
        let fixed: Vec<bool> = slot.iter().map(|s| *s != POOL).collect();
        if keep_start {
            for &s in &open {
                if let Cell::Free(x) = &p.l.cells[s as usize / p.nkeys][s as usize % p.nkeys] { if let Some(&i) = ix.get(x.as_str()) { if slot[i] == POOL { slot[i] = s; at[s as usize] = i as u16 } } }
            }
        }
        // Place the rest: letters first, then what has no Shift fallback, then shifted symbols if room is left.
        let mut todo: Vec<usize> = (0..p.syms.len()).filter(|i| slot[*i] == POOL && !(o.budget.is_some() && p.base[*i] != NONE)).collect();
        for i in (1..todo.len()).rev() { todo.swap(i, rng.below(i + 1)) }
        todo.sort_by_key(|i| if p.letter[*i] { 0 } else if p.base[*i] == NONE { 1 } else { 2 });
        let mut empty: Vec<u16> = open.iter().copied().filter(|s| at[*s as usize] == NONE).collect();
        for i in (1..empty.len()).rev() { empty.swap(i, rng.below(i + 1)) }
        let mut lost = vec![];
        for i in todo {
            let q = empty.iter().rposition(|s| !p.letter[i] || p.letter_ok(*s, o));
            match q { Some(q) => { let s = empty.swap_remove(q); slot[i] = s; at[s as usize] = i as u16 } None if p.base[i] != NONE => {} None => lost.push(p.syms[i].clone()) }
        }
        if !lost.is_empty() {
            return Err(format!("not enough open cells: no room for {}.\nAdd a layer, mark more cells `??`, or list symbols you don't need on a `skip` line.\nLetters only go on layer 0 and not on thumbs, unless you pass --layer-letters or --thumb-letters.", lost.join(" ")));
        }
        let pool = (0..p.syms.len()).filter(|i| p.base[*i] != NONE && !fixed[*i]).map(|i| i as u16).collect();
        let n = p.toks.len();
        let mut is_open = vec![false; ns];
        for &s in &open { is_open[s as usize] = true }
        let base_open = open.iter().filter(|s| (**s as usize) < p.nkeys).count();
        let home = slot.clone();
        let mut s = Search { p, t, home, away: 0, budget: o.budget, slot, at, open, base_open, is_open, pool, state: vec![0; n], key: vec![0; n], c_uni: vec![0.0; n], c_pair: vec![0.0; p.pairs.len()],
            c_tri: vec![0.0; p.tris.len()], c_learn: vec![0.0; p.learn.len()], stamp: vec![0; p.pairs.len().max(p.tris.len())], now: 0, todo: vec![], tri_sum: vec![] };
        for i in 0..n { s.resolve(i) }
        for i in 0..n { s.c_uni[i] = s.uni_cost(i) }
        for i in 0..p.pairs.len() { s.c_pair[i] = s.pair_cost(i) }
        for i in 0..p.tris.len() { s.c_tri[i] = s.tri_cost(i) }
        for i in 0..p.learn.len() { s.c_learn[i] = s.learn_cost(i) }
        s.sum_tris();
        Ok(s)
    }
    fn sum_tris(&mut self) { self.tri_sum = self.p.by_sym.iter().map(|t| t.tris.iter().map(|i| self.c_tri[*i as usize] as f64).sum()).collect() }
    fn total(&self) -> f64 { [&self.c_uni, &self.c_pair, &self.c_tri, &self.c_learn].iter().flat_map(|v| v.iter()).map(|x| *x as f64).sum::<f64>() + self.away as f64 * MOVED }
    fn resolve(&mut self, i: usize) {
        let t = &self.p.toks[i];
        let (mut s, mut m) = (self.slot[t.sym as usize], t.mods);
        if s == POOL { s = self.slot[self.p.base[t.sym as usize] as usize]; m |= keys::S }
        self.state[i] = self.p.mod_ix[m as usize] as u32 * self.t.nslots as u32 + s as u32;
        self.key[i] = s % self.p.nkeys as u16;
    }
    #[inline] fn uni_cost(&self, i: usize) -> f32 { let (a, b) = self.p.uni[i]; let s = self.state[i] as usize; a * self.t.uni[s] + b * self.t.start[s] }
    #[inline] fn pair_cost(&self, i: usize) -> f32 {
        let (a, b, v, skip) = self.p.pairs[i];
        let (a, b) = (a as usize, b as usize);
        v * if skip { self.t.skip[self.key[a] as usize * self.p.nkeys + self.key[b] as usize] } else { self.t.pair[self.state[a] as usize * self.t.n + self.state[b] as usize] }
    }
    #[inline] fn tri_cost(&self, i: usize) -> f32 {
        let (t, v) = self.p.tris[i];
        let s = t.map(|t| self.state[t as usize] as usize);
        if self.t.new_hold[s[0] * self.t.n + s[1]] || self.t.new_hold[s[1] * self.t.n + s[2]] { return 0.0 }
        let f = t.map(|t| self.t.fid[self.key[t as usize] as usize] as usize);
        v * (self.t.turn[f[0] * 100 + f[1] * 10 + f[2]] + self.t.skip[self.key[t[0] as usize] as usize * self.p.nkeys + self.key[t[2] as usize] as usize])
    }
    fn learn_cost(&self, i: usize) -> f32 {
        let (a, b, x, y) = self.p.learn[i];
        let (a, b) = (self.slot[a as usize], self.slot[b as usize]);
        if a == POOL || b == POOL { return if a == b { 0.0 } else { self.p.w.learn } }
        let nk = self.p.nkeys;
        self.p.w.learn * learn_cost(&self.p.l.board, (a as usize / nk, a as usize % nk), (b as usize / nk, b as usize % nk), x, y)
    }
    fn put(&mut self, sym: u16, s: u16) {
        if sym != NONE { self.slot[sym as usize] = s }
        if s != POOL { self.at[s as usize] = sym }
    }
    /// The moved symbols, and those typed as Shift + a moved one: `!` moves together with `1`.
    fn affected(&self, moved: &[u16]) -> Vec<u16> {
        let mut all: Vec<u16> = Vec::with_capacity(moved.len() * 2);
        for &m in moved.iter().filter(|m| **m != NONE) {
            all.push(m);
            let d = self.p.shifted[m as usize];
            if d != NONE && self.slot[d as usize] == POOL && !moved.contains(&d) { all.push(d) }
        }
        all
    }
    /// Change in cost after these symbols moved. The new costs wait in `todo` until `keep`.
    /// Stops early, returning infinity, once the change is certain to exceed `limit`.
    fn change(&mut self, all: &[u16], limit: f64) -> f64 {
        let p = self.p;
        self.todo.clear();
        let mut d = 0.0;
        for &m in all { for &i in &p.by_sym[m as usize].toks { self.resolve(i as usize) } }
        for &m in all { for &i in &p.by_sym[m as usize].toks {
            let (c, o) = (self.uni_cost(i as usize), self.c_uni[i as usize]);
            if c != o { d += (c - o) as f64; self.todo.push((0, i, c)) }
        } }
        for &m in all { for &i in &p.by_sym[m as usize].learn {
            // a pair with both ends moved is seen twice
            let (a, b) = (p.learn[i as usize].0, p.learn[i as usize].1);
            if m == b && all.contains(&a) { continue }
            let (c, o) = (self.learn_cost(i as usize), self.c_learn[i as usize]);
            if c != o { d += (c - o) as f64; self.todo.push((3, i, c)) }
        } }
        self.now += 1;
        for &m in all { for &i in &p.by_sym[m as usize].pairs {
            if std::mem::replace(&mut self.stamp[i as usize], self.now) == self.now { continue }
            let (c, o) = (self.pair_cost(i as usize), self.c_pair[i as usize]);
            if c != o { d += (c - o) as f64; self.todo.push((1, i, c)) }
        } }
        // Triples never cost less than nothing (unless the user likes redirects), so this is the most they can save.
        if p.w.redirect >= 0.0 && p.w.redirect + p.w.weak_redirect >= 0.0 && p.w.points_ms >= 0.0 && d - all.iter().map(|m| self.tri_sum[*m as usize]).sum::<f64>() > limit + 1e-6 { return f64::INFINITY }
        self.now += 1;
        for &m in all { for &i in &p.by_sym[m as usize].tris {
            if std::mem::replace(&mut self.stamp[i as usize], self.now) == self.now { continue }
            let (c, o) = (self.tri_cost(i as usize), self.c_tri[i as usize]);
            if c != o { d += (c - o) as f64; self.todo.push((2, i, c)) }
        } }
        d
    }
    fn keep(&mut self) {
        for (k, i, c) in self.todo.drain(..) {
            let i = i as usize;
            match k {
                0 => self.c_uni[i] = c,
                1 => self.c_pair[i] = c,
                2 => {
                    let d = (c - std::mem::replace(&mut self.c_tri[i], c)) as f64;
                    let s = self.p.tris[i].0.map(|t| self.p.toks[t as usize].sym as usize);
                    self.tri_sum[s[0]] += d;
                    if s[1] != s[0] { self.tri_sum[s[1]] += d }
                    if s[2] != s[0] && s[2] != s[1] { self.tri_sum[s[2]] += d }
                }
                _ => self.c_learn[i] = c,
            }
        }
    }
    fn fits(&self, sym: u16, s: u16, o: &Options) -> bool { sym == NONE || !self.p.letter[sym as usize] || self.p.letter_ok(s, o) }
    /// Swap contents of slots pairwise; `b` may be a pool symbol. Returns swaps to undo.
    fn apply(&mut self, mv: &Move) -> Vec<u16> {
        let mut moved = vec![];
        for &(a, b) in &mv.swaps {
            let (x, y) = (self.at[a as usize], self.at[b as usize]);
            self.put(x, b); self.put(y, a);
            moved.push(x); moved.push(y);
        }
        if let Some((s, sym)) = mv.pool {
            // the symbol on `s` (if any) goes off the layout, `sym` (if any) comes on
            let x = self.at[s as usize];
            if x != NONE { self.slot[x as usize] = POOL }
            self.at[s as usize] = NONE;
            self.put(sym, s);
            moved.push(x); moved.push(sym);
        }
        moved.sort(); moved.dedup();
        moved
    }
    fn unapply(&mut self, mv: &Move, old: u16) {
        if let Some((s, sym)) = mv.pool {
            if sym != NONE { self.slot[sym as usize] = POOL }
            self.at[s as usize] = NONE;
            self.put(old, s);
        }
        for &(a, b) in mv.swaps.iter().rev() { let (x, y) = (self.at[a as usize], self.at[b as usize]); self.put(x, b); self.put(y, a) }
    }
    /// Makes the move if it changes the cost by `limit` at most. Returns the change made.
    fn try_move(&mut self, mv: &Move, limit: f64) -> f64 { let d = self.attempt(mv, limit, true); if d <= limit { d } else { 0.0 } }
    /// What the move would cost, without making it.
    fn price(&mut self, mv: &Move) -> f64 { self.attempt(mv, f64::INFINITY, false) }
    fn attempt(&mut self, mv: &Move, limit: f64, make: bool) -> f64 {
        let old = mv.pool.map_or(NONE, |(s, _)| self.at[s as usize]);
        let before = self.away;
        let moved = self.apply(mv);
        if let Some(n) = self.budget {
            self.away = (0..self.slot.len()).filter(|s| self.slot[*s] != self.home[*s]).count();
            if self.away > n { self.unapply(mv, old); self.away = before; return f64::INFINITY }
        }
        let new_keys = (self.away as f64 - before as f64) * MOVED;
        let all = self.affected(&moved);
        let d = self.change(&all, limit - new_keys) + new_keys;
        if make && d <= limit { self.keep(); return d }
        self.away = before;
        self.unapply(mv, old);
        for m in self.affected(&moved) { for &i in &self.p.by_sym[m as usize].toks { self.resolve(i as usize) } }
        d
    }
    /// Swap what two columns hold on one layer, row by row: this changes fingers without breaking up
    /// a good set of letters, which single swaps can only do through many worse layouts.
    fn column_move(&mut self, rng: &mut Rng, o: &Options) -> Option<Move> {
        let keys = &self.p.l.board.keys;
        let nk = self.p.nkeys;
        let (a, b) = (self.open[rng.below(self.open.len())] as usize, self.open[rng.below(self.open.len())] as usize);
        let layer = a / nk;
        let (ka, kb) = (&keys[a % nk], &keys[b % nk]);
        if ka.col == kb.col || ka.finger == 4 || kb.finger == 4 { return None }
        let mut swaps = vec![];
        for (i, k) in keys.iter().enumerate().filter(|(_, k)| k.finger != 4 && k.col == ka.col) {
            let Some(j) = keys.iter().position(|q| q.finger != 4 && q.col == kb.col && q.row == k.row) else { continue };
            let (x, y) = ((layer * nk + i) as u16, (layer * nk + j) as u16);
            if !self.is_open[x as usize] || !self.is_open[y as usize] { continue }
            let (sx, sy) = (self.at[x as usize], self.at[y as usize]);
            if (sx != NONE || sy != NONE) && self.fits(sx, y, o) && self.fits(sy, x, o) { swaps.push((x, y)) }
        }
        (!swaps.is_empty()).then_some(Move { swaps, pool: None })
    }
    fn random_move(&mut self, rng: &mut Rng, o: &Options) -> Option<Move> {
        if self.open.is_empty() { return None }
        if self.budget.is_some() && self.away > 0 && rng.unit() < 0.4 {
            // Send a moved symbol home, or exchange the places of two moved ones. Without this a
            // spent budget blocks nearly every move.
            let far: Vec<usize> = (0..self.slot.len()).filter(|s| self.slot[*s] != self.home[*s]).collect();
            let x = far[rng.below(far.len())];
            let (from, y) = (self.slot[x], far[rng.below(far.len())]);
            let to = if rng.unit() < 0.5 { self.home[x] } else { self.slot[y] };
            if from == to { return None }
            // only what can be typed with Shift may leave the layout
            let may_go = |s: u16| s == NONE || self.p.base[s as usize] != NONE;
            if from == POOL { return may_go(self.at[to as usize]).then(|| Move { swaps: vec![], pool: Some((to, x as u16)) }) }
            if to == POOL { return may_go(x as u16).then(|| Move { swaps: vec![], pool: Some((from, NONE)) }) }
            return (self.fits(x as u16, to, o) && self.fits(self.at[to as usize], from, o)).then(|| Move { swaps: vec![(from, to)], pool: None });
        }
        if rng.unit() < COLUMN_MOVES { return self.column_move(rng, o) }
        let a = if self.base_open > 0 && rng.unit() < BASE_MOVES { self.open[rng.below(self.base_open)] } else { self.open[rng.below(self.open.len())] };
        let r = rng.below(100);
        let x = self.at[a as usize];
        if r < 12 && !self.pool.is_empty() {
            // bring a shifted symbol on, or send one off
            let removable = x == NONE || self.p.base[x as usize] != NONE;
            if !removable { return None }
            let sym = self.pool[rng.below(self.pool.len())];
            let sym = if self.slot[sym as usize] == POOL { sym } else { NONE };
            return (sym != NONE || x != NONE).then(|| Move { swaps: vec![], pool: Some((a, sym)) });
        }
        if r < 15 && !self.p.learn.is_empty() {
            // carry a whole group (number pad, arrows, brackets) somewhere else
            let l = self.p.learn[rng.below(self.p.learn.len())];
            let mut g = vec![l.0, l.1];
            let mut i = 0;
            while i < g.len() { for &j in &self.p.by_sym[g[i] as usize].learn { let q = self.p.learn[j as usize]; for s in [q.0, q.1] { if !g.contains(&s) { g.push(s) } } } i += 1 }
            let nk = self.p.nkeys;
            let anchor = self.slot[g[0] as usize];
            if anchor == POOL || anchor == a { return None }
            let (from, to) = (&self.p.l.board.keys[anchor as usize % nk], &self.p.l.board.keys[a as usize % nk]);
            let mut swaps = vec![];
            let mut used = vec![];
            for s in g {
                let sl = self.slot[s as usize];
                if sl == POOL || sl as usize / nk != anchor as usize / nk { continue }
                let k = &self.p.l.board.keys[sl as usize % nk];
                let (r, c) = (k.row + to.row - from.row, k.col + to.col - from.col);
                let j = self.p.l.board.keys.iter().position(|q| q.row == r && q.col == c)?;
                let t = (a as usize / nk * nk + j) as u16;
                if used.contains(&sl) || used.contains(&t) || !self.open.contains(&t) || !self.open.contains(&sl) { return None }
                if !self.fits(self.at[t as usize], sl, o) || !self.fits(s, t, o) { return None }
                used.push(sl); used.push(t);
                swaps.push((sl, t));
            }
            return Some(Move { swaps, pool: None });
        }
        let b = self.open[rng.below(self.open.len())];
        let y = self.at[b as usize];
        (a != b && (x != NONE || y != NONE) && self.fits(x, b, o) && self.fits(y, a, o)).then(|| Move { swaps: vec![(a, b)], pool: None })
    }
    fn anneal(&mut self, moves: u64, rng: &mut Rng, o: &Options) -> f64 {
        // Start temperature: typical size of a worsening move.
        let (mut up, mut n) = (0.0, 0);
        for _ in 0..500 { if let Some(m) = self.random_move(rng, o) { let d = self.price(&m); if d > 0.0 && d.is_finite() { up += d; n += 1 } } }
        let t0 = (up / n.max(1) as f64 * HOT).max(1e-9);
        let mut cost = self.total();
        let mut best = (cost, self.slot.clone());
        for i in 0..moves {
            let temp = t0 * (COLD / HOT).powf(i as f64 / moves as f64);
            let Some(m) = self.random_move(rng, o) else { continue };
            let u = rng.unit();
            cost += self.try_move(&m, -temp * u.ln());
            if cost < best.0 - 1e-9 { best.0 = cost; best.1.copy_from_slice(&self.slot) }
        }
        self.restore(&best.1);
        // Finish with every single swap until none helps.
        loop {
            let mut gain = 0.0;
            for i in 0..self.open.len() {
                for j in 0..i {
                    let (a, b) = (self.open[i], self.open[j]);
                    let (x, y) = (self.at[a as usize], self.at[b as usize]);
                    if (x == NONE && y == NONE) || !self.fits(x, b, o) || !self.fits(y, a, o) { continue }
                    gain += self.try_move(&Move { swaps: vec![(a, b)], pool: None }, -1e-5);
                }
            }
            if gain > -1e-5 { break }
        }
        self.total()
    }
    /// Oxeylyzer's method: improve until no single change helps, shake with 5 random moves, repeat.
    fn climb(&mut self, moves: u64, rng: &mut Rng, o: &Options) -> f64 {
        let mut left = moves as i64;
        let mut order: Vec<(u16, u16)> = (0..self.open.len()).flat_map(|i| (0..i).map(move |j| (i, j))).map(|(i, j)| (self.open[i], self.open[j])).collect();
        let mut best = (f64::MAX, self.slot.clone());
        while left > 0 {
            for i in (1..order.len()).rev() { order.swap(i, rng.below(i + 1)) }
            loop {
                let mut gain = 0.0;
                for &(a, b) in &order {
                    let (x, y) = (self.at[a as usize], self.at[b as usize]);
                    if (x == NONE && y == NONE) || !self.fits(x, b, o) || !self.fits(y, a, o) { continue }
                    left -= 1;
                    gain += self.try_move(&Move { swaps: vec![(a, b)], pool: None }, -1e-5);
                }
                for i in 0..self.open.len() {
                    let a = self.open[i];
                    let x = self.at[a as usize];
                    if x == NONE {
                        for j in 0..self.pool.len() {
                            let y = self.pool[j];
                            if self.slot[y as usize] != POOL { continue }
                            left -= 1;
                            let d = self.try_move(&Move { swaps: vec![], pool: Some((a, y)) }, -1e-5);
                            if d < 0.0 { gain += d; break }
                        }
                    } else if self.p.base[x as usize] != NONE { left -= 1; gain += self.try_move(&Move { swaps: vec![], pool: Some((a, NONE)) }, -1e-5) }
                }
                if gain > -1e-5 || left <= 0 { break }
            }
            let c = self.total();
            if c < best.0 { best = (c, self.slot.clone()) } else { self.restore(&best.1) }
            if left > 0 { let mut k = 0; while k < 5 { if let Some(m) = self.random_move(rng, o) { self.try_move(&m, f64::INFINITY); k += 1 } } }
        }
        self.restore(&best.1);
        self.total()
    }
    fn restore(&mut self, slots: &[u16]) {
        for &s in &self.open { self.at[s as usize] = NONE }
        self.slot.copy_from_slice(slots);
        for (i, s) in slots.iter().enumerate() { if *s != POOL { self.at[*s as usize] = i as u16 } }
        if self.budget.is_some() { self.away = slots.iter().zip(&self.home).filter(|(a, b)| a != b).count() }
        let all: Vec<u16> = (0..slots.len() as u16).collect();
        self.change(&all, f64::INFINITY);
        self.keep();
        self.sum_tris();
    }
    fn layout(&self) -> Layout {
        let mut l = self.p.l.clone();
        for n in 1..l.holds.len() { l.holds[n] = Hold::Key(self.t.act[n]) }
        for &s in &self.open {
            let c = &mut l.cells[s as usize / self.p.nkeys][s as usize % self.p.nkeys];
            *c = match self.at[s as usize] { NONE => Cell::Closed, x => Cell::Fixed(self.p.syms[x as usize].clone()) };
        }
        for c in l.cells.iter_mut().flatten() { if c.movable() { *c = Cell::Closed } }
        l
    }
}
struct Move { swaps: Vec<(u16, u16)>, pool: Option<(u16, u16)> }

/// All sensible ways to choose hold keys for the `hold auto` layers.
fn hold_choices(l: &Layout, tap_hold: bool) -> Vec<Vec<usize>> {
    let thumbs: Vec<usize> = (0..l.board.keys.len()).filter(|k| l.board.keys[*k].layer_ok).collect();
    let mut out = vec![vec![0]];
    // Two auto layers without fixed cells are interchangeable, so only try them in one order.
    let blank = |n: usize| l.cells[n].iter().all(|c| !matches!(c, Cell::Fixed(_)));
    for n in 1..l.holds.len() {
        let mut next = vec![];
        for o in out {
            let taken: Vec<usize> = l.holds.iter().filter_map(|h| if let Hold::Key(k) = h { Some(*k) } else { None }).chain(o[1..].iter().copied()).collect();
            let c: Vec<usize> = match l.holds[n] {
                Hold::Key(k) => vec![k],
                _ => thumbs.iter().copied().filter(|k| !taken.contains(k) && !matches!(l.cells[n][*k], Cell::Fixed(_)) && (tap_hold || !matches!(l.cells[0][*k], Cell::Fixed(_)))
                    && !(1..n).any(|m| l.holds[m] == Hold::Auto && blank(m) && blank(n) && l.cells[m] == l.cells[n] && o[m] > *k)).collect(),
            };
            for k in c { let mut v = o.clone(); v.push(k); next.push(v) }
        }
        out = next;
    }
    out
}

/// Returns the best layout and a line per finalist.
pub fn optimize(l: &Layout, st: &Stats, w: &Weights, o: &Options) -> Result<(Layout, Vec<String>, usize), String> {
    let p = Problem::new(l, st, w)?;
    let choices = hold_choices(l, o.tap_hold);
    if choices.is_empty() { return Err("no way to give every layer its own hold key".into()) }
    let clock = std::time::Instant::now();
    let names = |c: &[usize]| c[1..].iter().map(|k| l.board.keys[*k].id.as_str()).collect::<Vec<_>>().join("+");
    // Measure speed once, then split the time: 40% to compare hold keys, 60% on the best few.
    let t = Tables::new(&p, &choices[0]);
    let mut rng = Rng(o.seed);
    let mut s = Search::new(&p, &t, o, &mut rng, true)?;
    let c = std::time::Instant::now();
    for i in 0..30_000 { if let Some(m) = s.random_move(&mut rng, o) { let u = rng.unit(); s.try_move(&m, if i < 2000 && u < 0.5 { f64::INFINITY } else { 0.0 }); } }
    let rate = 30_000.0 / c.elapsed().as_secs_f64();
    drop(s);
    eprintln!("{} symbols, {} ways to choose the layer keys, about {:.0}k moves/s per thread", p.syms.len(), choices.len(), rate / 1000.0);
    // The first guess is for one busy thread; every round corrects it for the next.
    let rate = std::cell::Cell::new(rate);
    let round = |jobs: &[(usize, u64)], secs: f64| -> Vec<(f64, usize, Layout)> {
        // every thread does this many jobs one after the other
        let turns = jobs.len().div_ceil(o.threads) as f64;
        let moves = ((secs * rate.get() / turns) as u64).max(20_000);
        let begin = std::time::Instant::now();
        let next = std::sync::atomic::AtomicUsize::new(0);
        let out = std::sync::Mutex::new(vec![]);
        std::thread::scope(|sc| {
            for _ in 0..o.threads.min(jobs.len()) {
                sc.spawn(|| loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(&(c, seed)) = jobs.get(i) else { break };
                    let t = Tables::new(&p, &choices[c]);
                    let mut rng = Rng(seed);
                    if let Ok(mut s) = Search::new(&p, &t, o, &mut rng, false) {
                        let v = if o.ils { s.climb(moves, &mut rng, o) } else { s.anneal(moves, &mut rng, o) };
                        out.lock().unwrap().push((v, c, s.layout()));
                    }
                });
            }
        });
        rate.set(moves as f64 * turns / begin.elapsed().as_secs_f64());
        let mut v = out.into_inner().unwrap();
        v.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        v
    };
    let seed = |i: usize| o.seed.wrapping_mul(1_000_003).wrapping_add(i as u64);
    // Each round has as many runs as keeps all threads busy, shared by the choices still in the race.
    let jobs = |fin: &[usize], min: usize, first: usize| -> Vec<(usize, u64)> {
        let n = fin.len().max(min).div_ceil(o.threads) * o.threads;
        (0..n).map(|i| (fin[i % fin.len()], seed(first + i))).collect()
    };
    let mut fin: Vec<usize> = (0..choices.len()).collect();
    let mut all: Vec<(f64, usize, Layout)> = vec![];
    // Halving: a quarter of the time on all choices, a quarter on the best third, the rest on the best two.
    for (n, keep) in [choices.len().div_ceil(3).max(3), 2].into_iter().enumerate() {
        if fin.len() <= keep { continue }
        all.extend(round(&jobs(&fin, 0, n * 1000), o.seconds * 0.25));
        all.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        fin.clear();
        for x in &all { if fin.len() < keep && !fin.contains(&x.1) { fin.push(x.1) } }
        eprintln!("layer keys compared after {:.0}s, best: {}", clock.elapsed().as_secs_f64(), fin.iter().map(|c| names(&choices[*c])).collect::<Vec<_>>().join(", "));
    }
    let left = (o.seconds - clock.elapsed().as_secs_f64()).max(0.2);
    let mut r = round(&jobs(&fin, 4.max(o.threads * 2), 2000), left);
    // an earlier, shorter run may have been lucky
    if !all.is_empty() && r.first().is_none_or(|x| all[0].0 < x.0) { r.insert(0, all.swap_remove(0)) }
    if r.is_empty() { return Err("no valid arrangement found".into()) }
    let log = r.iter().map(|x| format!("{:.4}  hold {}", x.0, if l.holds.len() > 1 { names(&choices[x.1]) } else { "-".into() })).collect();
    let near = r.iter().filter(|x| x.0 <= r[0].0 * 1.01).count();
    Ok((r.swap_remove(0).2, log, near))
}

pub struct Step {
    pub layout: Layout,
    /// symbol, old key, new key; `-` when it had no key of its own
    pub moved: Vec<(String, String, String)>,
}

/// Where a symbol sits, readable: `L21`, or `1:L21` on layer 1.
fn place(l: &Layout, sym: &str) -> String {
    l.cells.iter().enumerate().find_map(|(n, c)| c.iter().position(|c| c.sym() == Some(sym)).map(|k| match n { 0 => l.board.keys[k].id.clone(), n => format!("{n}:{}", l.board.keys[k].id) })).unwrap_or("-".into())
}

/// Lets the optimizer move every symbol of a finished layout, and leaves out what it cannot type.
pub fn loosen(l: &Layout) -> Layout {
    let mut o = l.clone();
    let has = |s: &str| l.cells.iter().flatten().any(|c| c.sym() == Some(s));
    for s in keys::default_symbols() { if !has(&s) && !keys::unshift(&s).is_some_and(|u| has(&u)) { o.skip.push(s) } }
    let mut seen = vec![];
    for c in o.cells.iter_mut().flatten() {
        // copies stay where they are
        if let Cell::Fixed(s) = c { if !seen.contains(s) { seen.push(s.clone()); *c = Cell::Free(s.clone()) } }
    }
    o
}

/// Improves a finished layout in steps of at most `size` moved symbols. What moved once stays
/// there in later steps, so nothing has to be learned twice.
pub fn plan(l: &Layout, st: &Stats, w: &Weights, o: &Options, size: usize, count: usize) -> Result<Vec<Step>, String> {
    let mut cur = loosen(l);
    let act = scorer(l)?.act;
    let mut done: Vec<String> = vec![];
    let mut out: Vec<Step> = vec![];
    for n in 0..count {
        let p = Problem::new(&cur, st, w)?;
        let t = Tables::new(&p, &act);
        let o = Options { budget: Some(size), ..*o };
        let clock = std::time::Instant::now();
        let best = std::thread::scope(|sc| {
            let runs: Vec<_> = (0..o.threads).map(|i| { let (p, t, o) = (&p, &t, &o); sc.spawn(move || {
                let mut rng = Rng(o.seed.wrapping_mul(1_000_003).wrapping_add((n * 1000 + i) as u64));
                let mut best: Option<(f64, Layout)> = None;
                while best.is_none() || clock.elapsed().as_secs_f64() < o.seconds / count as f64 {
                    let mut s = match Search::new(p, t, o, &mut rng, true) { Ok(s) => s, Err(e) => return Err(e) };
                    let c = s.anneal(60_000, &mut rng, o);
                    if best.as_ref().is_none_or(|b| c < b.0) { best = Some((c, s.layout())) }
                }
                Ok(best.unwrap())
            }) }).collect();
            runs.into_iter().map(|r| r.join().unwrap()).collect::<Result<Vec<_>, _>>()
        })?.into_iter().min_by(|a, b| a.0.total_cmp(&b.0)).unwrap().1;
        let mut syms: Vec<&str> = best.cells.iter().flatten().chain(cur.cells.iter().flatten()).filter_map(|c| c.sym()).collect();
        syms.sort(); syms.dedup();
        let moved: Vec<_> = syms.into_iter().map(|s| (s.to_string(), place(&cur, s), place(&best, s))).filter(|m| m.1 != m.2).collect();
        if moved.is_empty() { break }
        done.extend(moved.iter().map(|m| m.0.clone()));
        for (c, b) in cur.cells.iter_mut().flatten().zip(best.cells.iter().flatten()) {
            if c.movable() || matches!(b, Cell::Fixed(_)) { *c = match b.sym() { None => Cell::Open, Some(s) if done.iter().any(|d| d == s) || !c.movable() => Cell::Fixed(s.into()), Some(s) => Cell::Free(s.into()) } }
        }
        let mut layout = best;
        layout.skip = l.skip.clone();
        out.push(Step { layout, moved });
    }
    Ok(out)
}

/// Adds up to `max` copies of symbols on empty keys of higher layers, best first, each worth at
/// least `min` ms per symbol. Returns the layout and for each copy: symbol, layer, key, gain.
pub fn copies(l: &Layout, st: &Stats, w: &Weights, max: usize, min: f64) -> Result<(Layout, Vec<(String, usize, usize, f64)>), String> {
    let sc = scorer(l)?;
    let total = st.total().max(1e-9);
    let mut cur = l.clone();
    let mut out = vec![];
    // One key between two of the same layer: only there a copy saves the layer key.
    let f = Finder::new(l);
    let mut spots: Vec<(State, State, State, &str, f64)> = st.tri.iter().filter_map(|((a, b, c), n)| {
        let (x, y, z) = (f.find(a)?, f.find(b)?, f.find(c)?);
        (x.layer > 0 && x.layer == z.layer && y.layer < x.layer).then_some((x, y, z, b.as_str(), n / total))
    }).collect();
    spots.sort_by(|a, b| b.4.total_cmp(&a.4).then(a.3.cmp(b.3)));
    let saved = |l: &Layout, n: usize| -> f64 { let f = Finder::new(l); spots.iter().filter(|s| s.0.layer as usize == n).filter_map(|(x, y, z, t, c)| Some(f.hold_through(&sc, w, *x, *y, *z, t)?.1 * c)).sum() };
    while out.len() < max {
        let mut best: Option<(f64, usize, usize, String)> = None;
        for n in 1..cur.cells.len() {
            let now = saved(&cur, n);
            let mut often: HashMap<&str, f64> = HashMap::new();
            for s in spots.iter().filter(|s| s.0.layer as usize == n) {
                let sym = keys::parse_token(s.3).1;
                if cur.cells.iter().flatten().any(|c| c.sym() == Some(sym)) && !cur.cells[n].iter().any(|c| c.sym() == Some(sym)) { *often.entry(sym).or_default() += s.4 }
            }
            let mut often: Vec<_> = often.into_iter().collect();
            often.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(b.0)));
            for (sym, _) in often.into_iter().take(12) {
                for k in 0..cur.board.keys.len() {
                    if cur.cells[n][k] != Cell::Closed || cur.board.keys[k].nosym || cur.holds[n] == Hold::Key(k) { continue }
                    let mut t = cur.clone();
                    t.cells[n][k] = Cell::Fixed(sym.into());
                    let gain = saved(&t, n) - now;
                    if gain >= min && best.as_ref().is_none_or(|b| gain > b.0) { best = Some((gain, n, k, sym.into())) }
                }
            }
        }
        let Some((gain, n, k, sym)) = best else { break };
        cur.cells[n][k] = Cell::Fixed(sym.clone());
        out.push((sym, n, k, gain));
    }
    Ok((cur, out))
}

#[cfg(test)]
mod tests {
    use super::*;
    const TEXT: &str = "fn main() { let x = [1, 2, 3]; println!(\"{}\", x[0] + 42); }\nThe quick brown fox jumps over the lazy dog; It's 100% fine & (mostly) done.\nif a != b || c <= d { return Some(&v[..n]) }\n";
    fn data() -> Stats {
        let mut s = Stats::default();
        s.import_text(&TEXT.repeat(3));
        for t in ["C-c", "C-v", "C-S-left", "left", "down", "bspc", "bspc", "A-tab"] { *s.uni.entry(t.into()).or_default() += 9.0 }
        s.bi.insert(("C-c".into(), "down".into()), crate::data::Pair { n: 5.0, ..Default::default() });
        s.bi.insert(("down".into(), "C-v".into()), crate::data::Pair { n: 5.0, ..Default::default() });
        s
    }
    fn open(layers: usize) -> Layout {
        let mut t = String::from("board split36\n");
        for n in 0..layers { t += &format!("layer {n} free\n{}\n", "?? ".repeat(36)) }
        Layout::parse(&t).unwrap()
    }
    const O: Options = Options { seconds: 0.5, threads: 2, seed: 1, thumb_letters: false, layer_letters: false, tap_hold: true, ils: false, budget: None };

    #[test]
    fn incremental_cost_matches_full_recount() {
        let (l, st, w) = (open(3), data(), Weights::default());
        let p = Problem::new(&l, &st, &w).unwrap();
        let t = Tables::new(&p, &hold_choices(&l, true)[4]);
        let mut rng = Rng(7);
        let mut s = Search::new(&p, &t, &O, &mut rng, false).unwrap();
        let mut c = s.total();
        for i in 0..20_000 {
            if let Some(m) = s.random_move(&mut rng, &O) { let u = rng.unit(); c += s.try_move(&m, if u < 0.5 { f64::INFINITY } else { 0.0 }) }
            if i % 1000 == 0 {
                for i in 0..p.toks.len() { let old = (s.state[i], s.key[i]); s.resolve(i); assert_eq!(old, (s.state[i], s.key[i])) }
                let full: f64 = (0..p.toks.len()).map(|i| s.uni_cost(i) as f64).chain((0..p.pairs.len()).map(|i| s.pair_cost(i) as f64))
                    .chain((0..p.tris.len()).map(|i| s.tri_cost(i) as f64)).chain((0..p.learn.len()).map(|i| s.learn_cost(i) as f64)).sum();
                assert!((full - c).abs() < 1e-2, "step {i}: {full} vs {c}");
                for (x, sl) in s.slot.iter().enumerate() { if *sl == POOL { assert!(p.base[x] != NONE) } else { assert_eq!(s.at[*sl as usize] as usize, x) } }
            }
        }
    }
    #[test]
    fn search_cost_matches_report() {
        let (l, st, w) = (open(3), data(), Weights::default());
        let mut p = Problem::new(&l, &st, &w).unwrap();
        for (i, u) in p.uni.iter_mut().enumerate() { if i >= p.toks.len() - p.syms.len() { *u = (0.0, 0.0) } } // drop filler weights
        let t = Tables::new(&p, &hold_choices(&l, true)[2]);
        let mut rng = Rng(3);
        let mut s = Search::new(&p, &t, &O, &mut rng, false).unwrap();
        s.anneal(5000, &mut rng, &O);
        let r = evaluate(&s.layout(), &st, &w).unwrap();
        let learn: f64 = s.c_learn.iter().map(|x| *x as f64).sum();
        assert!((r.cost + r.held_through - (s.total() - learn)).abs() < 1e-2, "{} vs {}", r.cost, s.total() - learn);
        assert!(r.missing.is_empty());
    }
    #[test]
    fn plan_moves_few_keys_and_none_twice() {
        let l = Layout::parse(include_str!("../layouts/split36-qwerty.txt")).unwrap();
        let (st, w) = (data(), Weights::default());
        let steps = plan(&l, &st, &w, &O, 4, 3).unwrap();
        assert_eq!(steps.len(), 3);
        let (mut before, mut cost, mut seen) = (l.clone(), evaluate(&l, &st, &w).unwrap().cost, vec![]);
        for s in &steps {
            assert!(!s.moved.is_empty() && s.moved.len() <= 4, "{:?}", s.moved);
            for m in &s.moved { assert!(!seen.contains(&m.0), "{} moved twice", m.0); seen.push(m.0.clone()) }
            // nothing else changed, nothing got lost
            for sym in before.cells.iter().flatten().filter_map(|c| c.sym()) {
                assert!(s.moved.iter().any(|m| m.0 == sym) || place(&before, sym) == place(&s.layout, sym), "{sym}");
            }
            let r = evaluate(&s.layout, &st, &w).unwrap();
            assert!(r.cost < cost, "{} is not better than {cost}", r.cost);
            assert_eq!(r.missing.len(), evaluate(&l, &st, &w).unwrap().missing.len());
            Layout::parse(&s.layout.render()).unwrap();
            cost = r.cost; before = s.layout.clone();
        }
    }
    #[test]
    fn copies_save_what_they_promise() {
        let mut st = Stats::default();
        st.import_text(&"pi is 3.14159, 2.5 and 10.25; also 1.5 1.5 2 0 1 7\n".repeat(5));
        let w = Weights::default();
        let mut l = Layout::parse(include_str!("../layouts/split36-qwerty.txt")).unwrap();
        // no way through for the dot
        let dot = l.cells[0].iter().position(|c| c.sym() == Some(".")).unwrap();
        let n = l.cells.iter().position(|c| c.iter().any(|c| c.sym() == Some("1"))).unwrap();
        if l.cells[n][dot] == Cell::Closed { let k = l.cells[n].iter().position(|c| c.sym() == Some("1")).unwrap(); l.cells[n].swap(dot, k) }
        let before = evaluate(&l, &st, &w).unwrap().cost;
        let (c, added) = copies(&l, &st, &w, 3, 0.001).unwrap();
        assert!(added.iter().any(|a| a.0 == "."), "{added:?}");
        let gain = before - evaluate(&c, &st, &w).unwrap().cost;
        assert!((gain - added.iter().map(|a| a.3).sum::<f64>()).abs() < 1e-3, "{gain} {added:?}");
        Layout::parse(&c.render()).unwrap();
        // a wish may hold copies too
        let (b, ..) = optimize(&c, &st, &w, &O).unwrap();
        assert_eq!(b.cells, c.cells);
    }
    #[test]
    fn respects_the_wanted_layout() {
        let base = "q w f p b j l u y ;\na r s t g m n e i o\nz x c d v k h , . /\nesc spc tab ent bspc '\n";
        let row = "?? ".repeat(29);
        let l = Layout::parse(&format!("board split36\nskip f1 f2 f3 f4 f5 f6 f7 f8 f9 f10 f11 f12\nlayer 0\n{base}layer 1 hold LT1\n@ {row} -- -- -- -- -- --\nlayer 2 hold auto free\n@left {row} -- -- -- -- -- --\n")).unwrap();
        let (b, ..) = optimize(&l, &data(), &Weights::default(), &O).unwrap();
        assert_eq!(b.cells[0], l.cells[0]);
        assert_eq!(b.cells[1][0], Cell::Fixed("@".into()));
        assert_eq!(b.cells[2][0], Cell::Fixed("left".into()));
        assert_eq!(b.holds[1], l.holds[1]);
        assert!(b.cells[2][30..].iter().all(|c| *c == Cell::Closed));
        assert!(!b.render().contains("f12\n") || b.render().contains("skip"));
        Layout::parse(&b.render()).unwrap();
        assert!(evaluate(&b, &data(), &Weights::default()).unwrap().missing.is_empty());
        let tight = Layout::parse(&format!("board split36\nlayer 0\n{base}")).unwrap();
        assert!(optimize(&tight, &data(), &Weights::default(), &O).err().unwrap().contains("no room"));
    }
}
