# How long is an astronaut?

JavaScript reports `"👩‍🚀".length` as **5**. The string has three Unicode
code points, a woman, a zero-width joiner and a rocket. Together they take
five UTF-16 code units and form one grapheme cluster. Cutting at the first
code unit breaks the emoji. Cutting after the first code point leaves 👩.

[![The label editor and MDN above two independent terminals in nus.](tiles.webp)](tiles.webp)

## Try it in nus

With nus on your PATH and Node.js 22.13 or newer installed, run these
commands from the root of this checkout. No packages are required.

```sh
cd docs/media/glyph
nus open glyph.nus.luau
```

The [layout](glyph.nus.luau) opens [labels.mjs](labels.mjs) and the
[MDN reference for Intl.Segmenter](https://developer.mozilla.org/en-US/docs/Web/JavaScript/Reference/Global_Objects/Intl/Segmenter).
It also runs two commands in this folder.

- `node --test --watch` runs [five tests](labels.test.mjs) again when you save.
- `node counts.mjs` prints [six examples](counts.mjs) and returns to the prompt.

To follow the [recording](tiles.gif), run `node counts.mjs | grep astronaut`
in the second terminal. In PowerShell, use `node counts.mjs | Select-String astronaut`.
The three columns should read **5**, **3**, and **1**. Run `node counts.mjs`
again for the full table.

To see what those numbers mean for a label, run `node` in the same terminal
and enter these lines.

```js
const { clip } = await import("./labels.mjs")
const label = "👩‍🚀 Ada"
label.slice(0, 1)  // an unpaired surrogate
[...label][0]      // "👩"
clip(label, 1)     // "👩‍🚀"
```

Type `.exit` to leave the REPL. Press Ctrl+C in the first terminal to stop
the watcher.

[Back to the README](../../../README.md#two-terminals-one-tiny-bug)
