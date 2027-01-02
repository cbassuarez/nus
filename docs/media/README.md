# Screenshots and films

## Experiments

The [Clifford study](chaos/README.md) includes the program, the second
calculation, and a [portable recording](chaos/replay.html) of the five
commands used to check the table. Download the HTML file to use the
session player offline.

[Watch it draw](chaos/clifford.gif) · [Still](chaos/clifford.webp) · [CSV viewer](chaos/csv.webp) · [History search](chaos/history.webp)

The [label example](glyph/README.md) opens the JavaScript editor, MDN,
a test watcher and a second shell in [four tiles](glyph/tiles.webp).
In the [terminal recording](glyph/tiles.gif), the Smear cursor follows a
command recalled from shell history. The right terminal filters the table
to one row, clears the screen, then runs the full count again. The tests
keep watching in the left terminal.

The [eclipse study](umbra/README.md) shows the same calculation from
two sides of nus. The terminal draws the silhouettes through the Kitty
graphics protocol. Home draws the [sky over Dallas](umbra/eclipse.webp).

## Themes

Each view shows the same verification run and the same line in
`clifford.mjs`. The loop in these screenshots now lives in
[orbit.mjs](chaos/orbit.mjs), shared by the shell and the browser.
Choose **Settings → Look → Themes** to try the themes.

[Terminus](themes/terminus.webp) · [Catppuccin](themes/catppuccin.webp) ·
[Canopy](themes/canopy.webp) · [Vermilion](themes/vermilion.webp) ·
[Blueprint](themes/blueprint.webp) · [Carbon (OLED)](themes/carbon.webp)

More comparisons · [Folio](themes/folio.webp) · [Citron](themes/citron.webp) · [Indigo](themes/indigo.webp)

## Ridge Press

Follow a set of three mountain prints from the first color proof to the
notes for the printer. The server stays open in the first tab. The tenth
tab holds the browser preview alongside the shell, editor or notes.

[Color proof](terminus/workspace.webp) · [Editor](terminus/editor.webp) ·
[Print notes](terminus/notes.webp) · [The same notes in Folio](terminus/folio.webp)

[![The Terminus palette in Look, with the print checklist still open in the sidebar.](terminus/colors.webp)](terminus/colors.webp)

[Look → Colors](terminus/colors.webp) · [Look → App Icon](terminus/icon.webp)

## Capture notes

The experiments and theme comparisons use the macOS 0.0.4 build in
isolated profiles with the palette, fonts and frame that became Terminus.
Ridge Press uses a macOS development build with Terminus built in.
Terminus uses 56% opacity for panes and toolbars. The other themes use
their own settings.

The [animated icon](nus-dock.png) uses the six Standard Dock faces at
the app’s launch cadence with a pause on Newsreader. It stays in place.
The README requests still images for the icon and both recordings
when the reader prefers reduced motion.

The [Clifford recording](chaos/clifford.gif) shows six seconds of drawing
in an eight-second loop. The browser steps through the same eight million
points as the shell. NUS sampled the drawing at fixed times.

The [four-pane GIF](glyph/tiles.gif) runs for 8.4 seconds at 25 fps.
NUS recorded the session at 60 fps with a block cursor and Smear enabled.
The last half-second blends back to the opening frame while the prompt
is idle.

The native capture includes the transparent window surface. AppKit draws
the three window buttons separately, so the export renders those controls
at the positions reported by nus. Each lossless 2976 × 1896 WebP includes
the illustrated desktop behind the window. This keeps the transparency
visible on both light and dark pages.

## Earlier Clifford attractor

[![A Clifford attractor beside a histogram of the distances between points.](readme-orbit.png)](readme-orbit.png)

The browser draws a Clifford attractor and the terminal plots a histogram
of step lengths. Both use the same sequence of 2.5 million points. The
sidebar shows four simulated agents from the `ledgerprep` test fixture.

The macOS build of nus 0.0.4 captured two tiled tabs in an isolated profile
with `NUS_SHOT`, the Catppuccin theme and chrome opacity set to 66%.
The 2640 × 1356 export places the transparent window over a gradient
from amber through violet to teal.

SHA-256 `e66ff371c83b2bbdc67ba99dc80f0c19e908988ea532dc60576cf13a53a0348f`

## Browser and feature captures

The October 4, 2026 README used native macOS captures from the same Hello World
project shown on the nus site. The images retain their original PNG pixels;
the GIF and H.264 videos are the site's existing exports, copied without
re-encoding. All files are local to this repository so the README also works
from a checkout.

| File | Content | Format |
| --- | --- | --- |
| [readme-browser.gif](readme-browser.gif) | Page → counter → native Find → source → kept page | 960 × 652, 12 fps, 14 seconds |
| `readme-browser.mp4` | The same continuous browser workflow | 1600 × 1086, 30 fps, H.264 |
| `readme-shell-page.mp4` | Start a server in the shell, open its page, click the counter | 1600 × 1086, 30 fps, H.264 |
| [readme-browser.png](readme-browser.png) | Browser video's full-resolution poster | 2240 × 1520 PNG |
| [readme-workspace.png](readme-workspace.png) | The development server beside its working page | 2240 × 1520 PNG |
| [readme-editor.png](readme-editor.png) | The counter's JavaScript in the native editor | 1433 × 957 PNG |
| [readme-hatch.png](readme-hatch.png) | A running server and finished project checks | 1920 × 936 PNG |
| [readme-home.png](readme-home.png) | Saved commands, project and resumable session | 2105 × 1246 PNG |
| [readme-history.png](readme-history.png) | Searchable commands, output and navigation map | 1176 × 1208 PNG |

Capture uses the application's `NUS_SHOT` compositor, disposable profiles,
the Blueprint theme, cleared hover hints and disabled port toasts. The lossless
recordings run at a fixed 60 fps. These are paced demonstrations, not latency
measurements. The videos are silent, H.264, yuv420p, CRF 19, with faststart;
the GIF uses a 128-color palette.

`manifest.json` records the imported names, original names, dimensions,
durations, build hash, file sizes and SHA-256 hashes. The two copied provenance
files retain the original capture and interaction checks, script hashes and
export hashes from `nus-site/assets/films`. They identify a capture build at
`765a4d201493b0e0c682c7d5beb305fc32a6df5c` with capture changes; this is not a
claim that the frames came from the packaged `v0.0.3-preview.1` release.

The earlier September 18 images remain available for historical references.
Their original manifest is `manifest-2026-09-18.json`. `shots.txt` and
`scripts/shots.ps1` describe that earlier capture set; rerunning them does not
reproduce these October recordings.
