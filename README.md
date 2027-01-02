<h1 align="center">
  <picture>
    <source media="(prefers-reduced-motion: reduce)" srcset="assets/icon/nus-256.png">
    <img src="docs/media/nus-dock.png" width="104" height="104" alt="">
  </picture><br>
  nus
</h1>

<p align="center"><strong>A terminal, browser, and editor that share your tabs.</strong></p>

<p align="center">
  <a href="https://github.com/cbassuarez/nus/releases/latest"><img alt="Latest stable release" src="https://img.shields.io/github/v/release/cbassuarez/nus?style=flat-square&amp;labelColor=19191f&amp;label=stable&amp;color=c52136"></a>&nbsp;<a href="https://github.com/cbassuarez/nus/releases"><img alt="Release asset downloads" src="https://img.shields.io/github/downloads/cbassuarez/nus/total?style=flat-square&amp;labelColor=19191f&amp;color=ffd321"></a>
  <a href="https://github.com/cbassuarez/nus/actions/workflows/ci.yml"><img alt="CI on main" src="https://img.shields.io/github/actions/workflow/status/cbassuarez/nus/ci.yml?style=flat-square&amp;labelColor=19191f&amp;branch=main&amp;label=CI"></a>&nbsp;<a href="LICENSE"><img alt="MIT license" src="https://img.shields.io/github/license/cbassuarez/nus?style=flat-square&amp;labelColor=19191f&amp;color=2b21ff"></a><br>
  <a href="docs/INSTALL.md"><img alt="macOS on Apple silicon" src="https://img.shields.io/badge/macOS-24242c?style=flat-square"></a>&nbsp;<a href="docs/INSTALL.md"><img alt="Windows 11 on x86-64" src="https://img.shields.io/badge/Windows-24242c?style=flat-square"></a>&nbsp;<a href="docs/INSTALL.md"><img alt="Linux on x86-64" src="https://img.shields.io/badge/Linux-24242c?style=flat-square"></a>
  <a href="#take-your-setup-with-you"><img alt="Account optional" src="https://img.shields.io/badge/Account_optional-332372?style=flat-square"></a>&nbsp;<a href="docs/SYNC.md"><img alt="Encrypted sync" src="https://img.shields.io/badge/Encrypted_sync-332372?style=flat-square"></a>
</p>

<p align="center">
  <a href="https://github.com/cbassuarez/nus/releases/latest"><strong>Download nus</strong></a> ·
  <a href="#install">Install</a> ·
  <a href="#themes">Themes</a> ·
  <a href="https://github.com/cbassuarez/nus/releases">What’s new</a> ·
  <a href="https://cbassuarez.com/nus.dev/">Website</a>
</p>

<a href="docs/media/chaos/clifford.gif">
  <picture>
    <source media="(prefers-reduced-motion: reduce)" srcset="docs/media/chaos/clifford.webp">
    <img src="docs/media/chaos/clifford.gif" alt="A shell plots the distribution of eight million step lengths. The browser draws the same Clifford attractor, with short steps in blue and long ones in pink and gold.">
  </picture>
</a>

<p align="center"><sub>Eight million steps through a Clifford attractor. The shell counts them. The browser draws them. · <a href="docs/media/chaos/clifford.webp">Still image</a></sub></p>

## Install

**macOS and Linux**

```sh
curl -fsSL https://cbassuarez.com/nus.dev/install.sh | sh
```

**Windows PowerShell**

```powershell
Invoke-RestMethod https://cbassuarez.com/nus.dev/install.ps1 | Invoke-Expression
```

The [install scripts](docs/INSTALL.md#website-installers) try the latest
stable release first. If your platform has no matching package, they try
Preview. You can also [download a stable build](https://github.com/cbassuarez/nus/releases/latest)
or [build from source](docs/INSTALL.md#build-from-source).

## Where did the two peaks go?

Run a program in nus and open the address it prints. The result appears
beside the shell that produced it. Here, the two tallest bars count steps
between 1.9 and 2.0 units and between 2.2 and 2.3. The colors tell you
where those steps land in the picture.

Now open the same run’s CSV in a second tab. Each row combines two neighboring
bars. The biggest total lands **between** the two peaks. Row 11 counts
1,207,901 steps from 2.0 up to 2.2. The original plot is still running in tab 7.

[![Tab 8 shows steps.csv at row 11 beside a second calculation that checks all 32 counts in eight groups of one million steps.](docs/media/chaos/csv.webp)](docs/media/chaos/csv.webp)

To find the command that printed that number, search
[Command History](docs/media/chaos/history.webp) for `1207901`. You can
copy the output or share the session as a single HTML file. Download
the recording below and open it in your browser to play it offline.

[Run the study](docs/media/chaos/README.md) · [Recorded session · HTML](docs/media/chaos/replay.html)

## Two terminals, one tiny bug

The label starts with 👩‍🚀. Keep just the first Unicode code point and
you lose the rocket. Keep the first *grapheme* and the astronaut stays
intact. So why does JavaScript give `"👩‍🚀".length` as **5**?

Run the tests in one terminal and count characters in another. The
astronaut row tells the story in three numbers. Five UTF-16 code units,
three code points, one grapheme. Browse MDN beside the syntax-highlighted
source, change the loop in `labels.mjs`, and save. The tests run again
while the counts stay in view.

<a href="docs/media/glyph/tiles.gif">
  <picture>
    <source media="(prefers-reduced-motion: reduce)" srcset="docs/media/glyph/tiles.webp">
    <img src="docs/media/glyph/tiles.gif" alt="Below the JavaScript editor and MDN, one terminal watches five passing tests. In the other, the Smear cursor follows a command that filters the table to the astronaut row, then reruns the full count.">
  </picture>
</a>

Drag tabs together to tile up to eight of them. Resize each split, switch
to another tab, then come back to any tile to see the whole group again.

[Open this layout and try the example](docs/media/glyph/README.md) · [Still image](docs/media/glyph/tiles.webp)

## Keep the project together

Open **Notes** beside a print proof. A checklist in the note becomes a
task list in the sidebar. The note lives in the project folder, alongside
the [code for the print](docs/media/terminus/editor.webp).

[![A mountain print beside its paper tests and deadline. Three unchecked tasks from the note appear in the sidebar.](docs/media/terminus/notes.webp)](docs/media/terminus/notes.webp)

- **Find the server.** Open Ports to jump back to the shell that started it.
- **Check on a job.** Open Hatch to see what’s running, what finished, and
  which terminals need you.
- **Get a second opinion.** Ask an [assistant](docs/ASSISTANTS.md) about
  a failed command or have it work in a separate copy. Review the changes
  before applying them. Sharing a page or tab list takes a fresh choice
  each time.
- **Try a second sign-in.** Choose **File → New incognito window**. Tabs
  in that [private session](docs/PRIVACY_AND_DIAGNOSTICS.md#incognito)
  share a temporary login. Close its last window to sign out. Files you
  downloaded stay on disk.

## Themes

New profiles start in **Terminus**, with a black background, translucent
toolbars and a four-color frame. The accent is white and the app icon
keeps its red swish. Your existing theme stays as you set it.

Open **Settings → Look → Themes** and use **Hold to Preview** to try a
theme around your own tabs. Here’s the same run in six themes. Select
a view to see it full size.

<table>
  <tr>
    <td width="50%" align="center"><a href="docs/media/themes/terminus.webp"><img alt="Terminus, translucent black with a multicolor frame" src="docs/media/themes/terminus.webp"></a><br><strong>Terminus</strong></td>
    <td width="50%" align="center"><a href="docs/media/themes/catppuccin.webp"><img alt="Catppuccin, soft pastels on dark blue" src="docs/media/themes/catppuccin.webp"></a><br><strong>Catppuccin</strong></td>
  </tr>
  <tr>
    <td align="center"><a href="docs/media/themes/canopy.webp"><img alt="Canopy, deep green with cream text" src="docs/media/themes/canopy.webp"></a><br><strong>Canopy</strong></td>
    <td align="center"><a href="docs/media/themes/vermilion.webp"><img alt="Vermilion, red with pale lettering" src="docs/media/themes/vermilion.webp"></a><br><strong>Vermilion</strong></td>
  </tr>
  <tr>
    <td align="center"><a href="docs/media/themes/blueprint.webp"><img alt="Blueprint, cobalt with open white corners" src="docs/media/themes/blueprint.webp"></a><br><strong>Blueprint</strong></td>
    <td align="center"><a href="docs/media/themes/carbon.webp"><img alt="Carbon, bright blue accents on OLED black" src="docs/media/themes/carbon.webp"></a><br><strong>Carbon (OLED)</strong></td>
  </tr>
</table>

### Make a theme your own

Choose **Save Current as a Copy** to start with a theme you like. Pin your
version to the sidebar, or pair it with a second theme and let nus switch
between them as your system moves from light to dark.

- **Set the type for each task.** Pack more rows into the terminal, set
  Notes to a 64-character line, and compare two fonts for your editor.
  The interface and web pages have their own font settings too.
- **Tune the terminal.** Set all 16 [ANSI colors](docs/media/terminus/colors.webp)
  and check text contrast against the background. Try a steady beam or a
  gliding underline in the live cursor preview.
- **Shape the window.** Set the opacity of panes and toolbars. Give Aurora
  a four-color gradient, add fluting to Glass, or choose how far Dither’s
  dots fade into the desktop.
- **Decide what moves.** Let the frame show a job’s progress or signal
  when a background command needs you. Keep it still while you type.

Even the [app icon](docs/media/terminus/icon.webp) has a type picker. Open
the Standard card to try six versions of the **n** inside the same orbit.

### Make a workspace your own

Arrange your shells, files, and reference pages once. In **Settings →
Start/New Tab**, choose **Layout** for **Launch** and save the window.
Add a `run` field to a [layout file](docs/media/glyph/glyph.nus.luau) to
start a command in a particular pane.

For routines you repeat throughout the day, try `chain review` in the
command palette. It runs `git status` in a new shell and tiles GitHub
pull requests beside it. In **Settings → Rules**, write your own chains
in Luau, give one program its own palette, or fold long test output
when the tests pass.

## Take your setup with you

You can use nus without an account. To bring your themes, settings, and
[personal notes](docs/NOTES_HISTORY_SYNC.md) to another computer, choose
what to share in **Settings → Sync**. Pair the devices and keep the encrypted
copies in a folder you already sync, such as iCloud Drive, or a private Git
repository. [Set up sync and recovery](docs/SYNC.md).

## About nus

I built nus because I kept switching between my terminal and my browser
to work on the same thing. Now I use it for both, every day. It’s a personal
project, free and open source. I welcome bug reports, small fixes, and ideas
for things you’d like to do in nus.

[Report a bug](https://github.com/cbassuarez/nus/issues/new) ·
[Contribute](CONTRIBUTING.md) ·
[Build from source](docs/INSTALL.md#build-from-source) ·
[Report a security issue privately](SECURITY.md)

<p align="center">
  <a href="https://github.com/cbassuarez/nus/actions/workflows/benchmark.yml"><img alt="Benchmarks on main" src="https://img.shields.io/github/actions/workflow/status/cbassuarez/nus/benchmark.yml?style=flat-square&amp;labelColor=19191f&amp;branch=main&amp;label=benchmarks"></a>
  <a href="https://github.com/cbassuarez/nus/actions/workflows/compatibility.yml"><img alt="Profile compatibility on main" src="https://img.shields.io/github/actions/workflow/status/cbassuarez/nus/compatibility.yml?style=flat-square&amp;labelColor=19191f&amp;branch=main&amp;label=profile%20compatibility"></a>
  <a href="https://github.com/cbassuarez/nus/actions/workflows/verify.yml"><img alt="PTY buffer proof on main" src="https://img.shields.io/github/actions/workflow/status/cbassuarez/nus/verify.yml?style=flat-square&amp;labelColor=19191f&amp;branch=main&amp;label=PTY%20buffer%20proof"></a>
</p>

The [terminal buffer proof](docs/VERIFICATION.md) checks that the buffer
keeps the most recent bytes that fit, even when a single write exceeds
its capacity.

[Screenshots and films](docs/media/README.md) · [Privacy](docs/PRIVACY_AND_DIAGNOSTICS.md) ·
[Browser extensions](docs/EXTENSIONS.md) · [MIT license](LICENSE) · [Credits](NOTICE)
