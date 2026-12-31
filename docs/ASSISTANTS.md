# Working with assistants in nus

## Start with a failed command

Focus the terminal and select the command block you want to discuss. Open **Ask** from the header or press Ctrl+Shift+?. Write a question and choose one of these paths.

| Action | What happens |
| --- | --- |
| **Ask** or Enter | Sends one question and the enabled context to the selected connection. Earlier answers stay in the panel. They are not appended to each new prompt. |
| **Review** | Freezes a snapshot and shows the outgoing text and destination before sending. **Back** returns to your question. |
| **CLI draft** | Prepares text for a terminal assistant. **Copy draft** puts it on the clipboard. Paste it into the terminal of your choice when ready. |
| **Work in a copy** | Shows the work connection, project, command, check and task. **Start copy** starts a background job. You can keep typing, change tabs, and review it later in Hatch. |
| **Setup** | Opens Settings → Assistants. Choose **Back to Ask** to return to your draft. |

**Stop** or Escape ends the local Ask request while preserving the next draft. Closing the panel also cancels the local request. An external provider may already have received the prompt or started billing. Code actions become available once the answer is complete.

Click the assistant name above your draft to choose the default for Ask. Use the arrow keys to browse, Enter to select or Escape to go back. You can select, edit and undo text in a draft without sending keystrokes to the shell.

The shell and its selected or latest command block are enabled by default. The block includes up to 60 lines of output. Turn off any context you do not wish to send. The editor chip includes the current file or note excerpt. The memory chip includes the workspace memory file.

**Page** uses the reader’s text from the browser beside this shell, up to 6,000 characters plus page title and URL. **Tabs** shares tab details. Both require a fresh selection for each request and show a review before sending, even with older settings or a saved skill. Navigation, page replacement, timeout or an unreadable page during capture stops that request. If you already have a snapshot, it stays frozen. Go back and capture again to include newer text.

Read the snapshot before approving it. Pages can echo typed values into readable content. Sensitive-text detection is best effort. A screenshot can show every visible field.

## Bring a connection

In **Settings → Assistants → Connections**, save a named connection and select **Use for Ask** or **Use for Work**. Interactive terminals have a separate default. Selecting a custom Ask connection leaves your terminal launcher alone.

| Kind | Setup |
| --- | --- |
| Model endpoint | Supply a compatible chat-completions base URL, such as `http://127.0.0.1:1234/v1`, and the model ID served there. Model discovery is optional. For a remote server use HTTPS. When authentication is needed, supply the name of an environment variable ending in `_KEY` or `_TOKEN` available to nus. Keep the value out of settings. |
| Ask command | Supply a trusted command that reads the prompt from standard input, writes a text answer to standard output, and exits. You can keep using an existing `profile/assistants.json` command. |
| Work command | Supply a trusted, noninteractive command that reads the task from standard input, edits files in its working directory and exits. Add a project check command, such as `npm test`, that returns zero only on success. |
| ACP agent | Supply the startup command for an already authenticated Agent Client Protocol v1 stdio adapter, plus a project check. Leave the model blank to use the adapter’s default. A pinned model requires advertised options and confirmation of the requested value before the task is sent. |

Opening Settings and editing an executable do not run sign-in checks. Choose **Check connections** to run the built-in tools’ account checks. Those tools can request Keychain access.

A connection check, a model list and a successful answer are different signals. Testing an endpoint with a prompt can incur a provider charge. Unavailable explicit selections are never silently replaced. A loopback URL describes the immediate destination. The server can still call an external service.

**Work** in Settings also lists running terminal sessions. You can return to an existing session in either half of a split. Interactive CLIs own their model selection, permissions and login. Built-in launchers support Claude, Codex and Ollama. Claude and Codex each have their own terminal effort setting. A CLI's exit code does not certify the changes it made.

## Review and protect your work

The background worker creates a temporary checkout from the project's current Git commit. It runs the agent and the required check in that checkout. Local uncommitted edits, ignored dependencies, unsaved buffers and local environment files are not copied from your working tree. Choose a folder present in the commit and configure a check appropriate for that project.

These commands run as your operating-system user. A separate checkout keeps ordinary relative edits apart. It does **not** restrict the program’s access to files, credentials, networking or other processes. Only configure programs and run projects you trust.

The worker supplies an available loopback port number in `PORT` and `NUS_TEST_PORT`. The project must bind it and handle a possible collision. `NUS_BROWSER_PROFILE` points to a new temporary directory. Browser checks can use it for an independent profile. These variables are optional conventions for the tools you launch. The user’s active browser is never needed for a check.

Open **Hatch → Work** and select the job. **Output** shows the agent and check output. **Changes** shows the patch. A check must succeed and leave the reviewed files unchanged before **Apply** is available. Apply verifies the original files and branch, then updates only the reviewed files without staging. Close affected files in any NUS editor window before applying or undoing, even when clean. Review external editor buffers before applying. **Undo** reverses the patch while the review is retained and those files still match. **Stop** cancels active work. **Discard** asks you to confirm before removing the temporary copy. **Done** ends review.

Each window has one managed task at a time. The native ACP client supports one turn and cancellation. It declines interactive permissions and does not provide client-side file or terminal tools. Use an interactive session for those workflows. Review is limited to small UTF-8 text patches, up to 128 paths and 128 KiB. Review work before closing the window. Temporary tasks do not survive quit.

## Let a terminal assistant request a page

Register the bundled `nus mcp` bridge from the assistant’s own configuration. That bridge exposes tools to the external assistant. It is independent of an ACP Work connection.

Requests from a nus terminal use its pane identity. Outside nus, specify a tab for page reads. The bundled bridge asks you on the target page before sharing text, title and URL, HTML, logs or a screenshot. **Share once** is specific to the request. Actions are governed separately by the Hands settings. Escape declines, and normal typing takes over and continues to the page. An MCP page open creates a background tab with a separate in-memory assistant cookie jar shared for the app run. An ordinary local CLI or shell program remains a trusted local program.

## Verify locally

From the repository root, use a current macOS test bundle with the background runner. The assistant fixtures create temporary homes and repositories, supply local command and protocol peers, and do not require real provider credentials.

```sh
python3 scripts/run-background.py --preflight tests/assistants/*.shot
python3 scripts/run-background.py --app dist/nus.app --out /tmp/nus-assistant-checks tests/assistants/*.shot
```

The `acp-browser.shot` fixture runs the checkout in NUS’s own background assistant tab and checks the result through a loopback server. No external browser is launched. Each background case uses a new process-local vault key for encrypted test data and the browser’s mock Keychain. The runner rejects older bundles and fails a case if an OS vault marker or lock appears. The native tests check the receiving end of the request and the original Git files as well as UI state.
