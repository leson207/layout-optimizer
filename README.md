# kbopt

Records how you really type, then arranges **all layers** of your keyboard for it: letters, symbols, numbers, navigation keys and the keys that hold each layer. Written in Rust.

## Quick start (Sofle on Linux)

With the Arch package, type `kbopt` instead of `./kbopt`; the layout folders are in `/usr/share/kbopt`.

    chmod +x kbopt
    sudo ./kbopt record keys.tsv               # leave it open while you work; Ctrl+C to stop
    ./kbopt stats keys.tsv
    ./kbopt fit keys.tsv layouts/sofle-default.txt        # your own key times -> my-weights.txt
    ./kbopt optimize keys.tsv compare/enthium-v15.wish.txt --weights my-weights.txt -o mine.txt
    ./kbopt score keys.tsv layouts/sofle-default.txt mine.txt --weights my-weights.txt

`kbopt` in this folder is a ready-made program for 64-bit Intel/AMD Linux. To build it yourself: `cargo build --release` (needs Rust 1.89 or newer, https://rustup.rs), result in `target/release/kbopt`. Copy it over `kbopt` in this folder before you install the service.

`sudo` is needed because Linux protects the keyboard from ordinary programs. The recording still belongs to you. Adding yourself to the `input` group also works, but then every program you run can read your keys.

For `fit`, give the layout you really used while recording. Edit `layouts/sofle-default.txt` if yours differs.

Running `record` again with the same file adds to it; each day is kept apart, so one file is enough. Aim for 20,000 keys at least; 100,000 is better. In our test on unseen text, a layout learned from 5,000 keys was worse than Graphite, one from 20,000 keys was better, and more than 100,000 keys added almost nothing. No recording yet? `kbopt import keys.tsv notes.md code.rs` builds the data from text, but text has no arrows, Backspace or shortcuts, so those keys are placed by rough guesses.

## Run the recorder as a service (Linux with systemd)

With the Arch package:

    sudo systemctl enable --now kbopt@$USER
    kbopt status

It then records whenever you are logged in. `sudo systemctl disable --now kbopt@$USER` turns it off. Messages: `journalctl -u kbopt@$USER`.

Without the package, `sudo service/install.sh` installs the program in `/usr/local/bin` and enables the same service. Run it again to update; `sudo service/uninstall.sh` removes both. If you used the service of version 0.4, `install.sh` moves its recording over. Before you change to the package, run `uninstall.sh`; version 0.4 has its own.

The recording is `/var/lib/kbopt/<your user name>/keys.tsv`. Use that path with `stats`, `fit`, `score` and `optimize`, also while it runs. It stays when you remove the program. To start from an older recording, enable the service once, then:

    sudo systemctl stop kbopt@$USER
    cp keys.tsv /var/lib/kbopt/$USER/keys.tsv       # replaces what the service has recorded so far
    sudo systemctl start kbopt@$USER

- **Pause:** Ctrl+Alt+Shift+P, and again to resume. A pause stays after a restart. You see a desktop message if `notify-send` is installed.
- **It stops by itself** while the screen is locked, while you are not logged in, and at password prompts in a terminal (`sudo`, `su`, `ssh`, `passwd`). A prompt left open in any of your terminals stops it too.
- **It cannot notice** password fields in a browser or another window, or a `sudo` prompt on another computer over ssh when that prompt shows asterisks. Pause first. The lock screen is noticed on GNOME and KDE; other lockers may not report it to systemd. To test yours, lock the screen, type a wrong password, unlock, and look for "the screen is locked" in `journalctl -u kbopt@$USER`.
- **Rights:** it runs as you, not as root, without network. It cannot see your home folder and writes only its own folder. Only the service may read the keyboard; your account is not added to the `input` group.

What you can start from (`templates/` and `compare/*.wish.txt`):

| File | Stays | Optimized |
|---|---|---|
| `sofle-keep-first-layer` | the whole default first layer and the layer keys | the two upper layers |
| `sofle-keep-letters-and-numbers` | QWERTY letters and the number row | everything else |
| `sofle-all-open` | Shift, Ctrl, Alt, Gui | everything else |
| `compare/<layout>.wish.txt` | the letters of Graphite, Gallium, Enthium v15, Engram 2025, Hands Down Neu, Promethium, Colemak-DH or QWERTY | everything around them |

## The recorder

- It stores counts of single keys, pairs and triples, plus how long it took to get from one key to the next (a histogram, gaps over 0.7 s are not timed). It does not store what you typed in order, and never uses the network.
- **Pause it with Ctrl+Alt+Shift+P before typing a password**; the same keys resume. On Linux it skips password prompts in a terminal by itself. Counts of triples could still give away pieces of a password. `kbopt scrub keys.tsv` removes sequences seen fewer than 3 times, but not a password you type often. Treat the file as private.
- Layer keys are left out by nature: with QMK, ZMK and similar firmware they never reach the computer. `Shift+1` is recorded as `!`; Ctrl, Alt, Win/Cmd and Shift+letter are kept as shortcuts, for example `C-c`.
- It assumes the computer is set to the US layout. With another setting, symbols are recorded under the wrong name.
- Linux: works on X11 and Wayland. Auto-repeat is not counted. macOS: allow the terminal under Privacy & Security > Input Monitoring. Windows: no setup; keys sent by other programs are ignored unless you pass `--include-injected` (needed with kanata or AutoHotkey).

## Recent typing counts more

The recording stores the day (not the hour) with every count. `fit`, `score` and `optimize` give recent days more weight when your habits change. kbopt measures how fast that should be: it predicts each of your days from the days before it, with eight half-lives from 7 days to "never", and takes the longest one that is not clearly worse than the best. This needs 15 days with at least 500 keys each. Until then, a day 90 days before the newest one counts half, which is only a guess.

- `--half-life 30` sets it yourself, `--half-life 0` treats all days the same.
- `--since 2026-12-31` leaves out everything older. Use it with `fit` after you change your layout: old key times belong to the old layout.
- `kbopt stats` shows speed, Backspace share and weight per month.
- `kbopt merge all.tsv keys-*.tsv` joins separate files. Files from before version 0.3 have no days inside; the date in the file name is used, or else the day the file was last changed.
- Days older than 60 days are joined into months to keep the file small, so `--since` is exact only for the last 60 days.
- While it records, the newest keys are in a small `keys.part` file next to `keys.tsv`; they are added to it every hour and when the recorder stops. All commands read both. If you copy the recording, stop the recorder first.

## The layout you want

A layout file is both the wish you give the optimizer and the answer you get back.

    board split36              // sofle, split36, split42, or your own .kb file (see data/)
    skip f11 f12               // symbols you don't need

    layer 0                    // the layer without any key held
    q w e r t  y u i o p       // a symbol: must stay here
    ?? ?? ...                  // ??: the optimizer decides
    -- -- ...                  // --: must stay empty

    layer 1 hold LT1           // this layer is reached by holding key LT1
    layer 2 hold auto          // the optimizer picks the key
    layer 3 hold auto free     // every symbol may move; write @left to keep one in place

Put comments on lines of their own, starting with `//` (the ones above are only for explanation). Keys go row by row, left to right, as many as the board has. On sofle the thumb keys are LT0 to LT4 and RT0 to RT4, left to right; LT3, LT4, RT0 and RT1 can hold layers, and encoder presses are not included. A layer key does nothing else, as on the stock Sofle, unless you pass `--tap-hold`. A symbol can be repeated on other layers. The one on the lowest layer is the normal one; the others are only used between two keys of their own layer. The optimizer leaves copies where they are and does not count on them. On split36 the thumb keys are LT0 LT1 LT2 RT0 RT1 RT2.
Named keys: spc ent tab esc bspc del left down up right home end pgup pgdn f1..f12 ins caps prtsc menu mute volup voldn play next prev.
Symbols like `!` may be left out: they are then typed as Shift+1. The optimizer decides whether an own key is worth it.

On sofle, Shift, Ctrl, Alt and Gui are where the default QMK keymap has them (`data/sofle.kb`, last lines). If yours differ, copy that file, edit it and write `board my.kb` in the layout file. On split36, holding the home row gives Win/Cmd, Alt, Ctrl, Shift from pinky to index (home row mods). split42 has them on the outer columns. Change the `mod` lines in the `.kb` file if yours differ.

## How a layout is measured

`score` keeps two things apart, because [speed explains little of what people find comfortable](https://forum.colemak.com/topic/2724-engram-layout/p2/):

- **Time**: extra milliseconds per symbol compared with always changing hands. Hand, row and same-finger costs come from typing studies. The cost of layer keys and Shift is an assumption, because we found no measurement. `fit` replaces these numbers with your own. It allows for what is slow on any layout (starting a word, digits and symbols), so that this is not blamed on the layer keys.
- **Discomfort**: points per symbol, 1 point = one press of the best home key. Key effort, neighbouring fingers and same finger use the published Colemak Mod-DH model, which is its author's judgement. The rest (stretches, scissors, redirects, same finger with one key between) is what layout designers commonly use; we found no time measurements for it.

The optimizer minimizes both together; `points_ms` sets the exchange rate (0 = only speed).

`kbopt weights` lists every weight with its range, its source, and whether it is measured, convention or assumption. To change some: `kbopt weights > w.txt`, edit, pass `--weights w.txt`.

When you score several layouts, kbopt also draws all weights at random from their ranges 4,000 times and shows how often each layout wins. It also shows how much worse than the best each one is on average. If no layout wins clearly it prints TOO CLOSE TO CALL.

**A layout is only as good as its data.** `compare/kbopt.txt` was made from code and documentation. On that kind of text it scores 3% better than Enthium v15, but on plain English 10% worse. Use your own recording, not our example. To compare known layouts fairly, first run `optimize` on each `compare/*.wish.txt` with your data: the finished files there were filled from different texts, and that alone can change the order. kbopt also has a home advantage in its own score; no other tool has judged its layouts yet.

Every symbol is scored as the keys you really press: layer key or Shift first, then the key. A hold is paid for once, when it starts. If the thumb that held a layer is needed next, that counts as the same finger twice.

Check: on the MonkeyRacer text, "Same-finger %, as layout sites count it" gives 0.92 for Graphite, the value its author publishes.

Not included: combos, one-shot keys and tap-hold misfires. Magic keys are not part of the score or of `optimize`; they have their own command, see below.

## Improve the layout you already know

    ./kbopt plan keys.tsv my-layout.txt

A new layout has to be learned all at once. `plan` instead improves yours in steps: each step is the best change that moves at most 4 symbols (`--moves`), and no symbol moves twice. It shows how much of the possible gain each step brings and writes `plan-1.txt`, `plan-2.txt` and so on. You can stop after any step. On our test texts, moving 4 keys of QWERTY gave more than a third of what a completely new layout would, and 12 keys two thirds ([details](docs/research.md)).

The layer keys stay, and `--` cells stay empty: write `??` in your layout for keys that `plan` may fill.

## The same symbol on two layers

    ./kbopt copies keys.tsv my-layout.txt

While you hold a layer key, an empty (`--`) key of that layer types what layer 0 has there, if your firmware has it as transparent (`KC_TRNS`). So `1.5` needs the layer key only once, and `score` counts it that way. If another symbol is in the way, a copy of `.` on that layer does the same. `copies` finds the useful ones. Expect around 1% at most.

## Magic key

    ./kbopt magic keys.tsv mine.txt

A magic key types something different after each key: after `u` it may type `e`, so that `ue` no longer needs the same finger twice. [Magic Sturdy](https://github.com/Ikcelaks/keyboard_layouts/blob/main/magic_sturdy/magic_sturdy.md) made the idea popular, and Oxeylyzer can search for such rules too. QMK calls it the [Alternate Repeat Key](https://docs.qmk.fm/features/repeat_key).

`kbopt magic` takes a finished layout, tries the key on every place of layer 0 that is empty or holds a rarely used symbol, and prints the best places, the rules, and the code for QMK. `--at RT1` tries one place only, `--rules 6` limits what you have to learn.

- The gain is computed from your pairs and triples with the same weights as `score`. It includes the way to and from the magic key.
- What was on the key has to move; that cost is not included.
- It assumes that you press the magic key without having to think. Nobody has measured that, so treat the gain as an upper limit.

## How the optimizer works

Simulated annealing on all layers together. It tries every possible choice of layer keys and drops the worse ones in two steps, then spends the last half of the time on the best two. Besides single swaps it also swaps whole finger columns. Moves are priced exactly from the 12,000 most frequent pairs and 12,000 most frequent triples; the final score uses all data. `--search ils` selects Oxeylyzer's method, which gave 1 to 2% worse results in the same time in a small test. More `--seconds` gives better results; a few percent between runs is normal.

Letters stay on layer 0 and off the thumbs unless you pass `--layer-letters` or `--thumb-letters`.

## License

MIT, see `LICENSE`. The layouts in `compare/` are the work of their authors, named in the `.wish.txt` files.
