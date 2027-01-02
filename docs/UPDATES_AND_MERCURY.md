# Updates and Mercury

## Updates

The header has a download/update icon beside Search. It stays dim while no update
is ready and lights in the theme accent when a verified update is available. Its
tooltip and screen-reader label announce readiness. Clicking it opens Updates and,
when ready, the restart warning; it never installs without confirmation.

Settings → Updates shows the installed version, update status, automatic-check
toggle and **Check for updates**. Release builds check GitHub Releases at startup
and every six hours while running. Development builds and incognito do not check
automatically. A check sends a generic user agent and ordinary network metadata
such as the IP address to GitHub; it sends no usage events, profile identifiers,
file paths, text buffers or Mercury receipt. Users can disable checks.

Readiness uses semantic versions and the release channel: stable installs do not
take previews. Metadata must contain the expected target, exact filename/version,
size and SHA-256, matching GitHub's asset digest. Download starts only after the
user presses Update, reads the interruption warning and chooses
**Download & restart**. Save unsaved work first: shells and agents may be
interrupted, and automatic process resumption has not been extensively tested.

The installer stages beside the installed package, verifies the download,
extracts bounded paths, validates the reported version and checks the platform
signature. macOS checks codesigning and signing-team continuity, plus Gatekeeper
for notarized releases. Windows requires valid matching Authenticode publishers.
Linux currently uses HTTPS and matching SHA-256 metadata; it has no independent
publisher-signature guarantee. A compromised release account is outside that
checksum boundary. No updater requests elevated privileges.

A helper waits for nus to exit, retains the previous installation beside it,
swaps the staged package into place and restarts. A failed second rename restores
the previous package. In-app updates explicitly continue the existing profile;
manually redownloading a bundle retains the separate new-install/import flow.
Held processes and locked files may prevent an update, especially on Windows.
Interrupted downloads leave the running install intact. A retained previous
package allows manual recovery if the new app cannot launch; successful process
launch is not a health check or automatic rollback of a bad release.

The release pipeline embeds the tag as the binary version. Publishing must
continue to produce the `nus-release` manifest in the GitHub release body and
GitHub asset digests. Missing or mismatched metadata makes that package unavailable
to the updater. Native signed-package installation tests on every OS are required
before calling automatic installation production-validated.

## Mercury

**Settings → Look → App icon** opens with **Standard** and the Newsreader n
on a new profile, including on nus 0.x. Click anywhere on the Standard card to
open its full-width list. Hover or use the arrow keys to preview Newsreader,
Plex, Plex Italic, Silkscreen, Bungee or Rubik Mono on the card. Click a row
or press Enter to select it. Escape cancels the preview. nus remembers your
choice while you use Mercury. The running app changes its icon without
altering the signed package. [Design your own icon](https://cbassuarez.com/nus.dev/icons/)
opens the design kit and submission instructions.

**Mercury** is available to profiles used with any 0.x build outside private
mode. Selecting the silver tile switches icons. **Watch reveal** shows the
animation separately. A fresh 1.0.0 or newer profile shows Standard alone.
Returning users keep their selection, including the old Automatic setting
when it represented a manual Mercury claim.

At startup on 0.x, nus records only the release version in
`profile/mercury.json`. For older profiles, a manual claim, an old 0.x
closure marker or an earlier 0.x version recorded at upgrade or import
also qualifies. An existing manual claim retains its original timestamp.
The receipt follows the profile through encrypted sync and backup. Sync
gives a prior manual claim priority over a new device's automatic receipt.
Private sessions neither issue nor use receipts.

Eligibility requires no network request, telemetry, account, identifier or
clock check. It is a local memento. Deleting the profile without retaining
a backup or synced copy loses the record, and editing local files can
change it.

The reveal uses the Tidal Mercury artwork with two beads at the orbit tip.
A white cyclorama, contact shadow and twinkling stars surround the icon.
A dither pattern follows the pointer and dissolves over 2.3 seconds.
Reflections follow the strokes while the silhouette stays fixed. Continue
or Escape returns to Settings. Enter and Space activate Continue. Reduced
motion shows the still scene immediately. Screen readers receive a modal
tree containing only the Continue action.

On macOS, selecting or launching with Mercury draws a new silver shell over
the current Dock icon. A bead feeds the liquid front through the stems, arch
and orbit, collecting the two orbital beads last. The base retires as the
coating completes. Only the current construction frame is decoded. The Dock
settles on the still artwork and the animation timer stops. macOS controls
the bounce. Finder and the closed app retain the distributed icon. Other
desktop launchers keep the still icon.

References: [GitHub Releases API](https://docs.github.com/en/rest/releases/releases),
[GitHub asset digests](https://github.blog/changelog/2025-06-03-releases-now-expose-digests-for-release-assets/).

See [verification results and remaining native release gates](UPDATES_SECURITY_VERIFICATION.md).

## Multi-version continuity

The compatibility gate, profile generations, recovery action and release maintenance
policy are documented in [Multi-version support](MULTI_VERSION_SUPPORT.md). Those
checks extend the original package-only backup behavior described above.
