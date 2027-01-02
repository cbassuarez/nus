# Install nus

[Download the latest stable release](https://github.com/cbassuarez/nus/releases/latest).
The release page includes `SHA256SUMS.txt` for checking your download.

| Platform | Package |
| --- | --- |
| macOS on Apple silicon | Unzip the Mac archive and move `nus.app` to Applications. |
| Windows 11 on x86-64 | Run the signed `-setup.exe` installer. |
| Linux on x86-64 | Install the `.deb` on Debian or Ubuntu, or extract the `.tar.gz` archive. Both Wayland and X11 are supported. |

Choose **Stay local** to use nus on this computer. To bring an existing profile
over from another computer, follow [Sync and recovery](SYNC.md).

## Updates and troubleshooting

Run `nus` to open the app, or `nus --help` to see what you can do from a shell.
For example, `nus ls` lists the open windows and tabs. You can also
[run background checks and request a window](BACKGROUND_CHECKS.md) on macOS.

| Command | What it does |
| --- | --- |
| `nus version` | Show the installed version. |
| `nus update --check` | Check for an update. Use `nus update` to install it. |
| `nus doctor` | Check the installation and suggest fixes. |
| `nus logs` | Locate the logs. Use `nus logs --bundle` to prepare a diagnostic report. [Review it before sharing](PRIVACY_AND_DIAGNOSTICS.md). |
| `nus channel preview` or `nus channel stable` | Install the other channel alongside this one. Add `--carry` to bring settings over once. |
| `nus uninstall` | Uninstall this copy and keep its profile. Adding `--everything` also deletes the profile. |

## Preview packages

Stable and Preview use separate profiles. [Browse all releases](https://github.com/cbassuarez/nus/releases)
to pick a specific version. See [supported releases and profile compatibility](MULTI_VERSION_SUPPORT.md)
before switching channels.

These package names select **Preview**. If a package is missing from your
catalog, download the corresponding archive or installer from the release page.

### Homebrew on macOS

```sh
brew install cbassuarez/tap/nus@preview
```

### WinGet on Windows

```powershell
winget install cbassuarez.nus.Preview
```

### APT on Debian and Ubuntu

```sh
sudo curl -fsSLo /usr/share/keyrings/nus-archive-keyring.gpg https://github.com/cbassuarez/nus/releases/download/apt-preview/nus-archive-keyring.gpg
sudo curl -fsSLo /etc/apt/sources.list.d/nus-preview.sources https://github.com/cbassuarez/nus/releases/download/apt-preview/nus-preview.sources
sudo apt update && sudo apt install nus-preview
```

## Website installers

The [website](https://cbassuarez.com/nus.dev/) also offers a
[shell installer](https://cbassuarez.com/nus.dev/install.sh) and a
[PowerShell installer](https://cbassuarez.com/nus.dev/install.ps1).
You can inspect either script before running it.

## Build from source

Install stable Rust with rustup. On Windows, install Visual Studio 2022 with
the **Desktop development with C++** workload. On macOS, install the Xcode
command line tools. On Linux, install `build-essential pkg-config libwayland-dev
libxkbcommon-dev libgtk-3-dev`.

From the repository root in a POSIX shell, fetch the matching Chromium
Embedded Framework and build the shared crates and desktop app.

```sh
scripts/fetch-cef.sh
export CEF_PATH="$PWD/vendor/cef"
cargo build
cargo build --manifest-path spikes/composite/Cargo.toml --bin composite
```

See the [build guide](REVIEWING.md) for platform-specific library paths,
[architecture](ARCHITECTURE.md) for a map of the code, and
[contributing](../CONTRIBUTING.md) for the checks to run before opening a pull request.
