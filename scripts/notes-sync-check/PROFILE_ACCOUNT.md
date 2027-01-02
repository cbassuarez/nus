# Hosted GitHub and Keychain check

This opt-in macOS check uses NUS’s Git carrier and Keychain-backed vault
in temporary profiles. It requires an unlocked login Keychain, Git and curl.
Choose a fresh GitHub App authorization or the existing GitHub CLI login for
the project account `cbassuarez`. The app's ordinary repository is never a
valid test target.

## Fresh GitHub App authorization

To check the native credential store independently before authorizing GitHub,
run the following from a normal macOS login session. It provisions temporary
Keychain entries for two synthetic profiles, verifies that a fresh process
can reopen the first, checks both profiles in the isolated worker, and removes
both entries. This preflight requires no network, GitHub account or repository.

```sh
NUS_PROFILE_ACCOUNT_CHECK=keychain cargo test --locked --offline \
    --manifest-path scripts/notes-sync-check/Cargo.toml \
    --test profile_account -- --ignored --exact app_keychain --nocapture --test-threads=1
```

The App check keeps Git and curl in a temporary home directory. A separate
local process checks the native vault and reopens any saved GitHub sign-in
before each step. The parent supplies the isolated worker with only its
fixture vault keys over NUS’s anonymous stdin pipe.

Create an empty private repository under the project account named
`nus-sync-check-` followed by 16 random lowercase hex characters. Enable
device flow on the test GitHub App and install it only on that repository
with **Contents → Read and write**. Keep user access token expiration enabled
to exercise renewal. Supply the **public client ID** only.

```sh
export NUS_TEST_FORGE_REPO='nus-sync-check-REPLACE_WITH_16_HEX'
export NUS_GITHUB_APP_CLIENT_ID='REPLACE_WITH_PUBLIC_CLIENT_ID'
NUS_PROFILE_ACCOUNT_CHECK=github-app cargo test --locked \
    --manifest-path scripts/notes-sync-check/Cargo.toml \
    --test profile_account -- --ignored --exact github --nocapture --test-threads=1
```

Watch the terminal directly. Open [GitHub device approval](https://github.com/login/device),
enter the user code from this run, and check the App and permissions before
approving. Keep the short code out of saved logs and reports. Declining or
letting the code expire ends the check. This mode has no GitHub CLI fallback.

The first process checks the account and private repository, previews an
authenticated clone and saves the sealed credential. The next process
marks only the fixture credential due for renewal. It requests a new
token pair from GitHub, verifies its storage, and publishes the synthetic
desk theme. A fresh checkout reopens the account and verifies the download,
then publishes the reply. The original profile reopens the account, verifies
the reply and signs out.

Require the lines `PASS renewed GitHub App credentials and verified sealed
replacement` and `PASS native Keychain cleanup and GitHub App device flow,
refresh and round trip`. This proves an actual refresh with a simulated
local expiry time. The test removes the temporary local credentials.
The test repository and GitHub App grant remain for the account owner to
manage. This mode uses a random sync key. For the independent receiver
below, start a separate run using the GitHub CLI publication check.

## Two independent authorizations and process restarts

Use another empty private fixture with the GitHub App setup above.
Set `NUS_TEST_FORGE_REPO` and `NUS_GITHUB_APP_CLIENT_ID` for that fixture.
This check requests two separate device approvals. Watch stderr directly
and keep the temporary approval codes out of logs.

```sh
NUS_PROFILE_ACCOUNT_CHECK=github-app cargo test --locked \
    --manifest-path scripts/notes-sync-check/Cargo.toml \
    --test profile_account -- --ignored --exact github_restart --nocapture --test-threads=1
```

The desk publishes an edit. The peer starts with its own empty vault and
authorizes GitHub independently. It recovers the synthetic profile using
24 words passed over an anonymous pipe. Each credential is renewed and
reopened in its own profile. Fresh processes verify both devices' edits
before and after restart, check stable device IDs and a final idle sync,
then sign out and remove only the two temporary Keychain entries.
Require the `PASS two GitHub App approvals` line and a passing test count
of one. The check runs worker processes on one Mac. The desktop wizard
and a physical second device need separate checks.

The same compile-time `NUS_TEST_FORGE_REPO` fixture name is supported in
debug desktop builds used with disposable profiles. Do not run that build
against a normal profile. Release desktop builds always use `nus-profile`.

## iCloud Drive with two isolated profiles

On a Mac signed into iCloud Drive, use an unlocked login Keychain and a
fresh run ID. This command creates one folder named `nus-sync-check-<id>`
directly under iCloud Drive and refuses to reuse an existing folder.

```sh
export NUS_ICLOUD_RUN="$(openssl rand -hex 8)"
NUS_PROFILE_ACCOUNT_CHECK=icloud cargo test --locked \
    --manifest-path scripts/notes-sync-check/Cargo.toml \
    --test profile_account -- --ignored --exact icloud_restart --nocapture --test-threads=1
```

Require one passing test and 12 `ICLOUD_SHA256` lines. Both profiles
reopen in fresh worker processes, exchange changes twice and keep distinct
device IDs. The second restores the first profile's identity with recovery
words. The check removes its two temporary Keychain items and retains the
encrypted folder for readback.

For an independent delivery check, download that exact folder from iCloud
Drive in Safari or on another Mac. Compare both device directories and all
12 hashes, including each `manifest.enc`. Save only the digest and relative
path from each line in a checksum file, separated by two spaces. Run
`shasum -a 256 -c /path/to/checksums` from the root of the independent
download. Two profiles sharing one local folder can finish before iCloud
has uploaded anything. Report web or second-client delivery separately.

## Desktop onboarding

Run `scripts/run-background.py --app /path/to/nus.app --first-run tests/first-run/*.shot`
and `scripts/run-background.py --app /path/to/nus.app tests/background/profile-sync.shot`
on macOS. The iCloud cases use a fresh simulated Drive under a temporary
home. They verify the actual setup controls, including a missing folder on
join. Use the separate checks above for live delivery and Keychain access.

## Existing GitHub CLI sign-in

1. Create an **empty private** repository under the project account. Name it
   `nus-sync-check-` followed by 16 random lowercase hex characters. Leave out
   the README, license and initial commit. The test cannot create a repository.
2. Run the command below from the NUS checkout. Supply only the new repository
   name. Do not enter a token. The command uses the existing GitHub CLI login
   and disables Git's other credential helpers for the test.
3. Look for the completion line and a passing test count of one. The fixture
   removes its temporary vault credentials after checking the profile identity.
   The repository remains available for separate cross-machine checks.

```sh
export NUS_TEST_FORGE_REPO='nus-sync-check-REPLACE_WITH_16_HEX'
NUS_PROFILE_ACCOUNT_CHECK=github-publish cargo test --locked \
    --manifest-path scripts/notes-sync-check/Cargo.toml \
    --test profile_account -- --ignored --exact github --nocapture --test-threads=1
```

For read-only access to the remote, use `github-read` in place of
`github-publish`. This checks sign-in, cloning, account persistence across
a restart and sign-out on one temporary profile. Local Keychain access is
required in both modes. The test checks the destination name both at compile
time and at runtime. Run Cargo again if you change the repository name.

The publish check requires an empty checkout before it starts. It verifies
the private repository and stages the GitHub sign-in in memory. Only after
preview does it save and re-read the sealed account. Separate processes use
the saved login to publish a synthetic theme, receive it in another fresh
profile with a separate Keychain item, send a second theme back and verify
both on the first profile. The last line must include
`PASS native Keychain cleanup and GitHub two-profile round trip`.

All exchanged files are synthetic. The shared sync seed in publish mode is
public test data for use by an independent receiver. Use this fixture only
with disposable content. Each local vault key is fresh and generated
independently. NUS’s production builds still use `nus-profile`.

The account checks run on one Mac. UI interactions and delivery
to a second physical machine require separate verification.

## Verify delivery on a second machine

`tests/delivery.rs` uses the same synthetic fixture. Run the publish check
first. Leave the test repository's default branch for the Git carrier. The
folder carrier needs a separate directory whose basename is the test repo
name. Use a fresh directory and transport only its contents between machines.
The test creates a new local profile and device identity at each stage.

1. Set `NUS_DELIVERY_FOLDER` to the empty absolute directory path and
   `NUS_DELIVERY_STAGE=seed` on the Mac. Run the command below.
2. Deliver that folder to the independent machine. Set the same
   `NUS_TEST_FORGE_REPO`, its local absolute `NUS_DELIVERY_FOLDER`,
   `NUS_DELIVERY_STAGE=receive` and a fresh, positive decimal
   `NUS_DELIVERY_RUN`. Give that machine Git read and write access to the
   fixture only. Run the command. The receiver must pull both themes,
   verify them and publish a distinct reply over each carrier.
3. Deliver the resulting folder back to the Mac. Set
   `NUS_DELIVERY_STAGE=verify` and the same run number. Run the command
   from the Mac. Compare the input and reply digests for each carrier
   with the receiver's output. The device-local marker must stay local.

```sh
cargo test --locked --manifest-path scripts/notes-sync-check/Cargo.toml \
    --test delivery -- --ignored --exact delivery --nocapture --test-threads=1
```

Save the run ID, logs and digest pairs before removing the disposable
repository. When using Git as a folder relay, keep those files on a
separate branch. This exercises NUS's folder format and merge behavior.
An iCloud delivery check requires the actual iCloud service.
