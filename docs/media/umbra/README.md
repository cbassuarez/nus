# A shadow across Texas

[![Five modeled views of the Sun in Dallas and five in Houston, beside the sky over Dallas in nus.](eclipse.webp)](eclipse.webp)

The terminal and Home both use [nus-astro](../../../crates/astro/src/lib.rs).
The example computes the April 8, 2024 solar eclipse from the position of
each observer. The first command prints the time of maximum coverage in
UTC and the duration of totality, if any. See [The real sky](../../SKY.md)
for the model’s accuracy.

## Draw the two rows

From the repository root, use Rust and Node.js 22 or later in a terminal
that supports the Kitty graphics protocol. Allow at least 53 columns.

```sh
cargo run -q -p nus-astro --example shadow
cargo run -q -p nus-astro --example shadow -- Dallas | node docs/media/umbra/track.mjs
cargo run -q -p nus-astro --example shadow -- Houston | node docs/media/umbra/track.mjs
```

The [Rust example](../../../crates/astro/examples/shadow.rs) samples the sky
at maximum coverage and 35 and 70 minutes on either side. Each row uses
its own city’s maximum. [track.mjs](track.mjs) draws each view with the
local zenith up. It checks the fraction of the solar disc hidden in the
image against the geometric calculation to within 0.2 percentage points.

The center images show the difference. In the model, Dallas reaches
totality at the selected coordinates (32.7767° N, 96.797° W). In Houston
(29.76° N, 95.37° W), the Moon covers about 94% of the disc at most.

## Compare with Home

Set the Place in nus to the Dallas coordinates. Choose **The sky** as
your Home artwork. Scroll over the sky to move in time, or use Shift
for days and Alt for months. Type `sky` to see the almanac. Escape
returns to the present.

For the screenshot, we set the isolated Home clock to April 8, 2024 at
18:42:43 UTC and tiled Home next to the shell. The images illustrate the
model’s geometry. They are simulated views.
