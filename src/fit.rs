//! Learns the time weights from your own recording and the layout you used while recording.
//!
//! Every pair of keys has a median time and a description in the scorer's own terms (same hand,
//! rows, same finger, layer entered, ...). A regression finds what each term costs you. It starts
//! from the published values and moves away only as far as your data supports (Bayesian linear
//! regression), and it accounts for common pairs being faster.
use crate::data::Stats;
use crate::model::*;
use crate::score::*;

/// Name, how far from the published value we would believe without data (standard deviation, ms).
const TERMS: [(&str, f64); 7] = [("same_hand", 20.0), ("row", 12.0), ("same_finger", 30.0), ("same_finger_far", 15.0), ("repeat", 40.0), ("layer_enter", 80.0), ("mod_enter", 80.0)];
/// Things that slow typing down whatever the layout is. Without them their time would be blamed on
/// the layer keys and Shift, because most symbols sit there. Starting a word is slower in every
/// typing study that looks at it (word initiation effect); the sizes are learned, starting from 0.
const HABITS: [&str; 3] = ["first key of a word", "digit or symbol", "editing key"];
const HABIT_SD: f64 = 60.0;
fn habits(a: &str, b: &str) -> [bool; 3] {
    let gap = |t: &str| matches!(t, "spc" | "ent" | "tab");
    let sym = crate::keys::parse_token(b).1;
    let text = sym.chars().count() == 1;
    [gap(a) && !gap(b), text && !crate::keys::is_letter(sym), !text && !gap(sym)]
}
const H: usize = TERMS.len();
const N: usize = H + HABITS.len() + 2; // plus base time and pair frequency

pub struct Learned { pub name: &'static str, pub before: f64, pub value: f64, pub sd: f64, pub presses: f64 }
pub struct Fit { pub terms: Vec<Learned>,
    /// name, extra ms, standard deviation
    pub habits: Vec<(&'static str, f64, f64)>,
    pub base: f64, pub frequency: f64, pub pairs: usize, pub error: f64, pub plain_error: f64 }

pub fn fit(st: &Stats, l: &Layout, w: &Weights) -> Result<Fit, String> {
    let (sc, f) = (scorer(l)?, Finder::new(l));
    let total: f64 = st.bi.values().map(|p| p.n as f64).sum();
    let mut rows: Vec<([f64; N], f64, f64)> = vec![];
    let mut presses = [0.0f64; TERMS.len()];
    for ((a, b), p) in &st.bi {
        let n = p.timed();
        if n < 5.0 { continue }
        let (Some(x), Some(y), Some(ms)) = (f.find(a), f.find(b), p.median()) else { continue };
        let t = sc.pair(x, y);
        let v = [t.same_hand, t.row, t.same_finger, t.same_finger_far, t.repeat, t.layer_enter, t.mod_enter];
        let mut r = [0.0; N];
        for i in 0..v.len() { r[i] = v[i] as f64; if v[i] > 0.0 { presses[i] += n } }
        for (i, h) in habits(a, b).into_iter().enumerate() { r[H + i] = h as u8 as f64 }
        r[N - 2] = 1.0;
        r[N - 1] = (p.n as f64 / total * 1000.0).ln();
        // A pair's own habits do not average out, so very common pairs do not count without limit.
        rows.push((r, ms, 1.0 / (1.0 / n as f64 + 1.0 / 30.0)));
    }
    if rows.len() < 60 { return Err(format!("only {} pairs were timed at least 5 times; record more first (60 needed, some thousand keys)", rows.len())) }
    let mut mean = [0.0; N];
    let mut prec = [1e-9; N];
    for (i, (n, sd)) in TERMS.iter().enumerate() { mean[i] = w.get(n) as f64; prec[i] = 1.0 / (sd * sd) }
    for p in &mut prec[H..H + HABITS.len()] { *p = 1.0 / (HABIT_SD * HABIT_SD) }
    let wsum: f64 = rows.iter().map(|r| r.2).sum();
    let mut var = 900.0; // noise of one timed press, re-estimated below
    let mut sol = ([0.0; N], [[0.0; N]; N]);
    for _ in 0..20 {
        let mut a = [[0.0; N]; N];
        let mut b = [0.0; N];
        for i in 0..N { a[i][i] = prec[i]; b[i] = prec[i] * mean[i] }
        for (x, y, k) in &rows { for i in 0..N { b[i] += k * x[i] * y / var; for j in 0..N { a[i][j] += k * x[i] * x[j] / var } } }
        let inv = invert(a).ok_or("the recording does not vary enough to learn from")?;
        for i in 0..N { sol.0[i] = (0..N).map(|j| inv[i][j] * b[j]).sum() }
        sol.1 = inv;
        var = rows.iter().map(|(x, y, k)| k * (y - dot(x, &sol.0)).powi(2)).sum::<f64>() / (rows.len() - N) as f64;
    }
    let avg = rows.iter().map(|r| r.1 * r.2).sum::<f64>() / wsum;
    let rms = |g: &dyn Fn(&[f64; N]) -> f64| (rows.iter().map(|(x, y, k)| k * (y - g(x)).powi(2)).sum::<f64>() / wsum).sqrt();
    // Base time for a pair of ordinary frequency
    let logf = rows.iter().map(|r| r.0[N - 1] * r.2).sum::<f64>() / wsum;
    Ok(Fit {
        terms: TERMS.iter().enumerate().map(|(i, t)| Learned { name: t.0, before: mean[i], value: sol.0[i], sd: sol.1[i][i].sqrt(), presses: presses[i] }).collect(),
        habits: HABITS.iter().enumerate().map(|(i, n)| (*n, sol.0[H + i], sol.1[H + i][H + i].sqrt())).collect(),
        base: sol.0[N - 2] + sol.0[N - 1] * logf,
        frequency: sol.0[N - 1],
        pairs: rows.len(),
        error: rms(&|x| dot(x, &sol.0)),
        plain_error: rms(&|_| avg),
    })
}
fn dot(a: &[f64; N], b: &[f64; N]) -> f64 { a.iter().zip(b).map(|(x, y)| x * y).sum() }

fn invert(mut a: [[f64; N]; N]) -> Option<[[f64; N]; N]> {
    let mut o = [[0.0; N]; N];
    for i in 0..N { o[i][i] = 1.0 }
    for c in 0..N {
        let p = (c..N).max_by(|x, y| a[*x][c].abs().total_cmp(&a[*y][c].abs()))?;
        if a[p][c].abs() < 1e-14 { return None }
        a.swap(c, p); o.swap(c, p);
        let d = a[c][c];
        for j in 0..N { a[c][j] /= d; o[c][j] /= d }
        for r in 0..N { if r != c { let k = a[r][c]; for j in 0..N { a[r][j] -= k * a[c][j]; o[r][j] -= k * o[c][j] } } }
    }
    Some(o)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::Chain;
    /// Types a text with a simulated person whose true costs are known, then checks that `fit` finds them.
    #[test]
    fn finds_known_costs() {
        let l = Layout::parse(include_str!("../layouts/sofle-default.txt")).unwrap();
        let (sc, f) = (scorer(&l).unwrap(), Finder::new(&l));
        let truth = Weights { same_hand: 30.0, row: 8.0, same_finger: 85.0, same_finger_far: 10.0, repeat: 5.0, layer_enter: 170.0, mod_enter: 60.0, ..Default::default() };
        let text = include_str!("score.rs").to_string() + include_str!("opt.rs") + include_str!("../README.md");
        let mut plain = Stats::default();
        plain.import_text(&text);
        let mut st = Stats::default();
        let mut ch = Chain::default();
        let (mut last, mut seed) = (None, 1u64);
        for c in text.chars().filter_map(crate::keys::from_char) {
            let s = f.find(&c).unwrap();
            let gap = last.map(|p: (State, String)| {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                let noise = ((seed >> 33) as f64 / (1u64 << 31) as f64 - 0.5) * 120.0;
                let n = plain.bi.get(&(p.1.clone(), c.clone())).map_or(1.0, |p| p.n) as f64;
                (150.0 - 6.0 * n.ln() + sc.pair(p.0, s).time(&truth) as f64 + habits(&p.1, &c).iter().zip([45.0, 60.0, 0.0]).map(|(h, t)| *h as u8 as f64 * t).sum::<f64>() + noise).max(1.0) as u64
            });
            ch.push(&mut st, c.clone(), gap);
            last = Some((s, c));
        }
        let r = fit(&st, &l, &Weights::default()).unwrap();
        for t in &r.terms {
            let want = truth.get(t.name) as f64;
            assert!((t.value - want).abs() < 12.0, "{}: {} instead of {want}", t.name, t.value);
        }
        assert!((r.habits[0].1 - 45.0).abs() < 12.0 && (r.habits[1].1 - 60.0).abs() < 20.0, "{:?}", r.habits);
        assert!(r.error < r.plain_error * 0.6);
        assert!(fit(&Stats::default(), &l, &Weights::default()).is_err());
    }
}
