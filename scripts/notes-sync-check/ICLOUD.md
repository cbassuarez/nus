# Direct iCloud Drive delivery check

Use a disposable fixture and synthetic edits only. The fixture uses the NUS
folder carrier with a **public test key**, a random device identity and a
temporary local vault. It does not open the user's NUS profile or Keychain.

## Two Macs with iCloud Drive

1. On the sending Mac, start at the checkout root. Choose a fresh run ID.
   Use the following command with the same ID for every stage. The ID contains
   16 lowercase hexadecimal digits and is safe to share with the receiver.

   ```sh
   export NUS_ICLOUD_RUN="$(openssl rand -hex 8)"
   printf 'Run %s\n' "$NUS_ICLOUD_RUN"
   export NUS_ICLOUD_STAGE=seed
   cargo test --locked --manifest-path scripts/notes-sync-check/Cargo.toml \
       --test icloud -- --ignored --exact icloud --nocapture --test-threads=1
   ```

   The seed stage exclusively creates `nus-sync-check-<run>` at the root
   of iCloud Drive. It publishes one encrypted theme and one manifest
   under `Outbound`. The initial readback checks local data only.
2. On an independent Mac signed into the same iCloud Drive, wait for
   `Outbound` and both encrypted files to download. In that checkout, set
   `NUS_ICLOUD_RUN` to the original run ID and `NUS_ICLOUD_STAGE=receive`.
   Run the same Cargo command. A fresh NUS profile reads the edit and sends
   the original data plus a new reply in `Reply`. It refuses to replace an
   existing reply.
3. Back on the first Mac, wait for all three encrypted files under `Reply`.
   Run the command again with `NUS_ICLOUD_STAGE=verify`. This read-only
   check imports both snapshots into temporary profiles and checks their
   identity, contents and exact pairing. The reply includes the digest of
   the original encrypted files, so a stale return cannot pass.
4. Compare all three logs. The input and outbound tree digests must agree.
   The reply and reply tree digests must match on the two machines.
   Save both client observations and the provider's upload status. Only a
   round trip between independent iCloud clients proves direct delivery.
   Test success on a single filesystem proves local correctness only.

## When the second client is iCloud.com or Files

**Web transport with NUS on the Mac.** Download the original `Outbound`
directory through the independently authenticated web client. If needed,
transfer a ZIP of just this directory. Extract into a fresh directory named
`nus-sync-check-<run>` outside iCloud Drive. Set `NUS_ICLOUD_TEST_ROOT` to
that directory's canonical absolute path for the `receive` invocation.
Upload its `Reply` folder through the web client. After iCloud Drive delivers
the reply to the Mac, verify against the original `Outbound`. If using a ZIP,
place only the newly downloaded reply and the original outbound folder
together in a fresh, matching verification root and use the same override
for `verify`. Keep the web transfer evidence and match both sets of digests.
This exercises web delivery in both directions with the NUS engine on one Mac.

**Files transport only.** On another iCloud client, duplicate `Outbound`
in the same run folder and rename the copy `Returned`. On the original Mac
run `NUS_ICLOUD_STAGE=verify-copy` with the same run ID and Cargo command.
This compares every encrypted file and imports the copy into a fresh NUS
profile. It does not establish that a second NUS installation wrote an edit.

The root override is unavailable for seeding. Verification leaves test data
in place. After preserving results, remove only the disposable run folder
and the local transfer copies you created for that run.
