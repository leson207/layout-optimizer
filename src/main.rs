mod data;
mod day;
mod fit;
mod keys;
mod magic;
mod model;
mod opt;
mod record;
mod score;

use data::{Log, Stats};
use model::{Layout, Weights};
use std::path::{Path, PathBuf};

const HELP: &str = "kbopt: record how you type, then optimize a keyboard layout across all its layers

  kbopt record [keys.tsv]                      count your key sequences until Ctrl+C
      --device <path>        Linux: read only this /dev/input device
      --include-injected     Windows: also count keys sent by other programs (kanata, AutoHotkey)
      --service              for the background service: remember a pause, show desktop messages and
                             stop while the screen is locked (Linux)
  kbopt status [keys.tsv]                      is the recorder running, and how much is recorded
  kbopt import <keys.tsv> <text files...>      make key data from existing text or code
  kbopt merge <new.tsv> <keys files...>        join recordings, each day kept apart
  kbopt stats <keys.tsv>                       what is in a recording
  kbopt scrub <keys.tsv> [min]                 forget sequences seen fewer than min (3) times
  kbopt score <keys.tsv> <layout files...>     measure layouts side by side
  kbopt fit <keys.tsv> <layout file>           learn your own key times; give the layout you recorded with
      -o <file>              write the weights here (default my-weights.txt)
  kbopt optimize <keys.tsv> <layout file>      fill in / improve the wanted layout
      -o <file>              write the result here (default optimized.txt)
      --seconds <n>          search time (default 60)
      --threads <n>  --seed <n>
      --thumb-letters  --layer-letters   allow letters on thumb keys / above layer 0
      --tap-hold             layer keys may also type a symbol when tapped
      --search ils           Oxeylyzer's search method instead of simulated annealing
  kbopt plan <keys.tsv> <your layout file>     improve the layout you use now in small steps
      --moves <n>            symbols that move per step (default 4)
      --steps <n>            how many steps (default 5)
      -o <name>              writes name-1.txt, name-2.txt, ... (default plan)
      --seconds, --threads, --seed, --thumb-letters, --layer-letters, --tap-hold   as in optimize
  kbopt copies <keys.tsv> <layout file>        which symbols to repeat on another layer
      -o <file>              write the result here (default copies.txt)
      --max <n>              how many at most (default 6)
  kbopt magic <keys.tsv> <layout file>         where a magic key (its output depends on the key before)
                                               would help this layout, with rules for QMK
      --at <key>             only try this key, for example RT1
      --rules <n>            how many rules at most (default 12)
  kbopt weights                                print the scoring weights, their ranges and sources

  score and optimize accept --weights <file>.
  stats, fit, score and optimize accept:
      --half-life <days>     typing this many days before the newest day counts half (0 = all equal;
                             default: measured on your recording, or 90 while there are too few days)
      --since <YYYY-MM-DD>   leave out older days, for example from before you changed your layout";

fn main() {
    // let `kbopt stats | head` end quietly
    #[cfg(unix)]
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_DFL); }
    if let Err(e) = run(std::env::args().skip(1).collect()) { eprintln!("error: {e}"); std::process::exit(1) }
}

/// Splits `--name value` options from plain arguments.
struct Args { plain: Vec<String>, opts: Vec<(String, String)> }
impl Args {
    fn new(a: &[String], with_value: &[&str], flags: &[&str]) -> Result<Args, String> {
        let mut r = Args { plain: vec![], opts: vec![] };
        let mut it = a.iter();
        while let Some(x) = it.next() {
            if with_value.contains(&x.as_str()) { r.opts.push((x.clone(), it.next().ok_or(format!("{x} needs a value"))?.clone())) }
            else if flags.contains(&x.as_str()) { r.opts.push((x.clone(), String::new())) }
            else if x.starts_with('-') { return Err(format!("unknown option {x}")) }
            else { r.plain.push(x.clone()) }
        }
        Ok(r)
    }
    fn get(&self, n: &str) -> Option<&str> { self.opts.iter().find(|o| o.0 == n).map(|o| o.1.as_str()) }
    fn num<T: std::str::FromStr>(&self, n: &str, d: T) -> Result<T, String> { self.get(n).map_or(Ok(d), |v| v.parse().map_err(|_| format!("{n}: `{v}` is not a number"))) }
}

/// Options shared by every command that reads a recording.
const TIME: [&str; 2] = ["--half-life", "--since"];
fn with_time(o: &[&'static str]) -> Vec<&'static str> { o.iter().chain(&TIME).copied().collect() }

fn read(p: &str) -> Result<Log, String> {
    let (l, undated) = Log::load(Path::new(p)).map_err(|e| format!("{p}: {e}"))?;
    if l.total() == 0.0 { return Err(format!("{p} has no keys in it")) }
    if let Some(d) = undated { eprintln!("note: {p} has no dates; all of it counts as typed on {}", day::format(d)) }
    Ok(l)
}
fn times(a: &Args, l: &Log) -> Result<(f64, Option<i32>), String> {
    let h: f64 = match a.get("--half-life") {
        Some(_) => a.num("--half-life", 0.0)?,
        None => match l.measure_half_life() {
            Some(h) => { eprintln!("Measured on your days: {}", if h == 0.0 { "your habits do not change noticeably, so all days count the same".into() } else { format!("old typing loses half its value in about {h} days") }); h }
            None => 90.0,
        },
    };
    if !(h >= 0.0) { return Err("--half-life must be 0 or more days".into()) }
    let since = match a.get("--since") { None => None, Some(d) => Some(day::parse(d).ok_or(format!("--since: `{d}` is not a date like 2026-12-31"))?) };
    Ok((h, since))
}
fn load(p: &str, a: &Args) -> Result<Stats, String> {
    let l = read(p)?;
    let (h, since) = times(a, &l)?;
    let s = l.weighted(h, since);
    if s.total() == 0.0 { return Err(format!("{p} has no keys since {}", a.get("--since").unwrap_or_default())) }
    let n = l.days.range(since.unwrap_or(i32::MIN)..).count();
    if n > 1 && h > 0.0 { eprintln!("{n} days or months of typing; typing from {h} days before the newest counts half (--half-life)") }
    Ok(s)
}

fn run(a: Vec<String>) -> Result<(), String> {
    let Some(cmd) = a.first() else { println!("{HELP}"); return Ok(()) };
    let rest = &a[1..];
    match cmd.as_str() {
        "record" => {
            let r = Args::new(rest, &["--device"], &["--include-injected", "--service"])?;
            // systemd names the folder that the service may write
            let state = std::env::var_os("STATE_DIRECTORY").filter(|_| r.get("--service").is_some());
            let path = match (r.plain.first(), state) { (Some(p), _) => p.into(), (None, Some(d)) => PathBuf::from(d).join("keys.tsv"), _ => "keys.tsv".into() };
            let opts = r.opts.iter().flat_map(|(a, b)| [a.clone(), b.clone()]).collect();
            record::run(path, opts)
        }
        "status" => {
            let r = Args::new(rest, &[], &[])?;
            status(&r.plain.first().map_or_else(service_file, PathBuf::from))
        }
        "import" => {
            let r = Args::new(rest, &[], &[])?;
            let [out, files @ ..] = r.plain.as_slice() else { return Err("import <keys.tsv> <text files...>".into()) };
            if files.is_empty() || Path::new(out).exists() { return Err("import needs a new keys.tsv and at least one text file".into()) }
            let mut s = Stats::default();
            for f in files { s.import_text(&String::from_utf8_lossy(&std::fs::read(f).map_err(|e| format!("{f}: {e}"))?)) }
            println!("{} symbols from {} files", s.total(), files.len());
            let mut l = Log::default();
            *l.day(day::today()) = s;
            l.save(Path::new(out)).map_err(|e| e.to_string())?;
            Ok(())
        }
        "merge" => {
            let r = Args::new(rest, &[], &[])?;
            let [out, files @ ..] = r.plain.as_slice() else { return Err("merge <new.tsv> <keys files...>".into()) };
            if files.is_empty() || Path::new(out).exists() { return Err("merge needs a new file name and at least one recording".into()) }
            let mut l = Log::default();
            let mut seen = vec![];
            for f in files {
                let real = std::fs::canonicalize(f).map_err(|e| format!("{f}: {e}"))?;
                if seen.contains(&real) { return Err(format!("{f} is listed twice")) }
                seen.push(real);
                l.merge(&read(f)?);
            }
            println!("{} keys on {} days, {} to {}", l.total(), l.days.len(), day::format(*l.days.keys().next().unwrap()), day::format(*l.days.keys().next_back().unwrap()));
            l.compact();
            l.save(Path::new(out)).map_err(|e| format!("{out}: {e}"))
        }
        "stats" => {
            let r = Args::new(rest, &with_time(&[]), &[])?;
            let l = read(r.plain.first().ok_or("stats <keys.tsv>")?)?;
            let (h, since) = times(&r, &l)?;
            history(&l, h, since);
            show(&l.weighted(0.0, since));
            Ok(())
        }
        "scrub" => {
            let r = Args::new(rest, &[], &[])?;
            let p = r.plain.first().ok_or("scrub <keys.tsv> [min]")?;
            let min = r.plain.get(1).map_or(Ok(3.0), |m| m.parse().map_err(|_| "min must be a number"))?;
            let _lock = record::lock(Path::new(p)).map_err(|e| format!("{e}; stop it first (service: sudo systemctl stop kbopt@$USER)"))?;
            let mut s = read(p)?;
            let (b, t) = s.scrub(min);
            s.save(Path::new(p)).map_err(|e| e.to_string())?;
            println!("removed {b} rare pairs and {t} rare triples");
            Ok(())
        }
        "score" => {
            let r = Args::new(rest, &with_time(&["--weights"]), &[])?;
            let [d, files @ ..] = r.plain.as_slice() else { return Err("score <keys.tsv> <layout files...>".into()) };
            if files.is_empty() { return Err("no layout file given".into()) }
            compare(&load(d, &r)?, &Weights::load(r.get("--weights"))?, files)
        }
        "optimize" => {
            let r = Args::new(rest, &with_time(&["-o", "--seconds", "--threads", "--seed", "--weights", "--search"]), &["--thumb-letters", "--layer-letters", "--tap-hold"])?;
            let [d, f] = r.plain.as_slice() else { return Err("optimize <keys.tsv> <layout file>".into()) };
            let (st, w, l) = (load(d, &r)?, Weights::load(r.get("--weights"))?, Layout::load(f)?);
            let cpus = std::thread::available_parallelism().map_or(1, |n| n.get());
            let o = opt::Options { seconds: r.num("--seconds", 60.0)?, threads: r.num("--threads", cpus)?.max(1), seed: r.num("--seed", 1)?, thumb_letters: r.get("--thumb-letters").is_some(), layer_letters: r.get("--layer-letters").is_some(),
                tap_hold: r.get("--tap-hold").is_some(), ils: match r.get("--search") { None | Some("sa") => false, Some("ils") => true, Some(x) => return Err(format!("--search {x}: use sa or ils")) }, budget: None };
            if !st.uni.contains_key("bspc") { eprintln!("note: this data has no Backspace, so it comes from text. Using rough guesses for editing keys.") }
            let out = r.get("-o").unwrap_or("optimized.txt").to_string();
            if out == *f { return Err("-o would overwrite the wanted layout".into()) }
            let (best, log, near) = opt::optimize(&l, &st, &w, &o)?;
            println!("Independent runs, best first (cost in ms per symbol):");
            for x in log.iter().take(6) { println!("  {x}") }
            println!("  {} of {} runs came within 1% of the best", near, log.len());
            std::fs::write(&out, best.render()).map_err(|e| format!("{out}: {e}"))?;
            println!("\n{}\nwritten to {out}\n", best.render());
            // The wanted layout is only a fair comparison when it is complete.
            let whole = l.cells.iter().flatten().all(|c| *c != model::Cell::Open) && !l.holds.contains(&model::Hold::Auto);
            compare(&st, &w, &if whole { vec![f.clone(), out] } else { vec![out] })
        }
        "fit" => {
            let r = Args::new(rest, &with_time(&["-o"]), &[])?;
            let [d, f] = r.plain.as_slice() else { return Err("fit <keys.tsv> <layout you recorded with>".into()) };
            learn(&load(d, &r)?, &Layout::load(f)?, r.get("-o").unwrap_or("my-weights.txt"))
        }
        "plan" => {
            let r = Args::new(rest, &with_time(&["-o", "--seconds", "--threads", "--seed", "--weights", "--moves", "--steps"]), &["--thumb-letters", "--layer-letters", "--tap-hold"])?;
            let [d, f] = r.plain.as_slice() else { return Err("plan <keys.tsv> <your layout file>".into()) };
            let cpus = std::thread::available_parallelism().map_or(1, |n| n.get());
            let o = opt::Options { seconds: r.num("--seconds", 30.0)? / 2.0, threads: r.num("--threads", cpus)?.max(1), seed: r.num("--seed", 1)?, thumb_letters: r.get("--thumb-letters").is_some(), layer_letters: r.get("--layer-letters").is_some(),
                tap_hold: r.get("--tap-hold").is_some(), ils: false, budget: None };
            let (moves, steps) = (r.num("--moves", 4)?, r.num("--steps", 5)?);
            if moves < 2 || steps < 1 { return Err("--moves must be 2 or more (two symbols trade places), --steps 1 or more".into()) }
            make_plan(&load(d, &r)?, &Layout::load(f)?, &Weights::load(r.get("--weights"))?, &o, moves, steps, r.get("-o").unwrap_or("plan"))
        }
        "copies" => {
            let r = Args::new(rest, &with_time(&["-o", "--weights", "--max"]), &[])?;
            let [d, f] = r.plain.as_slice() else { return Err("copies <keys.tsv> <layout file>".into()) };
            let out = r.get("-o").unwrap_or("copies.txt");
            if out == f { return Err("-o would overwrite your layout".into()) }
            let (st, l, w) = (load(d, &r)?, Layout::load(f)?, Weights::load(r.get("--weights"))?);
            let cost = score::evaluate(&l, &st, &w)?.cost;
            let (c, added) = opt::copies(&l, &st, &w, r.num("--max", 6)?, 0.01)?;
            if added.is_empty() { println!("No copy would save a noticeable amount."); return Ok(()) }
            println!("{:<9}{:<8}{:<7}{:>10}", "symbol", "layer", "key", "ms saved");
            for (s, n, k, g) in &added { println!("{s:<9}{n:<8}{:<7}{g:>10.3}", l.board.keys[*k].id) }
            println!("together {:.1}% of {cost:.2} ms per symbol", added.iter().map(|a| a.3).sum::<f64>() / cost * 100.0);
            std::fs::write(out, c.render()).map_err(|e| format!("{out}: {e}"))?;
            println!("\n{}\nwritten to {out}", c.render());
            Ok(())
        }
        "magic" => {
            let r = Args::new(rest, &with_time(&["--weights", "--at", "--rules"]), &[])?;
            let [d, f] = r.plain.as_slice() else { return Err("magic <keys.tsv> <layout file>".into()) };
            suggest_magic(&load(d, &r)?, &Layout::load(f)?, &Weights::load(r.get("--weights"))?, r.get("--at"), r.num("--rules", 12)?)
        }
        "weights" => { print!("{}", Weights::default().describe()); Ok(()) }
        "help" | "-h" | "--help" => { println!("{HELP}"); Ok(()) }
        x => Err(format!("unknown command {x}\n\n{HELP}")),
    }
}

/// Where the service writes. Version 0.4 used the home folder.
fn service_file() -> PathBuf {
    let env = |n: &str| std::env::var(n).unwrap_or_default();
    let p = Path::new("/var/lib/kbopt").join(env("USER")).join("keys.tsv");
    let old = PathBuf::from(env("HOME")).join(".local/share/kbopt/keys.tsv");
    if !p.parent().unwrap().exists() && old.exists() { old } else { p }
}

fn status(p: &Path) -> Result<(), String> {
    if !p.parent().is_some_and(|d| d.as_os_str().is_empty() || d.exists()) { return Err(format!("{} does not exist; start the service with: sudo systemctl enable --now kbopt@$USER", p.parent().unwrap().display())) }
    let running = record::lock(p).is_err();
    let paused = record::pause_file(p).exists();
    println!("recorder:  {}", match (running, paused) { (false, _) => "not running", (true, true) => "PAUSED (Ctrl+Alt+Shift+P to resume)", _ => "running" });
    println!("file:      {}", p.display());
    if !data::exists(p) { println!("nothing saved yet; keys are saved once a minute"); return Ok(()) }
    let (l, _) = Log::load(p).map_err(|e| format!("{}: {e}", p.display()))?;
    let age = [p, &data::part(p)].iter().filter_map(|p| std::fs::metadata(p).ok()?.modified().ok()).max().and_then(|t| t.elapsed().ok()).map_or(0, |d| d.as_secs() / 60);
    println!("today:     {} keys", l.days.get(&day::today()).map_or(0.0, |s| s.total()));
    println!("in total:  {} keys", l.total());
    println!("last save: {age} minutes ago (it saves only after new keys)");
    Ok(())
}

fn learn(st: &Stats, l: &Layout, out: &str) -> Result<(), String> {
    let mut w = Weights::default();
    let r = fit::fit(st, l, &w)?;
    println!("{} timed pairs. Times in ms; +- is one standard deviation.\n", r.pairs);
    println!("{:<18}{:>10}{:>10}{:>8}{:>12}", "", "published", "you", "+-", "seen");
    for t in &r.terms {
        let note = if t.presses < 200.0 { "  too few, mostly the published value" } else { "" };
        println!("{:<18}{:>10.0}{:>10.0}{:>8.0}{:>12.0}{note}", t.name, t.before, t.value, t.sd, t.presses);
        w.set(t.name, t.value as f32);
    }
    println!("\nalso allowed for, because they are slow on any layout (not part of the weights):");
    for (n, v, sd) in &r.habits { println!("{n:<28}{v:>10.0}{sd:>8.0}") }
    w.set("base", r.base as f32);
    println!("\nbase time {:.0} ms; a pair that is 10 times as common is {:.0} ms faster", r.base, -r.frequency * std::f64::consts::LN_10);
    println!("typical error {:.0} ms (guessing the average for every pair: {:.0} ms)", r.error, r.plain_error);
    if r.error > r.plain_error * 0.97 { println!("The terms explain almost nothing here. Is this the layout you recorded with?") }
    std::fs::write(out, w.describe()).map_err(|e| format!("{out}: {e}"))?;
    println!("written to {out}; use it with --weights {out}");
    Ok(())
}

fn make_plan(st: &Stats, l: &Layout, w: &Weights, o: &opt::Options, moves: usize, steps: usize, out: &str) -> Result<(), String> {
    let cost = |l: &Layout| score::evaluate(l, st, w).map(|r| r.cost);
    let start = cost(l)?;
    let plan = opt::plan(l, st, w, o, moves, steps)?;
    if plan.is_empty() { println!("No change of {moves} symbols improves this layout."); return Ok(()) }
    eprintln!("now searching without a limit, to compare");
    let free = cost(&opt::optimize(&opt::loosen(l), st, w, o)?.0)?;
    let names: Vec<String> = (1..=plan.len()).map(|n| format!("{out}-{n}.txt")).collect();
    if let Some(n) = names.iter().find(|n| Path::new(n).exists()) { return Err(format!("{n} exists already; choose another name with -o")) }
    let total = st.total();
    println!("Your layout costs {start:.2} ms per symbol. Moving everything freely could reach about {free:.2}.\n");
    println!("{:<6}{:>8}{:>10}{:>16}{:>18}", "step", "cost", "better", "of what is", "of your typing");
    println!("{:<6}{:>8}{:>10}{:>16}{:>18}", "", "", "by", "possible", "is on moved keys");
    let mut prev = start;
    for (n, s) in plan.iter().enumerate() {
        let c = cost(&s.layout)?;
        let share: f64 = st.uni.iter().filter(|(t, _)| s.moved.iter().any(|m| m.0 == keys::parse_token(t).1)).map(|u| u.1).sum::<f64>() / total;
        println!("{:<6}{c:>8.2}{:>9.1}%{:>15.0}%{:>17.1}%", n + 1, (1.0 - c / prev) * 100.0, (start - c) / (start - free).max(1e-9) * 100.0, share * 100.0);
        prev = c;
        std::fs::write(&names[n], s.layout.render()).map_err(|e| format!("{}: {e}", names[n]))?;
    }
    println!();
    for (n, s) in plan.iter().enumerate() { println!("step {}: {}", n + 1, s.moved.iter().map(|(s, a, b)| format!("{s} {a}->{b}")).collect::<Vec<_>>().join(", ")) }
    println!("\nwritten to {}. Take the next step when the last one feels natural;\nno symbol moves twice, and you can stop after any step.", names.join(", "));
    Ok(())
}

fn suggest_magic(st: &Stats, l: &Layout, w: &Weights, at: Option<&str>, max: usize) -> Result<(), String> {
    /// A rule has to be learned; below this many ms per symbol it is not worth it.
    const WORTH: f64 = 0.01;
    let places = match at {
        Some(id) => {
            let k = l.board.key(id).ok_or_else(|| format!("--at: no key {id} on this board"))?;
            if l.board.keys[k].nosym || l.holds.contains(&model::Hold::Key(k)) { return Err(format!("--at: {id} is a modifier or layer key")) }
            vec![k]
        }
        None => magic::places(l, st),
    };
    let cost = score::evaluate(l, st, w)?.cost;
    let mut v = places.into_iter().map(|k| magic::rules(l, st, w, k, max, WORTH)).collect::<Result<Vec<_>, _>>()?;
    v.retain(|m| !m.rules.is_empty());
    v.sort_by(|a, b| b.gain.total_cmp(&a.gain));
    let Some(best) = v.first() else { println!("A magic key would not help this layout."); return Ok(()) };
    let name = |m: &magic::Magic| format!("{:<5} {:<14}", l.board.keys[m.key].id, l.cells[0][m.key].sym().map_or("(empty)".into(), |s| format!("(now {s})")));
    println!("Best places for a magic key, with up to {max} rules (saves of {cost:.2} ms per symbol):");
    for m in v.iter().take(5) { println!("  {}{:>6.2}{:>7.1}%", name(m), m.gain, m.gain / cost * 100.0) }
    if l.cells[0][best.key].sym().is_some() { println!("What is on the key now has to move elsewhere; that cost is not included.") }
    println!("\nRules for {}:\n{:<8}{:<8}{:>16}{:>12}", l.board.keys[best.key].id, "after", "types", "per 1000 keys", "ms saved");
    for r in &best.rules { println!("{:<8}{:<8}{:>16.1}{:>12.3}{}", r.after, r.types, r.share * 1000.0, r.gain, if r.same_finger { "  same finger" } else if r.after == r.types { "  repeat" } else { "" }) }
    println!("\nFor QMK (REPEAT_KEY_ENABLE = yes in rules.mk, QK_AREP on the key):\n\n{}", magic::qmk(best));
    println!("This assumes you press the magic key as fast as any other key there. Nobody has measured that.");
    Ok(())
}

fn compare(st: &Stats, w: &Weights, files: &[String]) -> Result<(), String> {
    let mut rs = vec![];
    for f in files { rs.push(score::evaluate(&Layout::load(f)?, st, w).map_err(|e| format!("{f}: {e}"))?) }
    let names: Vec<String> = files.iter().map(|f| Path::new(f).file_stem().unwrap_or_default().to_string_lossy().into_owned()).collect();
    println!("{}", score::table(&names, &rs, w));
    for (n, r) in names.iter().zip(&rs) {
        if !r.missing.is_empty() { println!("{n} cannot type: {}", r.missing.iter().take(12).map(|m| m.0.as_str()).collect::<Vec<_>>().join(" ")) }
    }
    Ok(())
}

fn show(s: &Stats) {
    let n = s.total();
    println!("{} keys, {} different, {} pairs, {} triples", s.total(), s.uni.len(), s.bi.len(), s.tri.len());
    println!("{}", match s.total() as u64 { 0..=19_999 => "Rough: aim for at least 20,000 keys before trusting an optimized layout.", 20_000..=99_999 => "Usable. Rare symbols still move around until about 100,000 keys.", _ => "Plenty of data." });
    let timed: f64 = s.bi.values().map(|p| p.timed()).sum();
    if timed > 0.0 {
        let mean = s.bi.values().filter_map(|p| Some(p.median()? * p.timed())).sum::<f64>() / timed;
        println!("typical time between keys: {mean:.0} ms ({timed} timed)");
    }
    let mut u: Vec<_> = s.uni.iter().collect();
    u.sort_by(|a, b| b.1.total_cmp(a.1).then(a.0.cmp(b.0)));
    let top = |f: &dyn Fn(&str) -> bool| u.iter().filter(|x| f(x.0)).take(20).map(|(t, c)| format!("{t} {:.2}%", **c as f64 / n * 100.0)).collect::<Vec<_>>().join("  ");
    println!("\nletters:   {}", top(&|t| keys::is_letter(t)));
    println!("shortcuts: {}", top(&|t| keys::parse_token(t).0 & !keys::S != 0));
    println!("the rest:  {}", top(&|t| !keys::is_letter(t) && keys::parse_token(t).0 & !keys::S == 0 && !t.starts_with("S-")));
    let mut slow: Vec<_> = s.bi.iter().filter(|(_, v)| v.timed() >= 20.0).filter_map(|(k, v)| Some((v.median()?, k))).collect();
    slow.sort_by(|a, b| b.0.total_cmp(&a.0));
    if !slow.is_empty() { println!("slowest common pairs: {}", slow.iter().take(12).map(|(m, k)| format!("{} {} {m:.0}ms", k.0, k.1)).collect::<Vec<_>>().join(", ")) }
}

/// One line per month, so that changing habits are visible.
fn history(l: &Log, half_life: f64, since: Option<i32>) {
    let mut months: std::collections::BTreeMap<String, (Stats, f64, usize)> = Default::default();
    for (d, s) in l.days.range(since.unwrap_or(i32::MIN)..) {
        let e = months.entry(day::format(*d)[..7].to_string()).or_default();
        e.0.add(s, 1.0);
        e.1 += s.total() * l.weight(*d, half_life);
        e.2 += 1;
    }
    let all: f64 = months.values().map(|m| m.1).sum();
    println!("{:<9}{:>10}{:>13}{:>12}{:>17}", "month", "keys", "ms per key", "Backspace", "share of weight");
    for (m, (s, w, _)) in &months {
        let t: f64 = s.bi.values().map(|p| p.timed()).sum();
        let ms = s.bi.values().filter_map(|p| Some(p.median()? * p.timed())).sum::<f64>() / t;
        println!("{m:<9}{:>10}{:>13}{:>11.1}%{:>16.0}%", s.total(), if t > 0.0 { format!("{ms:.0}") } else { "-".into() }, s.uni.get("bspc").unwrap_or(&0.0) / s.total() * 100.0, w / all * 100.0);
    }
    println!();
}
