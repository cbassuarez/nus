# nus

<p align="center"><em>terminus</em>: the endpoint. the last terminal emulator, multiplexer, and browser you’ll install.</p>

<p align="center">
  <a href="https://github.com/cbassuarez/nus/releases/latest">Download</a> ·
  <a href="docs/PRODUCT.md">Product</a> ·
  <a href="docs/ARCHITECTURE.md">Architecture</a> ·
  <a href="SECURITY.md">Security</a> ·
  <a href="CONTRIBUTING.md">Contributing</a>
</p>

<p align="center">
  <a href="https://github.com/cbassuarez/nus/releases/latest"><img alt="Latest stable release" src="https://img.shields.io/github/v/release/cbassuarez/nus?label=stable"></a>
  <a href="https://github.com/cbassuarez/nus/actions/workflows/ci.yml"><img alt="CI on main" src="https://github.com/cbassuarez/nus/actions/workflows/ci.yml/badge.svg?branch=main"></a>
  <a href="LICENSE"><img alt="License: MIT" src="https://img.shields.io/github/license/cbassuarez/nus"></a>
</p>

[![A Clifford attractor in the nus browser beside a terminal histogram of step lengths. The sidebar tracks four simulated agents.](docs/media/readme-orbit.png)](docs/media/readme-orbit.png)

<p align="center"><sub>The browser draws a Clifford attractor while the terminal plots the distances between successive points.</sub></p>

<p align="center">
  <a href="docs/media/readme-browser.mp4">Watch the browser workflow</a> ·
  <a href="docs/media/readme-shell-page.mp4">Watch a shell start its page</a> ·
  <a href="docs/media/readme-orbit.png">Full-resolution still</a>
</p>

## What nus is

A terminal, browser, editor, local processes and an optional assistant usually live in separate applications even when they belong to the same task. nus gives them one window model: Spaces → tabs → splits. A shell and a page are peers; a URL typed at a prompt can open beside it, and the ports board can map a listener back to the shell that owns it.

<table>
  <tr>
    <td width="33%"><strong>shell + page</strong></td>
    <td width="33%"><strong>editor</strong></td>
    <td width="33%"><strong>Hatch</strong></td>
  </tr>
  <tr>
    <td>
      <a href="docs/media/readme-workspace.png"><img alt="A running development server beside its working counter page in nus" src="docs/media/readme-workspace.png"></a>
    </td>
    <td>
      <a href="docs/media/readme-editor.png"><img alt="The counter's JavaScript source in nus's native editor" src="docs/media/readme-editor.png"></a>
    </td>
    <td>
      <a href="docs/media/readme-hatch.png"><img alt="Hatch showing a running development server and finished project checks" src="docs/media/readme-hatch.png"></a>
    </td>
  </tr>
</table>

## What it does

- **Terminal:** its own VT core (`crates/vt`), GPU-rendered, Kitty keyboard
  protocol, Kitty/iTerm2/Sixel images, OSC 133 blocks with lamps, folds and a
  share page, OSC 9;4 progress in the sidebar and taskbar, mouse reporting,
  DECRQSS/XTGETTCAP/XTVERSION.
- **Browser:** Chromium (CEF) rendered offscreen and composited by us. Native DevTools,
  a reader, per-site rules, ad blocking in the request handler,
  userscripts, containers, our own picture-in-picture. **No Chrome
  extensions today** — windowless CEF cannot host them; [docs/EXTENSIONS.md](docs/EXTENSIONS.md)
  explains the wall and the routes through it.
- **Incognito:** ⇧⌘N on macOS or Ctrl+Shift+N on Windows/Linux opens a private
  browser window with temporary cookies and storage, no saved browsing history
  or session restore, and downloads kept on disk. See [privacy and diagnostics](docs/PRIVACY_AND_DIAGNOSTICS.md).
- **One window model:** Spaces → tabs → splits. A shell and a page are peers;
  a URL typed at a prompt opens beside it. Stacks, folders (GitHub, ports,
  files), tiles, peeks, a compact mode, a quick terminal (the hatch).
- **An editor pane** on ropey with tree-sitter colour and a language-server
  client (`crates/lsp`); the prompt line gets a language server too.
- **The ports board:** what's listening, who owns it (down to the shell that
  started it), and what to do about it.
- **[Assistants](docs/ASSISTANTS.md)** for questions, terminal sessions and work in
  a separate checkout. Review the context before sending it. Sharing a page
  or tab list requires a fresh choice for each request.
- **Remote control:** `nus ls · open · edit · launch · send-text · theme ·
  hatch · block · ask …` from any shell or script (`crates/cli`); rules can
  drive the window too.
- **Layouts as Luau files**, shell integration that rides over ssh, a
  Broadsheet look with a look studio and twenty stock themes.
- **Config:** sandboxed Luau (`rules.luau`) for rules, folders, chains, skills,
  ports, blocks, grouping, layouts.
- **A local profile, not an account:** a name, a face, the day it began,
  in a file in a folder on your machine. No server, no telemetry, nothing
  sent; the card that sets it up says so.
- **Sync without an account:** the profile on more than one device, sealed
  with a key you copy, carried by a folder you already sync or a private git
  remote. See [profile sync](docs/SYNC.md) for the merge rules.
- **[Personal Notes](docs/NOTES_HISTORY_SYNC.md)** with full local revision
  history and optional encrypted sync. Compare independent edits, resolve a
  conflict or restore an earlier version while keeping later edits.
- **Targets:** Windows 11 (daily), macOS (Apple silicon) and Linux (Wayland +
  X11).

## A few surfaces

<table>
  <tr>
    <td width="50%"><strong>Home</strong></td>
    <td width="50%"><strong>Command history</strong></td>
  </tr>
  <tr>
    <td>
      <a href="docs/media/readme-home.png"><img alt="nus Home with saved commands, a project and a resumable development session" src="docs/media/readme-home.png"></a>
    </td>
    <td>
      <a href="docs/media/readme-history.png"><img alt="nus command history with searchable commands, output and a navigation map" src="docs/media/readme-history.png"></a>
    </td>
  </tr>
</table>

The screenshots and silent fourteen-second videos above come from the native
macOS app in the Blueprint theme. Click any screenshot for its original pixels.

## Status

[Download the latest stable release](https://github.com/cbassuarez/nus/releases/latest) or read [what changed in 0.0.4](docs/releases/v0.0.4.md).

| Platform | Target | Stable installation |
| --- | --- | --- |
| macOS | Apple silicon | Unzip the notarized Mac package and move nus.app to Applications. |
| Windows 11 | x86-64 | Run the signed `-setup.exe` installer. |
| Linux | Wayland + X11, x86-64 | Install the `.deb` on Debian or Ubuntu, or extract the `.tar.gz` archive. |

Check the package against `SHA256SUMS.txt` on the release page. Stable and preview use separate profiles.

### Command line

Every channel installs the same command, `nus`: on its own it opens nus, and
inside or outside nus it drives the running app (`nus open <url>`, `nus ls`,
`nus --help`).
It also looks after its own copy, with no running nus needed: `nus version`,
`nus update` (`--check` to only ask), `nus doctor` (what could keep nus from
working here, each with its fix), `nus uninstall` (the profile stays unless
`--everything`), `nus channel preview|stable [--carry]` (the other channel
beside this one, settings carried over if asked) and `nus logs [--bundle]`
(where the logs are; a report with secrets, addresses and home paths
removed). Syncing between your devices — pairing, the paper key, devices,
rotation, conflicts, restore — is `nus sync …` (docs/SYNC.md).

### Preview packages

The commands below opt into the preview channel.

macOS (Homebrew):

```sh
brew install cbassuarez/tap/nus@preview
```

Windows (winget):

```sh
winget install cbassuarez.nus.Preview
```

Debian and Ubuntu (apt; updates arrive with your system updates):

```sh
sudo curl -fsSLo /usr/share/keyrings/nus-archive-keyring.gpg https://github.com/cbassuarez/nus/releases/download/apt-preview/nus-archive-keyring.gpg
sudo curl -fsSLo /etc/apt/sources.list.d/nus-preview.sources https://github.com/cbassuarez/nus/releases/download/apt-preview/nus-preview.sources
sudo apt update && sudo apt install nus-preview
```

[Browse all releases](https://github.com/cbassuarez/nus/releases) for individual preview downloads.

### Website installers

The website scripts check release hashes and use apt where available. For a specific version and channel, use the GitHub release page above.

```sh
curl -fsSL https://cbassuarez.com/nus.dev/install.sh | sh
```

```powershell
irm https://cbassuarez.com/nus.dev/install.ps1 | iex
```

## What this is, and isn't

nus is my terminal and my browser. I built it for one user (me!) the way I
want it, and I use it every day. I made it for personal and professional work, because none of the popular cross-platform tools integrated with the popular cross-platform browsers. I leave it FOSS as someone else might get some use out of this.

That means:

- **I decide the design.** The product decisions live in [docs/PRODUCT.md](docs/PRODUCT.md)
  and [docs/DESIGN.md](docs/DESIGN.md); each "settled" pass there is a decision
  already made. A change that contradicts them is out of scope, however good.
- **Feature requests are welcome.** Describe the problem you want to solve;
  requests inform development without promising implementation. Check whether
  a setting, `rules.luau`, a theme or a layout already covers it.
- **I read bug reports and small fixes.** A crash with a reproduction, a
  platform build fix, a typo, a wrong doc: very much welcome. I’ll try to stamp out bugs as quickly as they come in. See
  [CONTRIBUTING.md](CONTRIBUTING.md) before opening anything, and email contact@cbassuarez.com for secured/responsible disclosure of vulnerabilities. There are limited funds available (I am one person, funding this by themselves, though I am awaiting extra funding to establish an actual program).
- **Stable and preview channels.** See the [maintenance policy](docs/MULTI_VERSION_SUPPORT.md)
  for supported stable versions. Preview builds are for early testing.

## Building

Requires stable Rust (`rustup`), plus:

- Windows: VS 2022 with the *Desktop development with C++* workload.
- macOS: Xcode command line tools.
- Linux: `build-essential pkg-config libwayland-dev libxkbcommon-dev libgtk-3-dev`.

```
scripts/fetch-cef.sh              # the CEF binary matching vendor/cef-rs, into vendor/cef
export CEF_PATH=$PWD/vendor/cef   # see vendor/cef-rs/README.md for per-OS library paths
cargo build                       # the workspace crates
cd spikes/composite && cargo build   # the app (still called the composite spike)
```

`spikes/composite` is the app; it moves into `crates/app` when the spike is
done. See [docs/SPIKES.md](docs/SPIKES.md) for what was de-risked and
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for the decisions.

On macOS, [run background checks and send agent pings](docs/BACKGROUND_CHECKS.md)
through Hatch and the menu bar. A window request can wait for approval while you
keep working in another app.

## Credits

Phosphor Icons (MIT), IBM Plex Mono (OFL), Newsreader (OFL), the Chromium
Embedded Framework (BSD), tree-sitter and its grammars (MIT), ropey (MIT),
Neovide's cursor renderer and neoscroll's easings (MIT, ported). See
[NOTICE](NOTICE).

## License

MIT. See [LICENSE](LICENSE).
