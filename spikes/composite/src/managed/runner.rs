use super::{Result, Worker};
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    time::{Duration, Instant},
};

pub(super) fn in_dir(cmd: &mut Command, cwd: &Path) {
    cmd.current_dir(cwd);
    // Do not let a parent Git hook redirect an operation into another index.
    for key in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_PREFIX",
        "NUS_PANE",
        "NUS_WINDOW",
    ] {
        cmd.env_remove(key);
    }
}

pub(super) fn git(cmd: &mut Command, input: &str) -> Result<String> {
    execute(cmd, input, None, false, None)
}

pub(super) fn prepare(cmd: &mut Command, stop: &AtomicBool) -> Result<String> {
    execute(cmd, "", None, false, Some(stop))
}

pub(super) fn shell(
    worker: &Worker,
    cwd: &Path,
    browser: &Path,
    port: u16,
    script: &str,
    prompt: Option<&str>,
    acp: bool,
) -> Result<()> {
    let mut cmd = if cfg!(windows) {
        let mut cmd = nus_compat::command("cmd.exe");
        cmd.args(["/D", "/C", script]);
        cmd
    } else {
        let mut cmd = nus_compat::command("/bin/sh");
        cmd.args(["-c", script]);
        cmd
    };
    in_dir(&mut cmd, cwd);
    cmd.env("PORT", port.to_string())
        .env("NUS_TEST_PORT", port.to_string())
        .env("NUS_BROWSER_PROFILE", browser);
    let label = if prompt.is_some() {
        "Assistant"
    } else {
        "Check"
    };
    let text = execute(
        &mut cmd,
        prompt.unwrap_or(""),
        Some(worker),
        acp,
        Some(&worker.stop),
    )
    .map_err(|error| format!("{label} failed. {error}"))?;
    worker.log(&format!("{label} finished\n{text}"));
    Ok(())
}

pub(crate) fn terminate(child: &mut Child) {
    #[cfg(unix)]
    {
        // SAFETY: process_group(0) created a separate group owned by this
        // child. Include helpers still holding the output pipes open.
        unsafe {
            libc::kill(-(child.id() as i32), libc::SIGKILL);
        }
    }
    #[cfg(windows)]
    if matches!(child.try_wait(), Ok(None)) {
        let _ = nus_compat::command("taskkill")
            .args(["/T", "/F", "/PID", &child.id().to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn collect(mut stream: impl Read, max: usize, exact: bool) -> Result<String> {
    let mut data = Vec::new();
    stream
        .by_ref()
        .take(max as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    if data.len() > max {
        if exact {
            return Err("Too much output for a safe review.".into());
        }
        std::io::copy(&mut stream, &mut std::io::sink()).map_err(|e| e.to_string())?;
        data.truncate(max);
        data.extend_from_slice(b"\n[output truncated]");
    }
    if exact {
        String::from_utf8(data).map_err(|_| "Only UTF-8 text changes can be reviewed.".into())
    } else {
        Ok(String::from_utf8_lossy(&data).into_owned())
    }
}

// Readers and writers never block the cancellation loop. Even a hung ACP
// handshake, a full stdin pipe or a noisy check has a deadline.
fn execute(
    cmd: &mut Command,
    input: &str,
    worker: Option<&Worker>,
    acp: bool,
    stop: Option<&AtomicBool>,
) -> Result<String> {
    let stopped = || stop.is_some_and(|flag| flag.load(Ordering::Acquire));
    if stopped() {
        return Err("Stopped.".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let exact = worker.is_none();
    let cwd = cmd.get_current_dir().unwrap().to_owned();
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            format!(
                "Could not start {}. {e}",
                cmd.get_program().to_string_lossy()
            )
        })?;
    let input = input.to_owned();
    let model = worker.map(|w| w.model.clone()).unwrap_or_default();
    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let (out_tx, out_rx) = mpsc::channel();
    let (cancel_tx, cancel_rx) = mpsc::channel();
    let (err_tx, err_rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = err_tx.send(collect(stderr, 8192, false));
    });
    std::thread::spawn(move || {
        let result = if acp {
            acp_turn(stdin, stdout, &cwd, &input, &model, cancel_tx)
        } else {
            if !input.is_empty() {
                std::thread::spawn(move || {
                    let _ = stdin.write_all(input.as_bytes());
                });
            } else {
                drop(stdin);
            }
            collect(stdout, if exact { 512 * 1024 } else { 32 * 1024 }, exact)
        };
        let _ = out_tx.send(result);
    });
    let start = Instant::now();
    let budget = if exact { 90 } else { 600 };
    let mut output = None;
    let status = loop {
        if stopped() || start.elapsed().as_secs() >= budget {
            if let Ok((pipe, session)) = cancel_rx.try_recv() {
                // A wedged peer must never block Stop on a write or mutex.
                std::thread::spawn(move || {
                    let _ = send(
                        &pipe,
                        json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":session}}),
                    );
                });
                let _ = out_rx.recv_timeout(Duration::from_millis(200));
            }
            terminate(&mut child);
            return Err(format!("Stopped or exceeded {budget} seconds."));
        }
        if output.is_none() {
            if let Ok(result) = out_rx.try_recv() {
                if acp || result.is_err() {
                    // ACP agents can continue serving turns. We own only this
                    // one. Allow them to see EOF before ending their group.
                    drop(cancel_rx);
                    if acp {
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    terminate(&mut child);
                    if let Some(w) = worker {
                        if let Ok(Ok(errors)) = err_rx.recv_timeout(Duration::from_millis(120)) {
                            w.log(&errors);
                        }
                    }
                    return result;
                }
                output = Some(result);
            }
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => std::thread::sleep(Duration::from_millis(if exact { 5 } else { 25 })),
            Err(e) => {
                terminate(&mut child);
                return Err(e.to_string());
            }
        }
    };
    #[cfg(unix)]
    if !exact {
        // A foreground shell can leave a server behind after exiting.
        terminate(&mut child);
    }
    let errors = err_rx
        .recv_timeout(Duration::from_secs(1))
        .ok()
        .and_then(|v| v.ok())
        .unwrap_or_default();
    let output = output.unwrap_or_else(|| {
        out_rx
            .recv_timeout(Duration::from_secs(1))
            .unwrap_or_else(|_| Err("The command left an output pipe open.".into()))
    });
    if !status.success() {
        if let Some(w) = worker {
            if let Ok(out) = output {
                w.log(&out);
            }
            w.log(&errors);
        }
        return Err(format!(
            "{status}. {}",
            errors.lines().next().unwrap_or("See the task log.")
        ));
    }
    if let Some(w) = worker {
        w.log(&errors);
    }
    output
}

type Pipe = Arc<Mutex<ChildStdin>>;
fn send(pipe: &Pipe, v: Value) -> Result<()> {
    let mut stream = pipe.lock().map_err(|_| "Agent stdin disconnected.")?;
    writeln!(stream, "{v}")
        .and_then(|_| stream.flush())
        .map_err(|e| e.to_string())
}

fn model_option(result: &Value) -> Option<&Value> {
    result["configOptions"].as_array()?.iter().find(|v| {
        v["type"] == "select"
            && (v["category"] == "model" || (v["category"].is_null() && v["id"] == "model"))
    })
}

fn offers(option: &Value, model: &str) -> bool {
    option["options"].as_array().is_some_and(|entries| {
        entries.iter().any(|entry| {
            entry["value"] == model
                || entry["options"]
                    .as_array()
                    .is_some_and(|group| group.iter().any(|item| item["value"] == model))
        })
    })
}

// ACP v1 over newline-delimited JSON-RPC. No filesystem, terminal, login or
// MCP capabilities are advertised by this client. An agent requiring more
// access must use its own interactive session.
fn acp_turn(
    tx: ChildStdin,
    stdout: ChildStdout,
    cwd: &Path,
    prompt: &str,
    model: &str,
    cancel: mpsc::Sender<(Pipe, String)>,
) -> Result<String> {
    let tx = Arc::new(Mutex::new(tx));
    let mut reader = BufReader::new(stdout);
    let mut session = String::new();
    let mut log = String::new();
    let mut config_id = String::new();
    let methods = [
        "initialize",
        "session/options",
        "session/new",
        "session/prompt",
    ];
    for (id, method) in methods
        .into_iter()
        .filter(|m| *m != "session/options" || !model.is_empty())
        .enumerate()
    {
        let params = match method {
            "initialize" => {
                json!({"protocolVersion":1,"clientCapabilities":{},"clientInfo":{"name":"nus","version":env!("CARGO_PKG_VERSION")}})
            }
            "session/options" => json!({"cwd":cwd}),
            "session/new" if model.is_empty() => json!({"cwd":cwd,"mcpServers":[]}),
            "session/new" => {
                json!({"cwd":cwd,"mcpServers":[],"configOptions":[{"configId":config_id, "value":model}]})
            }
            _ => json!({"sessionId":session,"prompt":[{"type":"text","text":prompt}]}),
        };
        send(
            &tx,
            json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}),
        )?;
        if method == "session/prompt" {
            let _ = cancel.send((tx.clone(), session.clone()));
        }
        let result = loop {
            let mut line = String::new();
            let n = reader
                .by_ref()
                .take(1_048_577)
                .read_line(&mut line)
                .map_err(|e| e.to_string())?;
            if n == 0 {
                return Err("ACP agent closed the connection early. Check its login.".into());
            }
            if n > 1_048_576 {
                return Err("ACP message exceeded 1 MiB.".into());
            }
            let msg: Value = serde_json::from_str(&line)
                .map_err(|_| "Invalid ACP reply. Check the configured command.")?;
            if msg["jsonrpc"] != "2.0" {
                return Err("Expected JSON-RPC 2.0.".into());
            }
            if let Some(call) = msg["method"].as_str() {
                if let Some(request) = msg.get("id") {
                    let answer = if call == "session/request_permission" {
                        json!({"jsonrpc":"2.0","id":request,"result":{"outcome":{"outcome":"cancelled"}}})
                    } else {
                        json!({"jsonrpc":"2.0","id":request,"error":{"code":-32601,"message":"Unsupported client method"}})
                    };
                    send(&tx, answer)?;
                    if call == "session/request_permission" {
                        return Err("The agent requested permission. No access was granted. Use its interactive terminal.".into());
                    }
                } else if call == "session/update"
                    && method == "session/prompt"
                    && msg["params"]["sessionId"] == session
                {
                    let update = &msg["params"]["update"];
                    if update["sessionUpdate"] == "agent_message_chunk" && log.len() < 32 * 1024 {
                        log.extend(
                            update["content"]["text"]
                                .as_str()
                                .unwrap_or_default()
                                .chars()
                                .take(8192),
                        );
                    }
                }
                continue;
            }
            if msg["id"] != id {
                return Err("Unexpected ACP response ID.".into());
            }
            if let Some(error) = msg.get("error") {
                return Err(format!(
                    "ACP {method} failed. {}",
                    error["message"]
                        .as_str()
                        .unwrap_or("Open the agent to check its login.")
                ));
            }
            break msg["result"].clone();
        };
        match method {
            "initialize" => {
                if result["protocolVersion"] != 1 {
                    return Err("This connection requires an ACP v1 agent.".into());
                }
                if !model.is_empty()
                    && !result["agentCapabilities"]["sessionCapabilities"]["options"].is_object()
                {
                    return Err("The agent cannot preselect a model. Clear the model ID to use its default. No prompt sent.".into());
                }
            }
            "session/options" => {
                let opt = model_option(&result)
                    .filter(|opt| offers(opt, model))
                    .ok_or("The requested model is not available. No prompt sent.")?;
                config_id = opt["id"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or("Missing model option ID.")?
                    .into();
            }
            "session/new" => {
                session = result["sessionId"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or("No ACP session ID.")?
                    .into();
                let actual = model_option(&result);
                if !model.is_empty()
                    && !actual
                        .is_some_and(|opt| opt["id"] == config_id && opt["currentValue"] == model)
                {
                    return Err(
                        "The agent did not confirm the requested model. No prompt sent.".into(),
                    );
                }
                if let Some(m) = actual.and_then(|opt| opt["currentValue"].as_str()) {
                    log.push_str(&format!("Model  {m}\n"));
                }
            }
            "session/prompt" if result["stopReason"] != "end_turn" => {
                return Err("ACP turn did not complete.".into())
            }
            _ => {}
        }
    }
    Ok(log)
}
