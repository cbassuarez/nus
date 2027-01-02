# Profile sync and recovery

Open **Settings → Sync**. NUS works offline without an account. Leave the
destinations empty for a local profile. **Local recovery** works independently
of sync.

## Connect a profile

1. Choose **Create or join**. Pick **Folder** for an existing, dedicated
   directory outside the profile, or **Git** for a private repository.
   A shared drive, a USB drive or a folder your cloud client already moves
   can carry encrypted copies. Each computer chooses its own local path.
2. On the first computer, choose **Create → Review**. Check the exact
   destination and data categories, then choose **Start sync**. You can
   connect both a folder and a repository under **Destinations**.
3. Save **Recovery words → Show words** somewhere private. These 24 words
   encode your sync key. Anyone with the words and a copy can read it.
4. On the next computer, connect to the same destination. Sign in to the
   repository there if needed. Choose **Pair**. On the original computer
   choose **Add a device**. Enter the displayed code and address together
   on the new computer. Confirm the request on the original computer with
   **Allow once**. If the original computer is unavailable, choose
   **Recovery words** on the new computer instead.
5. Choose **Review** and check the destination, device count and file count.
   **Join & sync** prefers the incoming profile identity, avatar and shared
   settings on first join. Replaced local versions are kept. If a shared
   folder is still downloading, wait for the original profile to appear.

Pairing transfers the key over the local network. Ongoing sync uses your
chosen destinations. Each invitation works once and expires in three
minutes. The QR code contains the invitation. A device gets a stable local
ID independent of its name. **Show devices** lists published profiles,
including older name-based records. The short ID beside each new device
helps distinguish computers with the same name. The publication time says when a
device last wrote its record. It cannot confirm another computer saw your
latest edit.

## Choose what travels

Shared data includes your name and avatar, portable settings, themes,
surfaces, layouts, saved folders and container definitions. Your app icon
choice and [Mercury eligibility](UPDATES_AND_MERCURY.md#mercury) also travel.
A new 0.x receipt keeps only the version. Sync preserves a previous manual
claim when another device supplies a new receipt. Review **What travels**
on each device.

| Control | Includes |
| --- | --- |
| **Personal data & rules** | Assistant memory, saved reading and article copies, legacy notes, site preferences, blocklist, port labels and executable rules. Off for new profiles. Existing connected profiles keep their previous sharing policy. Enable only for a profile you trust. |
| **Open tabs** | Restorable tabs and layouts when both devices allow them. Receiving a session leaves current windows open. |
| **Personal Notes & History** | Saved personal revisions, inline sources, conflicts and trash. Enable per device and key. Use **History** in Notes for independent edits. [Notes history](NOTES_HISTORY_SYNC.md) |

Turning a category off leaves earlier copies in place. Drafts, project notes,
cookies, passwords, downloads, terminal output and running processes stay
local. Devices keep their own destinations, schedule, sharing choices,
assistant executable paths and context permissions. Assistant model and
effort preferences travel.

## Git access

**Private Git → Git remote** accepts an SSH or HTTPS clone address or a
local repository path. Choose a dedicated private repository and configure
system Git access first. Keep credentials out of the URL. NUS cannot verify
the visibility of an arbitrary remote. It checks the checkout, branch and
fetch and push destinations before publishing. Switching repositories
leaves pending commits in their original checkout.

Choose GitHub, GitLab, Forgejo or Gitea. The guided flow checks the account's
private `nus-profile` repository. Only **Create** can request a new repository
on a supported host. **Join** requires access to the existing one. After
authorization, pair with the first device or enter the recovery words to
unlock the profile. **Git in your shells** is optional and changes
the global Git credential helper for that host.

To sign in with [NUS Sync](https://github.com/apps/nus-sync), choose
**Sign In**, open GitHub in your browser and enter the code. Leave the NUS card open. On a new profile, if the
repository is missing, use **New Repo** to create the private `nus-profile`
repository on GitHub. Choose **Manage Access** and **Only select
repositories**. Select just that repository, then choose **Retry** in NUS. The app needs
**Contents → Read and write**.
[GitHub repository permissions](https://docs.github.com/en/apps/creating-github-apps/registering-a-github-app/choosing-permissions-for-a-github-app)

To use a separate private repository you own, grant the GitHub App access
to that repository and run `nus sync forge github-existing OWNER/REPO`.
Use the exact account and repository names shown on GitHub. NUS checks
the owner, privacy, write access and clone URL before saving the sign-in.
This command requires the GitHub App. It never creates a repository or
falls back to `nus-profile`. The guided setup still uses `nus-profile`.

For a build with browser sign-in, enable device flow and set
`NUS_GITHUB_APP_CLIENT_ID` to the public client ID at build time or in the
environment of the running app. Set `NUS_GITHUB_APP_SLUG` to the app's
public URL slug to offer its installation page directly. Otherwise Manage
Access opens GitHub's installed apps. Release builds read both from the
corresponding Actions variables. Without a client ID, the card offers a
local sign-in, a repository token or a Git remote. NUS requests
expiring user access and stores the renewal credential in the device vault.
[GitHub device flow](https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/generating-a-user-access-token-for-a-github-app) · [Token renewal](https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/refreshing-user-access-tokens)

The legacy `NUS_GITHUB_CLIENT_ID` OAuth fallback requests broader `repo`
access. The GitHub App ID takes precedence.

## Changes, conflicts and disconnecting

**Check for changes** defaults to 10 minutes. Automatic mode also groups
detected edits for a few seconds and checks on return after time away.
**Manual** disables automatic checks and quit sync. **Sync now** requests
an exchange. With **Sync when quitting** enabled in automatic mode, NUS
waits up to eight seconds. Reconnect missing drives or retry a failed Git
push using the original destination.

NUS merges independent changes to settings using the previous verified
revision. Ordinary files use writer times and deterministic tie breaking.
Replaced versions are kept beside the file with a `.lost` suffix. Deleting
a theme, surface or layout retires the published revision. An unavailable
parent directory defers deletion. Assistant memory merges by line.

- **Disconnect** removes one destination. **This device only** or **Keep it here** disconnects both and keeps the key. **Forget** also removes
  the sync key here. **Sign out** removes the saved Git account.
- **Replace key** stages and verifies replacement copies before retiring
  old records. Keep all destinations available and resolve any reported
  pending work. Record the new recovery words, pair remaining devices
  again and review Notes sharing. Revoke lost devices' storage access
  separately. Earlier downloads, Git history and provider backups can
  still be read with their original key.

Files and manifests use XChaCha20-Poly1305 with a random 256-bit sync key.
Storage providers can observe account identity, sizes, timing and activity.
The [local vault](LOCAL_SECURITY.md) protects selected records including
sync keys and Git tokens. Ordinary settings and saved articles remain
readable locally. A provider password reset cannot recover the sync key.

## Local recovery

- **Save snapshot** captures a version on this computer. **Automatic snapshots** checks every 15 minutes while NUS runs and retains up to ten
  verified versions when content changes. **Browse** previews a version.
  Local snapshots depend on this device's vault.
- **Portable backup → Export** generates separate 24-word backup credentials.
  Keep the words away from the file. Store the verified backup on another
  disk to protect against drive loss.
- **Restore as copy** opens a portable backup using its own words. Preview
  the contents and choose a folder. Restoring either kind of copy creates
  `Recovered NUS/profile` and leaves the active profile untouched.

Recovery copies can include saved reading, memory and saved personal Notes
history even when excluded from sync. They include identity, appearance and
folders. Rules and layouts are saved as text for review. Credentials,
browser sessions, drafts and sync connections are excluded.

## CLI and verification

Use the CLI for the running NUS instance. Prefer pairing or the masked
recovery field. `nus sync key` prints the raw key, and passing a key to
`nus sync join` can expose it in shell history. CLI offers accept a matching
code immediately. Use `--discover` only on trusted networks for broadcast
discovery.

```sh
nus sync status
nus sync folder "/path/to/shared/folder"
nus sync git "git@github.com:account/nus-profile.git"
nus sync forge github [--gh]
nus sync forge github-existing OWNER/REPO
nus sync pair --qr
nus sync pair <code> --to <address:port>
nus sync key --paper
nus sync devices
nus sync notes [on|off]
nus sync now
nus sync conflicts [diff <n> | keep <n> mine|theirs]
nus sync restore <file> [--at 3h]  # Git history
nus sync rotate
nus sync local
```

From the repository root, run the core tests with loopback available.
The [background runner](BACKGROUND_CHECKS.md) uses a disposable macOS
profile, a folder and a local bare Git repository. It exercises review,
publication, pairing approval over loopback, snapshot preview, portable
export and restore, disconnect and recovery-word join. It also checks
the desktop handler for CLI joins, including a wrong key. Hosted sign-in,
native file pickers and cross-computer delivery need separate checks.

```sh
cargo test --locked -p nus-sync -- --test-threads=1
python3 scripts/run-background.py --build tests/background/profile-sync.shot
```
