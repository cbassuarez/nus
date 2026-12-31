# Sync

Settled 2026-09-17. The profile on more than one device, with no account,
no server of ours, and nothing readable in flight or at rest anywhere but
your machines. `crates/sync` is the core; `spikes/composite/src/syncui.rs`
is the app's side; `nus sync …` is the CLI.

## The shape

**A key you copy.** 32 random bytes, made once on the first device (SETTINGS
· SYNC · MAKE ONE, or `nus sync key`), shown as a word — `nus5-xxxx-xxxx-…`,
lowercase base32 in groups of four — that you paste on the next device
(JOIN WITH A KEY, or `nus sync join <word>`). It lives in
`profile/sync/key`, 0600 where the OS has modes. Nothing derives it from a
password, nothing stores it anywhere else, and forgetting it on a device
(FORGET) just makes that device stop taking part. Two devices with the same
key are the same person.

**Carriers you already have.** Two, either or both, set in SETTINGS · SYNC
or by `nus sync folder <path>` / `nus sync git <remote>`:

- **A folder** your OS or Syncthing already moves — iCloud Drive, OneDrive,
  Dropbox, a USB stick, a network share. nus writes sealed files there and
  reads what the other device wrote; the moving is somebody else's job.
- **A git remote**, private. A clone lives under `profile/sync/git`;
  `pull --rebase` before, `add · commit · push` after. Same files, with
  history for free.
- **A forge** (2026-09-19): the git remote made for you. On the profile
  card — the avatar in the footer, or PROFILE · HOW IT LIVES, or SYNC ·
  SIGN IN TO A FORGE — pick GitHub, Forgejo, Gitea or GitLab. GitHub signs
  in from the card by the device flow (a code to enter on
  github.com/login/device) when nus has an app id (`NUS_GITHUB_CLIENT_ID`
  at build or run time), else with a token of repo scope; the others take
  the instance's address and a token. nus asks who the token is, finds
  `nus-profile` or makes it, private, and points the git carrier at its
  https url. The token lives in `profile/sync/forge.token` (0600 where
  modes exist), goes to the forge as an `Authorization` header on each
  git command (`-c http.extraheader`), and is never in a url, in git's
  config, or on the carrier; `profile/sync/forge.json` remembers the forge,
  the login and the repo. FORGET THE FORGE drops both and clears the remote;
  the repo stays yours to delete. The web calls go through `curl`.

**Only ciphertext leaves.** Every file is sealed with XChaCha20-Poly1305
under the key, the file's relative path as associated data so a blob cannot
be moved to another slot. The blob is `NUS1` · 24-byte nonce · ciphertext.
The manifest (device, clock, per-file hash · mtime · size) is sealed the
same way. Names on the carrier are hashes of the key and the label, so a
stranger holding the folder sees neither your hostnames nor which files
exist — only a count and some sizes.

**Ordinary profile files.** A newer file replaces the local
version only after its size and content match the manifest. The local copy
is kept beside it as `<file>.<device>.lost`, with a number added for repeat
conflicts. Private copies are sealed for the backup path so they can be
opened there. If a local file changed during download, sync defers that file
and reports the error. Memory merges the two sets of lines.

Two edits from one device inside the same second get successive writer
times. Ties between devices use a deterministic content hash order. The
reading library and legacy Notes use the writers' own locks. A busy writer
keeps its place and sync retries on a later run.

**What travels.** The shared parts of `settings.json`, `me.json` (name, face
and first day), `mercury.json`, `rules.luau`, `folders.json`, `ports.json`,
`memory.md`, `sites.json`, `containers.json`, `blocklist.txt`, `avatar.png`,
and files in `layouts/`, `themes/` and `surfaces/`. Temporary files, writer
locks and conflict backups stay local.

- Each device keeps its own name, folder path, Git remote, automatic schedule,
  quit setting and session opt-in. Restoring settings also preserves them.
- Open tabs and their layout travel only when both devices have session sync
  enabled. The default is off. Shell screen text, running commands, shell
  working directories and handles to local processes stay on that device.
  A received session is available for restore without closing current tabs.
- Legacy personal Markdown notes are sealed like `memory.md`. A migrated
  original stays retired if another device still offers the same bytes.
- Turn on **Personal Notes & History** on each participating device for
  [saved personal revisions](NOTES_HISTORY_SYNC.md), including inline sources,
  conflicts and trash. The choice is local to the device and sync key.
  Update all participants before sharing compact history. New catalogs
  use version 2. Older published snapshots remain readable on this build.
  Ancestry determines which edits follow each other. Open **History** in
  Notes to choose between independent edits. Drafts stay on the originating
  device. Folder notes stay with their project.
- Saved reading records and their immutable article objects travel. Local
  article snapshots remain readable in the profile. Removal leaves existing
  snapshots and carrier history intact. See
  [reading-library compatibility](READING_LIBRARY_REPAIR.md).

**Joining a profile.** For at least 32 independent new files, folder and Git
carriers can overlap up to four transfers. This covers small themes, layouts,
surfaces and reading metadata up to 1 MiB each. Existing files, merges,
private records, large objects and ambiguous filenames follow the serial
path. Each worker checks the sealed payload against the manifest, installs
the file without replacing a racing local creation and separately seals
the receiver's copy. The coordinator publishes only successful writes on
each carrier after the library directory flush. A failed flush is retried
even if all the files are already present.

**What a quiet sync does.** It lists the manifests once per carrier, reads
and hashes local files, and skips unchanged blobs and manifests. The time
shown by `nus sync devices` is the last publication, including build changes.
A failed upload is left out of that carrier's update for retry. A Git push
that failed after commit is retried even without another edit. Rotation
verifies the shared Notes history under the new key on each carrier and
checks the saved key locally before retiring old copies. Pair other devices
again and explicitly enable Notes on each participating device. Git history
and provider backups can still contain old encrypted data.

## When

- **Every N minutes** (EVERY: ON DEMAND · 5 · 10 (default) · 30), on a
  worker thread; the first run thirty seconds after launch.
- **At quit** (AT QUIT · SYNC, default on), waited on for up to eight
  seconds so the last edit lands.
- **On demand**: NOW in settings, the palette's `sync` rows, `nus sync`.

A pull refreshes the affected settings, profile card, rules, folders, Notes
index or reading library. A notice reports incoming files, outgoing files,
kept copies or the first error. An unchanged exchange stays quiet.

## The CLI

```
nus sync              # exchange now
nus sync key          # make (or show) this device's key
nus sync join <key>   # take a key from another device and exchange
nus sync status       # key · carriers · last run
nus sync notes        # local opt-in and number of notes needing review
nus sync notes on     # include saved personal versions and sync now
nus sync notes off    # stop here and keep existing copies
nus sync folder <p>   # set the folder carrier ("" clears)
nus sync git <remote> # set the git carrier ("" clears)

nus sync pair                       # offer this device's key (a new one on a first device)
nus sync pair <code> --to <addr>    # take it on the other device
nus sync pair … --discover          # find each other by broadcast (home networks)
nus sync pair --qr                  # the other device's command as a QR code, too
nus sync key --paper                # the key as 24 words, to write down (a terminal only)
nus sync join <24 words>            # take it back from paper
nus sync devices                    # each device, its last publication and its nus version
nus sync rotate                     # a new key; other devices pair again
nus sync conflicts [diff <n> | keep <n> mine|theirs]
nus sync restore <file> [--at 3h|2d|2026-10-01|2026-10-01T14:30]   # git carrier
nus sync forge github [--gh]        # a private repo as the carrier
```

The running nus does the work: the key and the forge token live in its
vault, and pairing runs inside it, so the key never passes through the
`nus` command, its arguments or its output — the paper key's words are the
one exception, and only to a terminal (`--force` to print elsewhere). A
token is never accepted as an argument (it would show in `ps`): `--gh`
has the app read the GitHub CLI's own sign-in; without it, the device flow
in a browser.

**Pairing.** The device with the key shows a code (`41-whisper-wear`) and
its LAN address; the other runs `nus sync pair 41-whisper-wear --to
192.168.1.20:43211`. The code's words are a SPAKE2 password: the two
devices agree on a secret only they hold, prove it to each other, and the
key crosses sealed under it (XChaCha20-Poly1305). Someone watching learns
nothing; someone guessing gets one try, and a wrong try ends the offer
("a device answered with the wrong code; nothing was sent"). Nothing is
announced unless asked: the offer listens only on this machine's LAN
address, for three minutes at most, and Ctrl+C stops it at once.
`--discover` broadcasts the code's number (never its words) on UDP 51807,
for a home network. Receiving replaces an existing key only after a yes.

## Threat model, plainly

- The carrier operator (Apple, Microsoft, Dropbox, GitHub) sees encrypted
  blobs with opaque names, their sizes, and when they change. Not the key,
  not a file name, not a byte of the profile.
- Someone with the folder but not the key has the same view.
- Someone with the key has the profile. The key is the secret; copy it over
  a channel you trust (the two devices in the same room, a password manager,
  never a chat you don't control).
- Pairing on a network you don't control: someone on it can try to answer
  an offer first. They get one guess at the code's two words (about one in
  four million), and a wrong guess ends the offer without sending anything.
  Discovery broadcasts are opt-in and carry only the code's number and a
  port.
- Recover the carrier with the current key or its 24 words. If both are
  gone, a device that can still unlock its own vault can publish the
  revisions it holds under a new key. Losing every readable local copy
  and the sync key makes the encrypted history unrecoverable.

## Not this

Not a server of ours, not an account, not a merge editor, not a backup of
cookies or logins, not a way to share a profile with another person (though
nothing stops two people who share a key). Arc and Dia sync through an
account; this is the same outcome with the trust kept at home.
