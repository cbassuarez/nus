#!/usr/bin/env bash
# Keep this opt-in even when running the ordinary suite with --ignored.
set -euo pipefail
[[ "${RUNNER_OS:-}" == Windows && "${NUS_NOTES_KEYCHAIN_GATE:-}" == temporary ]]
log="$RUNNER_TEMP/notes-credential-check.log"
cargo test --locked "$@" --manifest-path scripts/notes-sync-check/Cargo.toml --lib \
  keychain::native_recovery -- --ignored --exact --nocapture --test-threads=1 2>&1 | tee "$log"
# A misspelled test filter or an accidentally disabled module runs zero tests
# with a successful exit status. Require the post-cleanup receipt as well.
grep -Fq 'PASS native Notes recovery on windows' "$log"
