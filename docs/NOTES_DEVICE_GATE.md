# Notes device and carrier release check

Run the same build on two physical computers. Use a fresh disposable run for each hosted Git service or folder provider you want to certify. Each invocation starts with an empty temporary profile, a unique in-memory test vault and, for Git, a fresh clone. Keep both editor processes alive until their tests exit.

**Synthetic data only.** The run ID determines both public fixture keys. Never supply a real profile, repository, sync key or embedded credential. The test uses the production writer, history exchange, conflict choice and rotation. It skips the native UI and the OS credential save callback.

## Local check

From the repository root, run

```sh
cargo test --locked --manifest-path scripts/notes-sync-check/Cargo.toml --lib gates::independent_processes -- --exact --nocapture
```

This drives three processes through a temporary folder, a local bare Git repository and a fresh run in that same repository. A final clone must contain both rotated histories. Record physical and hosted results separately.

### Kill and reopen

The [process test](../scripts/notes-sync-check/src/crash.rs) stops a child at four points while it owns the writer lock, and once more immediately after a successful save. An independent process reopens the sealed history. The fifth case compares the acknowledged hash with the recovered head and history, and requires an empty recovery queue. It runs in the normal Notes suite. To see each interruption point, run

```sh
cargo test --locked --manifest-path scripts/notes-sync-check/Cargo.toml --lib crash::writer_death_and_fresh_process_recovery -- --exact --nocapture --test-threads=1
```

The old head must survive an interruption before or after archiving. A published proposal must be recoverable exactly once. An installed head must survive without replay. For a separate physical power-loss check, a hardware tester can run the same synthetic workload on a dedicated disposable machine with a test volume. Interrupt power at the same boundaries and after acknowledgement. On reboot require the same invariants and every acknowledged hash. A process kill leaves the OS storage cache running, so record these checks separately.

### Native macOS Keychain and Windows Credential Manager

This [opt-in test](../scripts/notes-sync-check/src/keychain.rs) creates two temporary native credentials and removes only the items it created. Run in a test account with its credential store unlocked. In Bash on macOS or Git Bash on Windows, run

```sh
NUS_NOTES_KEYCHAIN_GATE=temporary cargo test --locked --manifest-path scripts/notes-sync-check/Cargo.toml --lib keychain::native_recovery -- --ignored --exact --nocapture --test-threads=1
```

Require matching digests after rotation, recovery into an empty profile and offline reopening. Removing each test credential must block reads and writes while leaving the encrypted files intact. The final line from the fixture must include `PASS native Notes recovery` and the OS name.

The [release workflow](../.github/workflows/release.yml) runs the ordinary Notes suite on all three platforms before packaging. The Windows job and Windows push CI also opt into the native credential check. The [Windows helper](../scripts/notes-sync-check/check-windows.sh) rejects a missing completion line, including a filter that selects zero tests.

### Signed Windows application

The release installer test uses the runner's local profile without sync. On first launch it [creates and tags a note](../tests/background/notes-reopen.shot). On first launch, update and reinstall it [searches by tag, checks the current revision and previews an earlier version](../tests/installed/notes-history.shot). Require the three completion messages, a final preview capture for each phase and an unchanged vault identifier. Only the final complete uninstall should remove the fixture profile.

### Cloud delivery

Use only an empty disposable folder and synthetic data. Confirm provider upload after rotation. Where the provider supports it, evict the **local downloaded copies** of the uploaded test files, confirm their absence and download them again. Compare every retrieved byte before running recovery in a clean process. Record uploaded counts, conflicts and any provider error. Recovery on one computer covers a network round trip. Multi-device folder delivery requires a second computer with its own provider client.

## Two computers

Use the same revision of the repository, Rust toolchain and Git on both computers. Generate a fresh public ID once with `openssl rand -hex 16`. On both computers set the same value and define this shell function from the repository root.

```sh
export NUS_GATE_RUN='<32 lowercase hex characters>'
notes_device_gate() {
  NUS_GATE_ROLE="$1" cargo test --locked --manifest-path scripts/notes-sync-check/Cargo.toml \
    --lib gates::device -- --ignored --exact --nocapture --test-threads=1
}
```

Choose one carrier on both computers.

- For a synced folder, set `export NUS_GATE_FOLDER='/absolute/path/to/disposable/shared/parent'` on each device. The parent must already sync. The desk creates a new child named `nus-gate-$NUS_GATE_RUN`. **Wait for the provider to finish syncing in both directions before every handoff**, including initial creation and rotation.
- For hosted Git, create a dedicated empty private fixture using an authorized account. Use the complete ID in `export NUS_GATE_GIT="ssh://git@HOST/OWNER/nus-gate-${NUS_GATE_RUN}.git"`. A credential-free HTTPS URL also works. For the project's GitHub account the driver also accepts `git@github.com:cbassuarez/nus-notes-gate-<first-eight-hex>.git` with the first eight characters of the run ID.

Leave the unselected variable unset. Copy only the full `GATE …` line into the waiting terminal.

| Step | Desk computer | Laptop computer |
| --- | --- | --- |
| 1 | Run `notes_device_gate desk`. It publishes the base, saves a local edit and prints `GATE base`. | After delivery, run `notes_device_gate laptop` and paste `GATE base`. |
| 2 | Paste `GATE laptop` to publish the desk edit. | The laptop saved its own edit before receiving the desk edit. Paste `GATE desk` to review the fork and choose the desk version. |
| 3 | After the laptop passes, paste `GATE merged`. The desk verifies the resolution and rotates the key. | Wait for the desk to pass and for rotation to arrive. |
| 4 | Both editor processes must have exited. | Run `notes_device_gate recover` and paste `GATE rotated`. |

**Pass** when all three tests exit successfully, home IDs differ and the `merged`, `rotated` and `recovered` digests match. Each digest covers the exact SHA-256 hashes of the base, both independently saved branches and the two-parent resolution, in that order. The driver compares archived bytes to carrier bytes, checks parent links and requires the old catalog and four old objects to be absent from the current carrier after rotation. Git history or provider backups may retain earlier ciphertext.

Record the revision, device models and OS versions, provider, run ID, three home IDs and digest lines. Preserve failure output.

### When only one computer has hosted Git access

Keep the provider login on the desk computer. Use an empty bare Git repository named for this run on the laptop and set the laptop's `NUS_GATE_GIT` to that absolute path. Relay commits over SSH through a dedicated desk clone. Confirm matching commit IDs after each transfer. Only fast-forward and stop on divergence.

1. Relay the hosted seed to the laptop. After the laptop prints `GATE laptop`, fetch its join commit and push it to the host **before** acknowledging it on the desk.
2. Relay the desk edit to the laptop. Fetch the laptop's resolution and push it to the host before giving the desk `GATE merged`.
3. After rotation, run recovery from a fresh hosted clone on the desk. Make a second fresh clone from the host and relay that to a new empty bare repository on the laptop. Recover on the laptop from that new repository.
4. Require four different home IDs, matching digests and both recovery processes passing. Record that the laptop used a Git relay. This checks the hosted round trip and the second device's history implementation. Direct provider login from the laptop and OS credential storage require separate checks.

**Retry in the dedicated Git fixture.** Stop the interrupted processes. On the desk only set `export NUS_GATE_RETRY="$NUS_GATE_RUN"` to the previous full ID. Generate a new ID with the same eight-character prefix and set it on both computers. Repeat from step 1. The desk authenticates the previous synthetic seed before appending to a nonempty repo. If no seed reached Git, use a fresh empty fixture instead. Never reset the remote. Unset `NUS_GATE_RETRY` for new fixtures.
