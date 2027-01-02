# Where did the two peaks go?

[![Eight million steps on the Clifford map, with their lengths plotted in the shell.](clifford.webp)](clifford.webp)

[Watch the attractor take shape](clifford.gif) · [Full-size still](clifford.webp)

## Replay the session

Download [replay.html](replay.html) and open it in a browser. It includes the
five commands from the **Bin widths** tab, their output, a still of the table,
and the nus terminal player. Everything runs locally. Replaying a command
shows its recorded output without executing it.

Search for `1207901` to find the command that sorted the rows. Clear the
search and select `node verify.mjs` to see the table alongside the check.
Choose **Play this command** to watch it run.

## Run it in nus

Copy [clifford.mjs](clifford.mjs), [orbit.mjs](orbit.mjs), [plot.mjs](plot.mjs),
and [verify.mjs](verify.mjs) into one folder. Open a shell there with
Node.js 22 or later. No packages are required.

```sh
node clifford.mjs --csv
```

Open the printed loopback address beside the terminal. Watch the first
few dots grow into the full attractor over six seconds. The browser
enlarges the early points for visibility, then fades those highlights as
the density builds. Reload to draw it again. With reduced motion enabled,
the browser shows the finished plot directly.

The command writes `steps.csv` once and serves the page until you press
Ctrl+C. If you already have the table, omit `--csv` to keep it.

In another tab, open a shell in the same folder and run the following check.

```sh
node verify.mjs
```

Open `steps.csv` from Files. Click row 11 to link to the largest group in
this run. The **Lower** and **Upper** columns count steps on either side of
the split. Each interval includes its lower endpoint and excludes its upper
endpoint.

[![The table at row 11 and the results of eight consecutive checks.](csv.webp)](csv.webp)

## Read the result

Start at (0, 0), discard 1,024 iterations, and measure the Euclidean distance
between successive points for another eight million steps. Each terminal bar
counts steps in an interval of width 0.1. The plot uses the same color scale
for the mean incoming step length at each pixel. Brightness follows the
logarithm of local point density. Each point contributes to its four nearest
pixels with bilinear weights.

On Node.js 22.22.0 on Apple silicon, the two most common intervals were
[1.9, 2.0) and [2.2, 2.3). Pairing adjacent bars changes the result.

| Interval | Lower | Upper | Total |
| --- | ---: | ---: | ---: |
| [1.8, 2.0) | 276,598 | **905,025** | 1,181,623 |
| [2.0, 2.2) | 548,198 | 659,703 | **1,207,901** |
| [2.2, 2.4) | **875,754** | 308,090 | 1,183,844 |

The two middle counts add up to more than either peak paired with its
neighbor. The second script recomputes each distance with `Math.hypot` and
checks the table. All eight consecutive million-step segments of this
trajectory gave the same three leading intervals. Tiny differences in the
trigonometric functions can change the exact counts on another machine.
