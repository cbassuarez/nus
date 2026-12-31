# First arrival

The first opening lasts about 4.87 seconds. A single transparent window carries
the launch card, profile setup and workspace. **Skip**, Enter, Space and Escape
go straight to setup. Reduced motion and Still show a stationary mark for
0.45 seconds. None bypasses the sequence. Completion and skipping write the
same arrival-seen marker. Secondary windows skip first arrival.

The renderer plays a 14.6-second animation at three times its authored speed.
The `arrival` shot command uses the original timestamps so capture scripts can
still address the same frames.

| Elapsed seconds | Authored seconds | What appears |
| --- | --- | --- |
| 0–0.42 | 0–1.25 | The card opens from a fine line against a field of stars. |
| 0.42–1.47 | 1.25–4.4 | Acceleration lengthens the star trails. |
| 1.47–2.13 | 4.4–6.4 | Trails shorten to points. A separate constellation forms the italic n. |
| 2.13–2.87 | 6.4–8.6 | A star in the signal color orbits the n. |
| 2.87–3.23 | 8.6–9.7 | The star leaves the fading card and reaches the outline. |
| 3.23–4.25 | 9.7–12.75 | The star draws the profile card or window perimeter. |
| 4.25–4.87 | 12.75–14.6 | The profile card appears first, followed by the workspace behind it. |

The expensive star choreography is baked offline at 120 Hz into a 4.45 MB
compressed vector bank. It expands to 10.87 MB before the first visible frame.
Playback interpolates adjacent samples, without particle simulation, random
generation, glyph rasterization, per-frame image decoding or disk reads. A 512px
prebaked mark and the cached workspace scene are released with the splash.
Background maintenance is deferred and unfocused 50 ms pacing is bypassed during
first arrival. The clock stays tied to elapsed time, so delayed frames do not
queue up or lengthen the ceremony. Geometry adapts to the current window size.

Regenerate assets with
`cargo run --manifest-path spikes/composite/Cargo.toml --example hyperdrive-bake`.
The baked sample regression verifies quantized positions against the authoring
curves. Runtime drawing still requires CPU/GPU scheduling; no desktop application
can guarantee uninterrupted presentation during an OS stall or exhausted GPU.
No image downloads, movie playback, added sound, or persistent animation timer.

`cargo test --manifest-path spikes/composite/Cargo.toml --bin composite hyperdrive::tests`
checks forward-only braking, separate star populations, perimeter continuity and
phase bounds. For a fresh profile in a disposable background app, run
`python3 scripts/run-background.py --first-run --app dist/nus.app tests/first-run/profile.shot`.
This checks the skip button, profile inputs, keyboard navigation, import review,
terms and the handoff to Welcome. It avoids native choosers and remote sign-in.
Arrival screenshots retain transparency. Page and document captures stay opaque.

Native validation is on macOS 15.6. Windows/Linux compositors and macOS 26 visual
appearance require their own runs. A compositor without transparent surfaces
cannot reproduce the desktop-visible handoff.
