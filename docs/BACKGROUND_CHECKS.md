# Background checks and window requests

## Work in Hatch and the menu bar

Use the CLI from the same build as the running NUS app. It uses the existing authenticated local instance. Set `NUS_INSTANCE` to the intended installation’s `profile/instance` file when working with multiple builds.

```sh
nus ping --agent Codex send "Background checks complete"
nus ping --agent Codex run "Rust tests" -- cargo test --locked
nus ping --agent Codex --timeout 120 request "Run native window and keyboard tests" -- python3 scripts/check-window-pages.py dist/nus.app
nus ping list --json
```

**Send** posts a message. **Run** starts a background job immediately and reports its exit status. **Request** waits for permission before starting the command. Only use Run with jobs you know can stay in the background. The CLI runs the command locally with the caller’s normal permissions and streams. NUS receives the label and status. Keep sensitive information out of names and reasons.

On macOS, click the NUS menu bar icon to toggle the drawer. Right-click or Control-click the icon for shortcuts to Hatch, the main window and Quit. Open **Work** in the drawer. The three buttons have hover labels and accessible names.

| Icon | Decision |
| --- | --- |
| Slashed circle | Decline this request. |
| Checked window | Allow the waiting command once. |
| Stacked windows | Allow this agent’s requests for the current session. |
| Lock | End session access for future requests. A command already running can finish. |

Hatch shows the same work. Selecting an agent item reveals that request in the drawer. You can hide task names or the Work section in menu bar settings. To review and approve requests, show both. Pings respect Hatch notification settings and stay in memory until dismissed, displaced by newer entries, or NUS quits. The queue holds up to 32 entries. Active jobs and the control for ending a grant are retained.

Requests from a Codex thread share its thread identifier. For other tools, start the process inside `nus ping session -- your-agent` or `nus ping session -- "$SHELL"`. Its children inherit a random session identifier. Use a separate group per agent. Session approval matches the identifier and the agent name. A single check remains available without a session. Session access ends when revoked in the drawer or with `nus ping end`, on normal group exit, after 30 minutes idle, or when NUS quits. Only one window request can be active at a time. The CLI checks in every ten seconds. An abandoned request expires after 30 seconds without a check-in.

This is coordination between trusted local tools. The reason describes the proposed work and does not enforce what a program can do. Request approval wraps the command after `--`. A request with no command releases its one-time grant immediately. Declined or failed requests do not launch commands. Timeout returns 124. Completed jobs return the child’s exit status.

If the CLI reports an invalid job ticket while the drawer still shows a
pending request, quit and reopen the updated NUS app. Older desktop builds
could redact the ticket before the CLI started waiting. The abandoned row
expires on its own. Submit the request again after restarting.

## Run trusted macOS checks without activation

```sh
python3 scripts/run-background.py --preflight tests/background/*.shot
python3 scripts/run-background.py --build --out /tmp/nus-checks tests/background/*.shot
python3 scripts/run-background.py --app dist/nus.app tests/background/pings.shot
python3 scripts/run-background.py --first-run --app dist/nus.app tests/first-run/*.shot
python3 scripts/run-background.py --first-run --app dist/nus.app --mode ink --size 420x520 tests/first-run/profile.shot
```

`notes-reopen.shot` clicks Notes, presses Enter, edits the new note, then
searches for it by tag and opens it again. `notes-history.shot` also checks
revision recovery. Both use the disposable test vault.

`autofill.shot` uses `{autofill}/autofill.html` for a disposable loopback
origin. The runner serves only that page. Use synthetic accounts and
addresses in this fixture. The check never opens the system Passwords app.

`pip-fullscreen.shot` and `video-new-tab.shot` start with the main window
logically focused. They use real page fullscreen and playback in the hidden
app. The first supplies the destination of an app switch, so a manual check
is still needed to confirm the macOS Space closes.

Use `--first-run` for setup scripts. It leaves the disposable profile’s
onboarding marker absent and allows normal arrival animation. Hatch
background operation and Keep Alive stay disabled. The regular suite
continues to start after onboarding. The profile script uses a local
fixture for import and avoids the operating system’s file chooser. It
exercises emoji search, cancellation, category selection, input-method
composition and reopening a saved avatar.

`look-studio.shot` checks that the tool strip works after scrolling,
including arrow navigation, font changes, material selection and reduced
motion. Repeat it with `--mode ink --size 420x520` for the compact layout.

`settings-preview.shot` keeps a browser draft open while exercising mouse,
keyboard and touch. Compare its `actual`, `keyboard` and `original` captures
to check the workspace at full scale. The three `child-*.shot` cases use
local links and simulated wheel phases. Physical trackpad behavior is a
separate check.

The build option uses the normal macOS build prerequisites and a temporary bundle. With an existing bundle the runner first verifies that the binary supports background checks. The runner signs a temporary background-only copy with document handlers removed. Each script gets a disposable profile, a separate log, and its own screenshots. The temporary profile disables Keep Alive so NUS won’t hold test shells open after the check ends. Your normal profile keeps its own settings. The app skips the normal instance handoff, tray, global shortcuts, and Dock startup. The runner requires a completion marker from NUS and writes a JSON report. Tests use synthetic input and app-rendered images. Treat scripts like local programs with access to your files.

A script can use `{fixture}` for the directory containing the script as a file URL. `littlepage {fixture}/media.html` loads a local page directly into Little NUS. The background suite checks split and detached players, two players on a page, navigation, a missing picture, Settings, drafts in Little NUS and split pages, fullscreen layout, and drawer decisions. For composited video the floating window closes after 900 ms without a visible picture, including a fully scrolled-away source. Playback stays in the page.

The `menu-primary.shot` check sends a synthetic button press and release through the same click mapping as the tray icon. It verifies that a single click toggles the drawer and leaves a request pending. It does not register a macOS status item or take focus.

On macOS, `traffic-hover.shot` checks native hit targets and the group’s tracking area. It compares each AppKit button’s own rendering before, during, and after a simulated hover. It leaves the system pointer alone.

Foreground, native menu, key-window, and real pointer or click checks require a visible window. Preflight returns 77 for the batch if any case needs one. Split those cases out and request a time slot explicitly. Background runs never retry as foreground tests. For a completion ping from the regular app, wrap the background runner with `nus ping run "Background checks" -- python3 scripts/run-background.py ...`.

To test CLI approval, rejection, and exit propagation through a temporary loopback instance, build the CLI and run the opt-in check.

```sh
cargo build --locked -p nus-cli
NUS_CHECK_CLI="$PWD/target/debug/nus" cargo test --manifest-path spikes/composite/Cargo.toml --bin composite ping_cli_roundtrip -- --ignored
```
