// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared test-only JSON-RPC and CLI stand-in binary for `vlie-xtask` tests.
//!
//! Speaks both Content-Length (LSP) and newline-delimited (MCP) JSON-RPC
//! framings and selects its scenario from `VLIE_TEST_STUB_MODE`.

use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use url::Url;

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(error) => {
            let _ = writeln!(io::stderr(), "xtask-test-stub: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<ExitCode> {
    let mode = env::var("VLIE_TEST_STUB_MODE").context("missing VLIE_TEST_STUB_MODE")?;
    match mode.as_str() {
        "smoke" => run_smoke(),
        "first-use" => run_first_use(),
        "pgo-engine" => run_pgo_engine(),
        "pgo-trace" => run_pgo_trace(),
        "server-lsp-retries" => run_server_lsp_retries(),
        "server-mcp-echo" => run_server_mcp_echo(),
        "server-mcp-cancel" => run_server_mcp_cancel(),
        "server-notices-cargo" => run_server_notices_cargo(),
        "contribution-gh" => run_contribution_gh(),
        other => bail!("unknown VLIE_TEST_STUB_MODE: {other}"),
    }
}

fn read_strict_content_length(input: &mut impl BufRead) -> Result<Option<Value>> {
    let mut header = Vec::new();
    if input.read_until(b'\n', &mut header)? == 0 {
        return Ok(None);
    }
    ensure!(
        header.starts_with(b"Content-Length: ") && header.ends_with(b"\r\n"),
        "expected `Content-Length: <n>\\r\\n` header, got {:?}",
        String::from_utf8_lossy(&header)
    );
    let len_str = std::str::from_utf8(&header[b"Content-Length: ".len()..header.len() - 2])
        .context("non-UTF-8 Content-Length")?;
    let len: usize = len_str.trim().parse().context("invalid Content-Length")?;

    let mut sep = Vec::new();
    input.read_until(b'\n', &mut sep)?;
    ensure!(
        sep == b"\r\n",
        "expected `\\r\\n` header terminator, got {:?}",
        String::from_utf8_lossy(&sep)
    );

    let mut body = vec![0u8; len];
    input.read_exact(&mut body)?;
    Ok(Some(serde_json::from_slice(&body)?))
}

fn read_content_length(input: &mut impl BufRead) -> Result<Option<Value>> {
    let mut length: Option<usize> = None;
    let mut line = Vec::new();
    loop {
        line.clear();
        if input.read_until(b'\n', &mut line)? == 0 {
            return Ok(None);
        }
        if line == b"\r\n" || line == b"\n" {
            let len = length.context("missing Content-Length header")?;
            let mut body = vec![0u8; len];
            input.read_exact(&mut body)?;
            return Ok(Some(serde_json::from_slice(&body)?));
        }
        let text = std::str::from_utf8(&line).context("non-UTF-8 header line")?;
        if let Some((name, value)) = text.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = Some(value.trim().parse().context("invalid Content-Length")?);
        }
    }
}

/// The value `message` holds under `key`, which can be null. Indexing reads an
/// absent key as null, so a check through it passes on a message without one.
fn field<'a>(message: &'a Value, key: &str) -> Result<&'a Value> {
    message
        .get(key)
        .with_context(|| format!("missing `{key}` in {message}"))
}

/// The id of `request`, which its client counts up.
fn request_id(request: &Value) -> Result<i64> {
    field(request, "id")?
        .as_i64()
        .with_context(|| format!("`id` is not a number in {request}"))
}

fn write_content_length(output: &mut impl Write, message: &Value) -> Result<()> {
    let body = serde_json::to_vec(message)?;
    write!(output, "Content-Length: {}\r\n\r\n", body.len())?;
    output.write_all(&body)?;
    output.flush()?;
    Ok(())
}

fn write_jsonrpc_cl(output: &mut impl Write, mut message: Value) -> Result<()> {
    if let Some(obj) = message.as_object_mut() {
        obj.entry("jsonrpc").or_insert_with(|| json!("2.0"));
    }
    write_content_length(output, &message)
}

fn read_newline_json(input: &mut impl BufRead) -> Result<Option<Value>> {
    let mut line = String::new();
    if input.read_line(&mut line)? == 0 {
        return Ok(None);
    }
    Ok(Some(serde_json::from_str(&line)?))
}

fn write_newline_json(output: &mut impl Write, message: &Value) -> Result<()> {
    serde_json::to_writer(&mut *output, message)?;
    output.write_all(b"\n")?;
    output.flush()?;
    Ok(())
}

fn run_smoke() -> Result<ExitCode> {
    let args: Vec<String> = env::args().collect();
    let mode = env::var("SMOKE_FAILURE").unwrap_or_default();
    let codes = [("JavaSmoke.java", "J08001"), ("KotlinSmoke.kt", "K08001")];

    ensure!(
        env::var_os("VLIE_NO_DAEMON").is_none() && env::var_os("VLIE_DAEMON_ADDR").is_none(),
        "VLIE_NO_DAEMON and VLIE_DAEMON_ADDR must be cleared"
    );
    #[cfg(unix)]
    if mode == "caller-environment" {
        use std::os::unix::fs::PermissionsExt;

        ensure!(
            env::var_os("VLIE_DAEMON_ENABLED").is_none(),
            "VLIE_DAEMON_ENABLED must be cleared"
        );
        ensure!(
            env::var("VLIE_DAEMON_IDLE_TIMEOUT_SECS").is_ok_and(|limit| limit == "0"),
            "the daemon must leave with its last client"
        );
        let daemon_dir = env::var_os("VLIE_DAEMON_DIR").context("VLIE_DAEMON_DIR")?;
        let mode = fs::metadata(daemon_dir)?.permissions().mode() & 0o777;
        ensure!(mode == 0o700, "the daemon directory has mode {mode:o}");
    }
    let subcommand = args
        .get(1)
        .map(String::as_str)
        .context("missing subcommand")?;
    if mode != format!("no-daemon-{subcommand}") {
        let method = if subcommand == "lsp" {
            "lsp"
        } else {
            "command"
        };
        let daemon_dir = PathBuf::from(env::var("VLIE_DAEMON_DIR").context("VLIE_DAEMON_DIR")?);
        let log = daemon_dir.join("vlie").join("vlied.log");
        if let Some(parent) = log.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut file = OpenOptions::new().create(true).append(true).open(&log)?;
        if mode == "daemon-lifetime-unlogged" {
            writeln!(file, "vlied: a worker runs a {method} call")?;
        } else {
            writeln!(
                file,
                "vlied: started process=1\nvlied: a worker runs a {method} call\nvlied: stopped, as no client is connected"
            )?;
        }
    }

    if subcommand == "check" {
        ensure!(
            args.get(2..7).is_some_and(|slice| {
                slice == ["--no-sync", "--format", "json", "--limit", "0"]
            }),
            "unexpected check arguments: {args:?}"
        );
        let target = args.get(7).context("missing check target")?;
        ensure!(
            fs::canonicalize(target)? == fs::canonicalize(env::current_dir()?)?,
            "check target does not match cwd"
        );
        let mut stdout = io::stdout().lock();
        for (name, code) in codes {
            ensure!(Path::new(name).is_file(), "missing fixture {name}");
            if mode != "missing-cli" || name != "KotlinSmoke.kt" {
                writeln!(
                    stdout,
                    "{}",
                    json!({"file": name, "code": code, "severity": "error"})
                )?;
            }
        }
        if mode == "skipped-extensions" {
            writeln!(
                stdout,
                "{}",
                json!({"skipped_extensions": ["own"], "message": "Workspace extensions skipped"})
            )?;
        }
        if mode == "missing-severity" {
            writeln!(
                stdout,
                "{}",
                json!({"file": "JavaSmoke.java", "code": "J08001"})
            )?;
        }
        return Ok(ExitCode::from(if mode == "cli-exit" { 2 } else { 1 }));
    }

    ensure!(
        args.len() == 2 && subcommand == "lsp",
        "unexpected lsp arguments: {args:?}"
    );
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = BufReader::new(stdin.lock());
    let mut writer = stdout.lock();

    let read_method =
        |reader: &mut BufReader<io::StdinLock<'_>>, expected: &str| -> Result<Option<Value>> {
            let Some(msg) = read_strict_content_length(reader)? else {
                return Ok(None);
            };
            ensure!(
                msg.get("method").and_then(Value::as_str) == Some(expected),
                "expected method {expected}, got {msg}"
            );
            Ok(Some(msg))
        };

    let init = read_method(&mut reader, "initialize")?.context("missing initialize")?;
    if mode == "initialize-cancelled" {
        write_jsonrpc_cl(
            &mut writer,
            json!({"id": field(&init, "id")?, "error": {"code": -32802, "message": "injected error"}}),
        )?;
        return Ok(ExitCode::SUCCESS);
    }
    if mode == "initialize-crash" {
        writeln!(io::stderr().lock(), "injected initialize panic")?;
        return Ok(ExitCode::FAILURE);
    }
    write_jsonrpc_cl(
        &mut writer,
        json!({"id": field(&init, "id")?, "result": {"capabilities": {"diagnosticProvider": {}}}}),
    )?;
    read_method(&mut reader, "initialized")?.context("missing initialized")?;
    write_jsonrpc_cl(
        &mut writer,
        json!({"method": "$/logTrace", "params": {"message": "indexed café"}}),
    )?;

    for (name, code) in codes {
        let did_open = read_method(&mut reader, "textDocument/didOpen")?
            .context("missing textDocument/didOpen")?;
        let doc = &did_open["params"]["textDocument"];
        let expected_uri = Url::from_file_path(fs::canonicalize(name)?)
            .map_err(|()| anyhow::anyhow!("invalid path {name}"))?
            .to_string();
        ensure!(doc["uri"].as_str() == Some(expected_uri.as_str()));
        let expected_lang = if name.ends_with(".java") {
            "java"
        } else {
            "kotlin"
        };
        ensure!(doc["languageId"].as_str() == Some(expected_lang));
        ensure!(doc["text"].as_str() == Some(fs::read_to_string(name)?.as_str()));

        let mut request = read_method(&mut reader, "textDocument/diagnostic")?
            .context("missing textDocument/diagnostic")?;
        ensure!(request["params"]["textDocument"]["uri"] == doc["uri"]);
        if mode == "pull-error" {
            write_jsonrpc_cl(
                &mut writer,
                json!({"id": field(&request, "id")?, "error": {"code": -32603, "message": "injected error"}}),
            )?;
            return Ok(ExitCode::SUCCESS);
        }
        if mode == "pull-always-cancelled"
            || (mode == "pull-cancelled-once" && name == "JavaSmoke.java")
        {
            loop {
                write_jsonrpc_cl(
                    &mut writer,
                    json!({"id": field(&request, "id")?, "error": {"code": -32802, "message": "injected error"}}),
                )?;
                let Some(retry) = read_method(&mut reader, "textDocument/diagnostic")? else {
                    return Ok(ExitCode::SUCCESS);
                };
                ensure!(
                    request_id(&retry)? > request_id(&request)?,
                    "retry id did not increase: {retry}"
                );
                ensure!(retry["params"] == request["params"]);
                request = retry;
                if mode == "pull-cancelled-once" {
                    break;
                }
            }
        }

        let items = if mode == "missing-lsp" {
            json!([])
        } else if mode == "codeless-lsp" && name == "JavaSmoke.java" {
            json!([{"code": code, "severity": 1}, {"severity": 1}])
        } else if mode == "non-string-code-lsp" && name == "JavaSmoke.java" {
            json!([{"code": code, "severity": 1}, {"code": 123, "severity": 1}])
        } else {
            json!([{"code": code, "severity": 1}])
        };
        write_jsonrpc_cl(
            &mut writer,
            json!({"id": field(&request, "id")?, "result": {"kind": "full", "items": items}}),
        )?;
    }

    let shutdown = read_method(&mut reader, "shutdown")?.context("missing shutdown")?;
    write_jsonrpc_cl(
        &mut writer,
        json!({"id": field(&shutdown, "id")?, "result": null}),
    )?;
    read_method(&mut reader, "exit")?.context("missing exit")?;
    Ok(ExitCode::from(if mode == "lsp-exit" { 3 } else { 0 }))
}

fn cache_start() -> Result<&'static str> {
    let cache = PathBuf::from(env::var("XDG_CACHE_HOME").unwrap_or_else(|_| "/nonexistent".into()));
    let start = if cache.join("vlie").exists() {
        "warm"
    } else {
        "cold"
    };
    if cache.is_dir() {
        fs::create_dir_all(cache.join("vlie"))?;
    }
    Ok(start)
}

fn write_llvm_profile(silent: &str) -> Result<()> {
    let Some(raw) = env::var_os("VLIE_TEST_STUB_PROFILE").map(PathBuf::from) else {
        return Ok(());
    };
    // When training requests no LLVM profiles (such as BOLT training), the
    // inherited path can be the outer job's real coverage pattern. Simulate
    // output only in the known scratch directory of this fixture.
    let Some(root) = env::var_os("VLIE_TEST_STUB_PROFILE_ROOT").map(PathBuf::from) else {
        return Ok(());
    };
    if raw.file_name().and_then(|name| name.to_str()) != Some("vlie-%m.profraw") {
        return Ok(());
    }
    let Some(parent) = raw.parent() else {
        return Ok(());
    };
    let (Ok(root), Ok(directory)) = (root.canonicalize(), parent.canonicalize()) else {
        return Ok(());
    };
    let Ok(scenario) = directory.strip_prefix(&root) else {
        return Ok(());
    };
    let Some(scenario) = scenario.to_str() else {
        return Ok(());
    };
    if !["cli", "lsp", "mcp"].contains(&scenario) || scenario == silent {
        return Ok(());
    }
    let target = directory.join("vlie-0.profraw");
    let mut file = OpenOptions::new().create(true).append(true).open(target)?;
    file.write_all(b"raw")?;
    Ok(())
}

fn run_pgo_engine() -> Result<ExitCode> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args == ["--build-id"] {
        writeln!(io::stdout().lock(), "fixture-build")?;
        return Ok(ExitCode::SUCCESS);
    }
    let log_path = env::var("VLIE_TEST_STUB_LOG").context("VLIE_TEST_STUB_LOG")?;
    let jobs_path = env::var("VLIE_TEST_STUB_JOBS").context("VLIE_TEST_STUB_JOBS")?;
    let status: u8 = env::var("VLIE_TEST_STUB_STATUS")
        .unwrap_or_else(|_| "0".into())
        .parse()
        .context("VLIE_TEST_STUB_STATUS")?;
    let silent = env::var("VLIE_TEST_STUB_SILENT").unwrap_or_default();
    let refuses = env::var("VLIE_TEST_STUB_REFUSES").unwrap_or_default();

    let command = args.get(1).map(String::as_str).context("missing command")?;
    let start = cache_start()?;
    {
        let mut log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(log_path)?;
        writeln!(log, "{start} {}", args.join(" "))?;
    }
    {
        let mut jobs = OpenOptions::new()
            .create(true)
            .append(true)
            .open(jobs_path)?;
        writeln!(
            jobs,
            "{}",
            env::var("VLIE_JOBS").unwrap_or_else(|_| "all".into())
        )?;
    }

    let answer = |msg: &Value| -> Value {
        // `<tool method>:<mode>` refuses only the calls in that mode.
        let mode = msg["params"]["arguments"]["mode"].as_str();
        let (refused, refused_mode) = refuses
            .split_once(':')
            .map_or((refuses.as_str(), None), |(method, mode)| {
                (method, Some(mode))
            });
        if !refuses.is_empty()
            && msg.get("method").and_then(Value::as_str) == Some(refused)
            && (refused_mode.is_none() || refused_mode == mode)
        {
            json!({"error": {"code": -32603, "message": "no"}})
        } else {
            json!({"result": {}})
        }
    };

    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = BufReader::new(stdin.lock());
    let mut writer = stdout.lock();

    if command == "lsp" {
        while let Some(msg) = read_content_length(&mut reader)? {
            if let Some(id) = msg.get("id") {
                let mut reply = answer(&msg);
                if let Some(obj) = reply.as_object_mut() {
                    obj.insert("id".into(), id.clone());
                }
                write_content_length(&mut writer, &reply)?;
            }
            if msg.get("method").and_then(Value::as_str) == Some("initialized") {
                write_content_length(
                    &mut writer,
                    &json!({"method": "$/logTrace", "params": {"message": "indexed 2 files"}}),
                )?;
            }
        }
    } else if command == "mcp" {
        while let Some(msg) = read_newline_json(&mut reader)? {
            let mut reply = answer(&msg);
            if let Some(obj) = reply.as_object_mut() {
                obj.insert("id".into(), field(&msg, "id")?.clone());
            }
            write_newline_json(&mut writer, &reply)?;
        }
    }

    write_llvm_profile(&silent)?;
    Ok(if matches!(command, "lsp" | "mcp") {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(status)
    })
}

fn run_pgo_trace() -> Result<ExitCode> {
    let args: Vec<String> = env::args().skip(1).collect();
    let trace_path = env::var("VLIE_TEST_STUB_TRACE").context("VLIE_TEST_STUB_TRACE")?;
    let command = args.get(1).map(String::as_str).context("missing command")?;
    let start = cache_start()?;

    let mut events = vec![json!({"kind": "cli", "start": start, "args": args})];
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = BufReader::new(stdin.lock());
    let mut writer = stdout.lock();

    if command == "lsp" {
        while let Some(msg) = read_content_length(&mut reader)? {
            events.push(json!({
                "kind": "lsp",
                "start": start,
                "method": msg.get("method").cloned().unwrap_or(Value::Null),
                "params": msg.get("params").cloned().unwrap_or(Value::Null),
            }));
            if let Some(id) = msg.get("id") {
                write_content_length(&mut writer, &json!({"id": id, "result": {}}))?;
            }
            if msg.get("method").and_then(Value::as_str) == Some("initialized") {
                write_content_length(
                    &mut writer,
                    &json!({"method": "$/logTrace", "params": {"message": "indexed 2 files"}}),
                )?;
            }
        }
    } else if command == "mcp" {
        while let Some(msg) = read_newline_json(&mut reader)? {
            events.push(json!({
                "kind": "mcp",
                "start": start,
                "method": msg.get("method").cloned().unwrap_or(Value::Null),
                "params": msg.get("params").cloned().unwrap_or(Value::Null),
            }));
            write_newline_json(
                &mut writer,
                &json!({"id": field(&msg, "id")?, "result": {}}),
            )?;
        }
    }

    write_llvm_profile("")?;
    let mut out = OpenOptions::new()
        .create(true)
        .append(true)
        .open(trace_path)?;
    for event in events {
        serde_json::to_writer(&mut out, &event)?;
        out.write_all(b"\n")?;
    }
    Ok(if matches!(command, "lsp" | "mcp") {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    })
}

fn run_server_lsp_retries() -> Result<ExitCode> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = BufReader::new(stdin.lock());
    let mut writer = stdout.lock();

    // 1st attempt: ContentModified (-32801)
    let req1 = read_content_length(&mut reader)?.context("missing req1")?;
    write_content_length(
        &mut writer,
        &json!({"id": field(&req1, "id")?, "error": {"code": -32801, "message": "modified"}}),
    )?;

    // 2nd attempt: ServerCancelled (-32802)
    let req2 = read_content_length(&mut reader)?.context("missing req2")?;
    write_content_length(
        &mut writer,
        &json!({"id": field(&req2, "id")?, "error": {"code": -32802, "message": "cancelled"}}),
    )?;

    // 3rd attempt: server-to-client requests before reply
    let req3 = read_content_length(&mut reader)?.context("missing req3")?;
    write_content_length(
        &mut writer,
        &json!({"id": 900, "method": "workspace/configuration", "params": {"items": [{}, {}]}}),
    )?;
    let cfg_reply = read_content_length(&mut reader)?.context("missing cfg_reply")?;
    ensure!(
        cfg_reply["id"] == json!(900) && cfg_reply["result"] == json!([null, null]),
        "unexpected workspace/configuration reply: {cfg_reply}"
    );

    write_content_length(
        &mut writer,
        &json!({"id": 901, "method": "client/registerCapability", "params": {}}),
    )?;
    let reg_reply = read_content_length(&mut reader)?.context("missing reg_reply")?;
    ensure!(
        reg_reply["id"] == json!(901) && reg_reply.get("result") == Some(&Value::Null),
        "unexpected registerCapability reply: {reg_reply}"
    );

    write_content_length(
        &mut writer,
        &json!({"id": field(&req3, "id")?, "result": {"ok": true}}),
    )?;
    write_content_length(
        &mut writer,
        &json!({"method": "$/logTrace", "params": {"message": "warming"}}),
    )?;
    write_content_length(
        &mut writer,
        &json!({"method": "$/logTrace", "params": {"message": "indexed 2 files"}}),
    )?;
    Ok(ExitCode::SUCCESS)
}

fn run_server_mcp_echo() -> Result<ExitCode> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = BufReader::new(stdin.lock());
    let mut writer = stdout.lock();

    while let Some(msg) = read_newline_json(&mut reader)? {
        write_newline_json(
            &mut writer,
            &json!({"id": field(&msg, "id")?, "result": {"echo": field(&msg, "method")?}}),
        )?;
    }
    Ok(ExitCode::SUCCESS)
}

fn run_server_mcp_cancel() -> Result<ExitCode> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = BufReader::new(stdin.lock());
    let mut writer = stdout.lock();

    while let Some(msg) = read_newline_json(&mut reader)? {
        write_newline_json(
            &mut writer,
            &json!({"id": field(&msg, "id")?, "error": {"code": -32802, "message": "busy"}}),
        )?;
    }
    Ok(ExitCode::SUCCESS)
}

fn run_first_use() -> Result<ExitCode> {
    let args: Vec<_> = env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("version") => writeln!(io::stdout(), "vlie 0.0.4-pre-alpha")?,
        Some("trust") => {
            for key in ["VLIE_DAEMON_DIR", "TMPDIR"] {
                ensure!(Path::new(&env::var(key)?).is_dir(), "missing {key}");
            }
            ensure!(env::var_os("GRADLE_RO_DEP_CACHE").is_none());
            ensure!(env::var_os("VLIE_DAEMON_ADDRESS").is_none());
            let home = PathBuf::from(env::var_os("HOME").context("isolated home")?);
            ensure!(
                PathBuf::from(env::var_os("XDG_CACHE_HOME").context("isolated cache")?)
                    == home.join(".cache")
            );
            let project = env::current_dir()?;
            let cached = project
                .parent()
                .and_then(Path::file_name)
                .is_some_and(|name| name == "cached");
            if project.file_name().is_some_and(|name| name == "maven") {
                ensure!(env::var("MAVEN_ARGS")?.ends_with(" -o") == cached);
            } else {
                let gradle =
                    PathBuf::from(env::var_os("GRADLE_USER_HOME").context("isolated Gradle home")?);
                let offline = gradle.join("init.d/first-use-offline.gradle");
                ensure!(offline.is_file() == cached);
                if cached {
                    ensure!(
                        fs::read_to_string(offline)?
                            .contains("gradle.startParameter.offline = true")
                    );
                }
            }
        }
        Some("daemon") if args.get(1).is_some_and(|arg| arg == "status") => {
            writeln!(io::stdout(), "{{\"running\":false}}")?;
        }
        Some("daemon") => {}
        Some("lsp") => first_use_lsp()?,
        _ => bail!("unexpected first-use command {args:?}"),
    }
    Ok(ExitCode::SUCCESS)
}

fn first_use_lsp() -> Result<()> {
    let scenario = env::var("FIRST_USE_TEST_SCENARIO").unwrap_or_else(|_| "normal".to_owned());
    let project = env::current_dir()?;
    let root = Url::from_file_path(&project)
        .map_err(|()| anyhow::anyhow!("workspace URI"))?
        .to_string();
    let mut input = BufReader::new(io::stdin().lock());
    let mut output = io::stdout().lock();
    let init = read_content_length(&mut input)?.context("initialize")?;
    ensure!(init["method"] == "initialize" && init["params"]["rootUri"] == root);
    write_jsonrpc_cl(
        &mut output,
        json!({"id": init["id"], "result":{"capabilities":{}}}),
    )?;
    ensure!(read_content_length(&mut input)?.context("initialized")?["method"] == "initialized");
    let app =
        read_content_length(&mut input)?.context("app open")?["params"]["textDocument"]["uri"]
            .clone();
    let probe =
        read_content_length(&mut input)?.context("probe open")?["params"]["textDocument"]["uri"]
            .clone();
    if scenario == "closed" {
        return Ok(());
    }
    write_jsonrpc_cl(
        &mut output,
        json!({"id":2,"method":"workspace/configuration","params":{"items":[{}]}}),
    )?;
    ensure!(
        read_content_length(&mut input)?.context("configuration reply")?["result"]
            == json!([{"sync":"ask","captureBuildDiagnostics":false}])
    );
    write_jsonrpc_cl(
        &mut output,
        json!({"id":3,"method":"window/showMessageRequest","params":{
            "actions":[{"title":"Cancel"},{"title":"Sync"}]
        }}),
    )?;
    ensure!(
        read_content_length(&mut input)?.context("sync reply")?["result"]
            == json!({"title":"Sync"})
    );
    write_jsonrpc_cl(
        &mut output,
        json!({"method":"$/progress","params":{"value":{
            "kind":"begin","title":format!("Syncing {}",project.display())
        }}}),
    )?;
    let publish = |out: &mut io::StdoutLock<'_>,
                   uri: &Value,
                   code: &str,
                   line: u64,
                   message: &str|
     -> Result<()> {
        write_jsonrpc_cl(
            out,
            json!({"method":"textDocument/publishDiagnostics","params":{
                "uri":uri,"diagnostics":[{"code":code,"severity":1,"message":message,
                    "range":{"start":{"line":line,"character":0},"end":{"line":line,"character":1}}}]
            }}),
        )
    };
    let syntax =
        |out: &mut io::StdoutLock<'_>, reader: &mut BufReader<io::StdinLock<'_>>| -> Result<()> {
            publish(out, &probe, "J01022", 1, "error")?;
            let closed = read_content_length(reader)?.context("probe close")?;
            ensure!(
                closed["method"] == "textDocument/didClose"
                    && closed["params"]["textDocument"]["uri"] == probe
            );
            Ok(())
        };
    if scenario != "late" {
        syntax(&mut output, &mut input)?;
    }
    if matches!(scenario.as_str(), "normal" | "pre_sync_only") {
        publish(&mut output, &app, "J08001", 9, "error")?;
    }
    if matches!(scenario.as_str(), "failed" | "incomplete") {
        write_jsonrpc_cl(
            &mut output,
            json!({"method":"vlie/syncStatus","params":{"folderUri":root,"status":scenario}}),
        )?;
        return Ok(());
    }
    if scenario != "missing_model" {
        fs::create_dir(project.join(".vlie"))?;
        fs::write(project.join(".vlie/project.json"), "{}")?;
    }
    write_jsonrpc_cl(
        &mut output,
        json!({"method":"vlie/syncStatus","params":{"folderUri":root,"status":"succeeded"}}),
    )?;
    if matches!(scenario.as_str(), "missing_model" | "pre_sync_only") {
        return Ok(());
    }
    if scenario == "late" {
        syntax(&mut output, &mut input)?;
    }
    if matches!(scenario.as_str(), "normal" | "partial_only") {
        publish(&mut output, &app, "J08001", 9, "error [partial analysis]")?;
    }
    if scenario != "partial_only" {
        publish(&mut output, &app, "J08001", 9, "error")?;
    }
    Ok(())
}

/// The exact Cargo metadata, tree and license output used by the notice tests.
fn run_server_notices_cargo() -> Result<ExitCode> {
    let args: Vec<String> = env::args().skip(1).collect();
    let root = env::current_dir()?;
    let mut calls = OpenOptions::new()
        .create(true)
        .append(true)
        .open(root.join("cargo.calls"))?;
    writeln!(calls, "{}", args.join(" "))?;
    let output = match args.first().map(String::as_str) {
        Some("about") => {
            let fallback = if env::var("VLIE_NOTICES_FALLBACK").as_deref() == Ok("true") {
                "  SPDX fallback: fixture 1.0.0 MIT\n"
            } else {
                ""
            };
            format!("  Crate: fixture 1.0.0\n{fallback}")
        }
        Some("metadata") => json!({
            "packages": [
                {"id": "workspace", "name": "vlie", "version": "2.0.0"},
                {"id": "upstream", "name": "fixture", "version": "1.0.0",
                 "manifest_path": root.join("upstream/Cargo.toml")},
            ],
            "workspace_members": ["workspace"],
        })
        .to_string(),
        Some("tree") if args.iter().any(|arg| arg == "first-target") => "vlie v2.0.0\n".to_owned(),
        Some("tree") if args.iter().any(|arg| arg == "empty-target") => String::new(),
        Some("tree") if args.iter().any(|arg| arg == "unknown-target") => {
            "vlie v2.0.0\nghost v3.0.0\n".to_owned()
        }
        Some("tree") => "fixture v1.0.0\n".to_owned(),
        _ => bail!("unexpected notice Cargo arguments: {args:?}"),
    };
    write!(io::stdout(), "{output}")?;
    Ok(ExitCode::SUCCESS)
}

/// Only the fixture API calls used by the contribution tests. A PATCH writes
/// its payload locally, and never reaches a network service.
fn run_contribution_gh() -> Result<ExitCode> {
    use std::io::Read as _;
    let root = env::current_dir()?;
    if root.join("gh-error").is_file() {
        write!(
            io::stderr(),
            "{}",
            fs::read_to_string(root.join("gh-error"))?
        )?;
        return Ok(ExitCode::FAILURE);
    }
    let args: Vec<String> = env::args().skip(1).collect();
    let method = args
        .iter()
        .position(|arg| arg == "--method")
        .and_then(|i| args.get(i + 1))
        .context("missing method")?;
    let endpoint = args
        .iter()
        .find(|arg| arg.starts_with("repos/vlie-dev/vlie/pulls/241"))
        .context("unexpected fixture endpoint")?;
    if method == "PATCH" && endpoint == "repos/vlie-dev/vlie/pulls/241" {
        let mut payload = String::new();
        io::stdin().read_to_string(&mut payload)?;
        fs::write(root.join("patch.json"), payload)?;
        write!(io::stdout(), "{{}}")?;
        return Ok(ExitCode::SUCCESS);
    }
    ensure!(method == "GET", "unexpected fixture method: {method}");
    let path = match endpoint.as_str() {
        "repos/vlie-dev/vlie/pulls/241" => "pr.json",
        "repos/vlie-dev/vlie/pulls/241/commits?per_page=100" => "commits.json",
        "repos/vlie-dev/vlie/pulls/241/files?per_page=100" => "files.json",
        _ => bail!("unexpected fixture endpoint: {endpoint}"),
    };
    write!(io::stdout(), "{}", fs::read_to_string(root.join(path))?)?;
    Ok(ExitCode::SUCCESS)
}
