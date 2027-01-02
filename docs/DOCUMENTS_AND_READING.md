# Documents, reading, and PiP

The [first arrival](HYPERDRIVE.md) lasts just under five seconds. A constellation
forms the n, and an orbiting star draws the outline of the profile card.
Click **Skip** or press Enter, Space or Escape to continue immediately. Reduced
motion and Still show a brief stationary mark. None skips the introduction.
Completion and skipping share the persistent arrival marker. Secondary windows
do not replay it.

## One reading list

The pinned Reading list, command palette and welcome page use the same
`profile/library` store. The starting nus.dev link is an ordinary item seeded
once; removing it is remembered. Existing saved copies and reading positions
remain compatible.

Use **Add item**, or right-click the list's background, to add a web link, an
absolute local path, or a note. A note has a title and text, with its link field
left empty. Right-click an item to edit its title, link and personal notes, open
its original or offline copy, archive it, mark it finished, or remove it. Right-
click a browser page or document to save it to the same list. Search includes
personal notes as well as title and source.

The form uses Tab/Shift-Tab to move between fields and actions, Ctrl/Cmd+Enter to
save, and Escape to cancel. Notes accept multiline typing and paste. Saving an
edit checks the revision shown when the form opened; concurrent edits are not
overwritten. Source changes invalidate that source's old offline copy and
position. Editing a link does not fetch it. Notes are stored locally; an offline
article's personal notes appear above its saved text.

## File viewers

Markdown (`.md`, `.markdown`, `.mdown`), JSON, CSV/TSV, and text/log files opened
from Files or a local file URL can use the built-in viewers. Explicit editor
commands still open the source. A document's context menu includes **Edit
source**. Reload reads the current file from disk.

The address remains the original file URL. Relative Markdown images and links,
including `../` paths and encoded filenames, resolve against that file. Links to
other supported documents use their viewer too. Returning to the same file from
Files after following a heading, row or line link keeps your place.

- Markdown has an indented contents list with separate targets for repeated
  headings. Wide tables scroll within the page. Task lists, code fences and
  footnotes render inline. HTML written inside Markdown displays as text.
- JSON shows collapsible objects and arrays in file order, including repeated
  keys and the exact spelling of numbers. **Source** shows the original JSON
  with its own indentation. Invalid JSON shows the parse error and marks the
  reported line when line numbers are available.
- CSV and TSV keep headings and row numbers visible as you scroll. Click a
  row number to link to a data record (`#R2` for the second). Quoted multiline
  cells stay in one record. A mark beside a row number means its field count
  differs from the first record. Hover over that row for the counts.
- Text and log files up to 20,000 lines have clickable line numbers (`#L12` for
  line 12). Longer files use a single text block so the entire log stays readable.

**Settings → File viewers** controls:

- A master switch and a switch for each format.
- App colors, always-light Paper, or always-dark Ink.
- Body font, text size, page width, line spacing and long-line wrapping.
- Contents, local images, remote images and CSV headings.

Local images are on by default. Remote images are off until enabled; enabling
them permits requests to the linked servers. Document scripts, frames, forms,
and embedded active content are blocked. Reading preferences and colors update
in place, keeping expanded sections open. Changes to headings, contents or
image policy reload the affected format.
Files are bounded to 8 MiB and UTF-8, with or without a byte order mark.
CSV and TSV are bounded to 10,000 records and 100,000 cells. Oversized or
unreadable files show an explanation and remain available through Edit source.
JSON's tree displays up to 20,000 nodes and 32 nesting levels. The full source
remains available when the tree reaches either limit.

## PiP

The floating window follows the stream's intrinsic aspect ratio, including
portrait video and source changes. Edge, wheel, pinch, and native resizing keep
that ratio; pixel rounding does not accumulate into shape drift. CSS player
letterboxing is excluded from the sampled picture, and the top band overlays
the picture. `scripts/check-pip-aspect.py` checks these paths with local streams.

**Settings → Browser → Picture in picture** has independent switches for opening
PiP when leaving the app or video tab, and closing it on app focus, window click,
window restoration, or return to the video tab. Both automatic opening switches
are on by default; all return-close switches are off.

Automatic PiP waits briefly for focus to settle. On macOS, moving the key
window within nus, using a menu extra, or activating Finder (including a click
on the desktop) leaves the video in place. Switching to another regular app,
hiding nus or minimizing the source window can open PiP for eligible playback.
Switching apps during fullscreen playback also releases the fullscreen desktop.
When a page puts its player in fullscreen, even a muted movie can follow you.
Ordinary muted previews stay on the page. For protected video, nus waits for
WebKit to return the player before moving it into PiP. Manual close cancels
pending automatic requests.

New Tab from a fullscreen player leaves the page presentation and opens
your chosen start destination. With the default prompt you get a fresh tab,
even when Home shares a split with the video.

While PiP has keyboard focus, playback keys and close still work. Browser
shortcuts such as Reload cannot reach the source. The return button sits over
the visible player in Chromium, leaving the rest of the page interactive.
WebKit moves its single live view into PiP and centers the return button in the
vacated pane. Returning restores that same view.

## Checks

- `cargo test --manifest-path scripts/library-check/Cargo.toml`
- `CEF_PATH=$PWD/vendor/cef cargo test --manifest-path spikes/composite/Cargo.toml --bin composite hyperdrive::tests`
- `python3 scripts/check-documents-reading-pip.py /path/to/nus.app`
- `python3 scripts/check-window-pages.py /path/to/nus.app`
- `python3 scripts/check-webkit-pip.py /path/to/nus.app`
- `python3 scripts/check-reading-arrival.py /path/to/nus.app`

The macOS focus regressions combine simulated focus events with hiding nus.
The local PiP video fixtures require ffmpeg. Actual OS
application switching, minimizing and restoring require a desktop check in
addition to these deterministic cases. Windows and Linux require their own
native runs.

### Earlier document and reading checks

The isolated native checks passed for all four formats, local Markdown images
and linked documents, theme override and format disabling, reading add/edit/
cancel at 1200 and 480 logical pixels, PiP keep/close return policies, and the
introduction in Paper and Ink. Screenshots were inspected. The earlier Finder switch check
predates the desktop exception described above.

The production-module harness passed 75 tests. The complete app unit run passed
242 tests with one ignored; three TLS-server tests failed inside the sandbox,
then passed in a six-test rerun with local socket access. The arrival timing
regression also passed. The macOS review bundle was built and ad hoc signed in
`/tmp/nus-feature-review.app`; the repository’s existing distribution bundle was
not replaced.
