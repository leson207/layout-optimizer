# What is known, what is missing, and what kbopt does about it

Collected in January 2027. "Measured here" means on 1.4 million characters of English documentation and
as much Python code, not on a recording of a real person. Shares are of the total score.

## What typing studies agree on

- Letter pairs typed by different hands or fingers predict speed better than repeated letters do ([Dhakal 2018](https://userinterfaces.aalto.fi/136Mkeystrokes/), 168,000 people).
- Most fast typists press the next key before the last one is up, for 40 to 70% of their keys; slow typists almost never do (same study).
- We found no measurement of what a layer key costs. kbopt assumes 100 ms until `fit` measures yours.

## How others solve it

- Choosing places for symbols by how often they follow each other is a quadratic assignment problem. For high quality targets simulated annealing beats tabu search on it ([Paul 2010](https://arxiv.org/abs/1010.0157)). kbopt uses annealing.
- [dariogoetz's optimizer](https://github.com/dariogoetz/keyboard_layout_optimizer) handles layers with hold, one-shot and long-press keys, and turns a symbol on a layer into several key presses, as kbopt does.
- Oxeylyzer searches for magic key rules together with the letters. `kbopt magic` finds them for a finished layout.
- Hand-made symbol layers put `!=`, `->` and `()` on rolls, repeat `,` and `.` in the places of the base layer, and group related keys ([Getreuer](https://getreuer.info/posts/keyboards/symbol-layer/index.html)).

## The problem nobody solves: getting there

Getreuer advises against optimizers for symbol layers, because the results look random, are hard to learn, and one small
change reshuffles everything. A [learning model from Aalto](https://userinterfaces.aalto.fi/wp-content/uploads/pn1601-jokinenA-1.pdf)
supports the worry: on a touchscreen, relearning took it about 6 hours for Dvorak, and a layout with few changes hurt least.
Still, the optimizers we looked at answer "what is best?" and not "what should I change first?".

`kbopt plan` answers that. Each step is the best improvement that moves only a few symbols, and a symbol never moves twice.
Measured here on a Sofle, 4 symbols per step:

| symbols moved | QWERTY: share of the possible gain |
|---|---|
| 4 | about 37% |
| 8 | about 56% |
| 12 | about 66% |
| 20 | about 77% |

Three runs with different seeds gave the same steps. From Colemak-DH, 9 symbols gave only 24%: a good layout has no cheap gains left.
The price is that steps do not lead to the best layout there is, because early moves are never taken back.

## Smaller ideas, measured before building

| Idea | Worth | Result |
|---|---|---|
| Keep the layer key down and type through an empty (transparent) key, as in `1.5` | 1% on stock layouts, up to 0.2% on optimized ones | in the score |
| The same symbol on a second layer | at most 0.4 to 1.6% | `kbopt copies` |
| Redirects and skips do not count when a layer key or Shift comes between | 0.2 to 0.3% | in the score and the search |

## Still open

- One-shot layer keys and Shift. A tapped key frees the finger, but a forgotten one is a mistake; we found no numbers for either.
- A magic key or copies as part of the search instead of afterwards.
- Overlapping presses. The recording has only the times between presses, not releases.
- Whether the plan is easier to learn in practice. Nobody has tried it yet.
