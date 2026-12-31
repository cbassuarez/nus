# Personal Notes history and recovery

## Turn it on

**Update all participating devices before sharing compact history.** This
build reads both generations of Notes catalogs and writes version 2.
Older clients that only understand version 1 cannot process that catalog.
An existing profile gets a [compatibility checkpoint](MULTI_VERSION_SUPPORT.md)
before the local format changes. Keep enough free space for that checkpoint.

Every saved version of a personal note is retained locally, even offline.
To share those versions, set up the same [sync key and folder or Git
remote](SYNC.md) on each participating device. Turn on **Settings → Sync →
Personal Notes & History** on each one. The equivalent commands are

```sh
nus sync notes on
nus sync status
nus sync notes
```

The first command requests a sync. Check that it finished before relying
on another device. The last command reports this device's choice and how
many notes need review. Use `nus sync notes off` to stop transfers here.
Existing local and carrier copies remain. Re-enabling shares saved changes
from the intervening period. The preference is local and tied to this key.
Joining a different key needs a fresh opt-in.

**What travels** includes the exact committed Markdown, title, tags, filing
state, links, quoted text and inline source metadata, trash, restorations
and all retained branches. Source records can include filenames, paths,
URLs and terminal excerpts. Review what you have saved before sharing the
key. All holders of a key can read its published history, including older
or deleted content. Trash does not erase previous versions.

**What stays local** includes unsaved edits, undo state, discarded drafts,
recovery proposals, the search database and project notes. External files
are not bundled. A file path from another device is a hint and cannot
automatically open a local file. Legacy personal Markdown continues to
use ordinary file sync until migrated.

## Inspect, restore or resolve

- Click **History** beside the Notes heading or run `note history` in the
  palette. Use `notes history` for all personal notes, including trash.
  Choose a version to preview its saved text, date, tags and identifier.
  **Restore as a new version** keeps subsequent edits in history and
  brings a trashed note back.
- When devices edit independently, each keeps its visible version. Click
  the conflict count or use `note conflicts`. Review **Current** and each
  **Conflict**. Two edits can have the same time and version number.
  Preview the text before choosing. The resolution action names the
  number of competing versions it covers and whether the note will be
  live or in trash.
- Keeping either version makes a new save with the current revision and
  the reviewed branches as parents. All versions remain available. To
  combine text, edit the saved result as usual. Restoring an earlier
  version alone leaves independent branches for review. Sync the decision
  and let each device sync again. An old copy of a resolved branch cannot
  reopen it. A genuinely new offline edit can require another decision.
- Finish saving or recovering an open draft first. A saved head that
  changes while a preview is open requires a new review. The ordinary
  profile commands `nus sync conflicts` and `nus sync restore` operate on
  file copies. Use Notes for revision choices.

## Recover a device

1. If possible, finish saving and sync a device that still has the notes.
   Wait for its folder provider or Git push to finish. Keep its profile
   intact while checking the new one.
2. On a clean installation, configure the same carrier and pair with a
   working device using `nus sync pair`, or join with the current recovery
   key. Keep the 24 words from `nus sync key --paper` somewhere private.
   A copied profile alone may lack access to its original OS vault.
3. Enable Personal Notes & History. A new device discovers the catalogs,
   verifies the saved versions and stores them under its own vault key.
   Check History for an old revision, any expected trash and unresolved
   edits. On an empty device a live version is preferred when available.
   Competing versions are retained for review.
4. For a missing revision, let the carrier finish delivery, sync a device
   that has the missing history and retry `nus sync`. A second complete
   carrier can supply missing objects. A damaged authenticated record,
   unsupported format or missing required parent stops the Notes transfer.
   Preserve the originals and recover a known-good copy before retrying.
   For a local save error, free space or unlock the vault and retry the
   save before closing the editor.

If the sync key and recovery words are lost, a device that can still
unlock its vault can publish its own saved versions under a new key.
Versions available only on an inaccessible encrypted carrier cannot be
recovered that way.

## Rotate the key

Sync the participating devices and pause edits during `nus sync rotate`.
Keep the old recovery words until the new key is confirmed. The app
verifies the shared Notes history under the new key on **each configured
carrier** before saving the new key and checking it on disk. This includes
unresolved branches and trash, even if the rotating device has Notes sync
off. In that case its private local notes stay out of the transfer.

Write down the new recovery words, pair the other devices again, then
enable Notes on each participating device. Saved offline edits on a
returning device are compared by ancestry on the next sync.

- If preparation fails, fix the delivery or storage problem and retry with
  the old key. If the key save cannot be confirmed, old copies are retained.
  Check which key is active and the Notes preference before pairing.
- If a device publishes during rotation or cleanup fails, an old encrypted
  copy can remain. Preserve that device's local history and rejoin it with
  the new key. Verify the missing work arrived before retiring a backup.
  Git commits, provider snapshots, disconnected devices and carriers left
  out of rotation may still hold old ciphertext. Rotation cannot revoke
  content someone already copied.

## Storage and integrity

The [writer](../spikes/composite/src/notes_store.rs) compares the exact
current bytes under the home lock. It seals and reads back the predecessor
in `.state/committed-v1/<note>/<sha256>` before advancing the head. A
retention failure leaves the old head in place. Recovery intents protect
the later write steps. Personal intents contain the proposal and refer
to the sealed predecessor by hash. The visible note stays independently
readable. Recovery drafts
and disposable checkpoints have a separate storage policy.

The [history encoder](../crates/sync/src/notes/packing.rs) compresses each
saved version before encryption. For a small edit it can use a previous
version of the same note as a Zstandard dictionary. The stored difference
includes that base's hash. Versions 1, 33, 65 and so on are independent.
A replacement becomes independent sooner if that takes less space. If
compression would expand the record, the writer keeps the original bytes.
No saved versions are pruned.

Reading one version needs at most one independent base. The decoder
checks the base hash and the reconstructed Markdown hash, rejects nested
differences, trailing data and truncated frames, and limits the output to
32 MiB per version. Listing history and checking ancestry can still visit
the whole graph. A missing local base can be restored from a verified
carrier as a standalone record. A damaged copy stops the operation and
is left intact.

On the next successful enabled sync, the app repacks reachable older
local snapshots in primary-parent order. It checks that each replacement
decodes to identical bytes before replacing the sealed file and reads it
back afterward. Interrupted upgrades can resume with a mixture of
encodings. Existing published objects stay immutable. A fresh carrier or
a key rotation packs the verified history for the new destination.
Old Git commits, backup generations and provider snapshots can still use
space. Rotation needs room for both sets of objects during verification.

For a pre-upgrade note, only a checkpoint that matches the preceding
hash can fill a gap. An unavailable older parent is labelled in History.
New saves mark their required ancestry. Missing parents of those saves
and missing resolution parents always block an incomplete transfer.

The [exchange](../spikes/composite/src/notes_history/exchange.rs) combines
sealed per-replica catalogs from the available carriers. [Immutable
objects](../crates/sync/src/notes.rs) are published and checked before
their catalog. The ordinary file manifest never contains these slots.
The [graph](../spikes/composite/src/notes_history.rs) verifies identity,
schema, exact hashes, parent links, primary revision counters and source
evidence. This format supports inline sources and refuses nonempty binary
asset lists. An unchanged single branch can reuse a sealed membership
record after checking object presence. Changes, installs and rotation
require verification. A large changed history may take multiple sync
attempts if the app quits during transfer.

The receiver stores verified objects and branch references before moving
a visible head. It rechecks the prior local bytes and pending recovery
under the writer lock. Receiving a version preserves its original bytes.
Open clean editors and the index refresh from saved heads. Interrupted
installs and missing trash markers are reconciled on retry. Links to
other personal home identities resolve through local aliases.

### Save and receive order

On macOS, the writer can preflush encrypted temporary files for the
proposal and head while saving a personal note up to 1 MiB. It keeps the
writer lock, verifies the archived predecessor, publishes the recovery
record and only then replaces the head. Each publication retains its
full file sync, atomic rename and directory sync. The writer compares
the readback with the exact proposed bytes before retiring recovery.
When a live save fails after writing its proposal, the session remembers
the operation ID and digest. A retry checks both before replacing that
draft. Independently created drafts keep their own records.
After a killed save, cleanup only removes recognized temporary files
that authenticate for their intended destination.

On a fresh receive, each missing revision must already be recoverable
from an authenticated carrier. The receiver preflushes the new sealed
copy, installs it without replacing an existing file, decodes it and
compares its exact bytes. It finishes the directory syncs for the note
before publishing a receipt, catalog or visible head. A repair invalidates
any old receipt before staging a missing object. A retry must verify the
files again even if every rename completed. Directory syncs apply on Unix.
Windows uses the platform's file flush and rename semantics.

## Reproduce the checks

From the repository root, run

```sh
cargo test --locked --manifest-path scripts/notes-sync-check/Cargo.toml --lib -- --test-threads=1
cargo test --release --locked --manifest-path scripts/notes-sync-check/Cargo.toml --lib storage::storage_cost -- --ignored --exact --nocapture --test-threads=1
cargo test --locked -p nus-vault -p nus-sync -p nus-compat -p nus-cli
python3 scripts/run-background.py --build tests/background/notes-history.shot tests/background/notes-reopen.shot
```

The [isolated profiles](../scripts/notes-sync-check/src/cases.rs) use
independent test vaults and the app's writer, index and sync code.
The [Git check](../scripts/notes-sync-check/src/git.rs) uses a local bare
repository and independent clones. The [macOS check](../tests/background/notes-history.shot)
drives the editor, palette, History button, conflict badge and rotation
worker in a disposable profile. Run the [two-computer check](NOTES_DEVICE_GATE.md)
separately for a hosted Git service or a synced folder.

### Storage measurements

The [storage check](../scripts/notes-sync-check/src/storage.rs) creates
synthetic journals, trashes and restores each one, syncs to a clean vault,
compares all 113 versions byte for byte in shuffled order and exercises
60 restores. These are allocated KiB on one Mac, measured after sync and
before the additional restores. Both local vaults used the same space.

| Starting content | Versions | Local archive before → after | Encrypted folder before → after |
| --- | ---: | ---: | ---: |
| 120 KiB, incremental edits | 55 | 6,908 → 256 | 6,920 → 268 |
| 2 KiB, incremental edits | 35 | 204 → 144 | 216 → 156 |
| 120 KiB, whole replacements | 23 | 2,856 → 464 | 2,868 → 476 |

The local measurement includes the history receipt. It excludes the
visible note, private checkpoints, directory metadata and profile backups.
One file per version still incurs a block allocation on this filesystem.
The folder measurement excludes any provider-specific history. Results
depend on the content, edit pattern and filesystem.

### Performance measurements

Compare optimized builds with the same compact archive format. Run
the storage check serially in both orders with new profiles each time.
Compare medians of the per-run results, verify every recovered byte
and require no increase in allocated blocks in either vault or folder.
Save time covers the locked commit through verified readback and intent
retirement. It excludes editor debounce and opening the note. Cold
receive covers a complete sync from a local encrypted folder into a
fresh vault. It excludes network transfer, app startup and pairing.

Four paired runs on one Apple silicon Mac produced the following
times in milliseconds. Both builds used the same stored format and
the same allocated KiB in the table above. Each run included trash,
undelete, history verification and 60 restores across the workloads.

| Starting content | Median save before → after | p95 save before → after | Cold receive before → after |
| --- | ---: | ---: | ---: |
| 120 KiB, 55 versions | 36.8 → 27.9 | 42.6 → 34.2 | 866.7 → 221.3 |
| 2 KiB, 35 versions | 33.5 → 25.3 | 37.7 → 28.5 | 418.1 → 84.3 |
| 120 KiB, 23 versions with whole replacements | 37.6 → 28.0 | 42.4 → 32.4 | 397.9 → 138.9 |
