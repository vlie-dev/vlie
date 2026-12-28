// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Run the release acceptance scenario on the assembled Linux assets.

use std::collections::BTreeMap;
use std::env;
use std::ffi::OsString;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail, ensure};
use clap::Args;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::workspace::workspace_root;

use super::{canonical_path, copy_dir_all, wait_until};

#[cfg(test)]
mod tests;

const PROJECTS: &[&str] = &["maven", "gradle"];
const SCRIPT: &str =
    "[c.declaration.target for c in workspace.find('example.answer').items[0].callers().items]";

#[derive(Args)]
pub(crate) struct AcceptanceArgs {
    /// Directory holding the assembled release assets.
    assets: PathBuf,
    /// Release version without leading `v`.
    version: String,
    /// Optional path to paginated GitHub milestones JSON.
    #[arg(long)]
    milestones: Option<PathBuf>,
}

#[derive(Deserialize)]
pub(crate) struct Milestone {
    title: String,
    open_issues: u64,
}

pub(crate) fn run(args: &AcceptanceArgs) -> Result<()> {
    if let Some(path) = &args.milestones {
        let text = fs::read_to_string(path)
            .with_context(|| format!("reading milestones from {}", path.display()))?;
        let pages: Vec<Vec<Milestone>> =
            serde_json::from_str(&text).context("parsing milestones JSON")?;
        check_milestone(&format!("v{}", args.version), &pages)?;
    }
    let assets = canonical_path(&args.assets)?;
    run_scenario(&assets, &args.version)
}

pub(crate) fn check_milestone(tag: &str, pages: &[Vec<Milestone>]) -> Result<()> {
    let matches: Vec<&Milestone> = pages
        .iter()
        .flatten()
        .filter(|item| item.title == tag)
        .collect();
    ensure!(
        matches.len() == 1,
        "Expected one milestone named {tag}, found {}",
        matches.len()
    );
    ensure!(
        matches[0].open_issues == 0,
        "Milestone {tag} has open issues"
    );
    Ok(())
}

/// Spawns `command`, retrying briefly on Linux's transient `ETXTBSY` race when
/// another thread in the same process concurrently forks while a newly written
/// executable script's write descriptor is closing.
fn spawn_retrying_busy(command: &mut Command) -> std::io::Result<std::process::Child> {
    for attempt in 0..20 {
        match command.spawn() {
            Err(err) if err.kind() == std::io::ErrorKind::ExecutableFileBusy && attempt < 19 => {
                thread::sleep(Duration::from_millis(5));
            }
            result => return result,
        }
    }
    unreachable!("loop returns on the final attempt")
}

pub(crate) fn check_project(
    binary: &Path,
    project: &Path,
    env_vars: &BTreeMap<String, OsString>,
) -> Result<()> {
    let project_str = project.to_string_lossy().into_owned();
    for args in [
        vec!["trust", "--grant", &project_str],
        vec!["sync", "--capture", "off", "--project-dir", &project_str],
    ] {
        let mut command = Command::new(binary);
        command.args(&args).current_dir(project).envs(env_vars);
        let mut child = spawn_retrying_busy(&mut command)
            .with_context(|| format!("spawning {} {:?}", binary.display(), args))?;
        let status = wait_until(&mut child, Instant::now() + Duration::from_secs(300))?;
        ensure!(
            status.success(),
            "{} {:?} failed with {status}",
            binary.display(),
            args
        );
    }
    ensure!(
        project.join(".vlie/project.json").is_file(),
        "Sync did not produce the project model"
    );

    let mut command = Command::new(binary);
    command
        .args(["check", "--no-sync", "--format", "json"])
        .arg(project)
        .current_dir(project)
        .envs(env_vars)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = spawn_retrying_busy(&mut command)
        .with_context(|| format!("spawning {} check", binary.display()))?;
    let mut stdout = child.stdout.take().context("missing check stdout")?;
    let mut stderr = child.stderr.take().context("missing check stderr")?;
    let out_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        buf
    });
    let err_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stderr.read_to_end(&mut buf);
        buf
    });
    let status = wait_until(&mut child, Instant::now() + Duration::from_secs(180))?;
    let stdout_text = String::from_utf8(
        out_handle
            .join()
            .map_err(|_| anyhow!("stdout reader panicked"))?,
    )?;
    let stderr_text = String::from_utf8_lossy(
        &err_handle
            .join()
            .map_err(|_| anyhow!("stderr reader panicked"))?,
    )
    .into_owned();
    ensure!(
        status.code() == Some(1),
        "Expected diagnostic exit 1: {stderr_text}\n{stdout_text}"
    );

    let diagnostics: Vec<Value> = stdout_text
        .lines()
        .map(serde_json::from_str)
        .collect::<std::result::Result<_, _>>()?;
    ensure!(
        diagnostics.len() == 1,
        "Expected exactly one diagnostic: {diagnostics:?}"
    );
    let diagnostic = &diagnostics[0];
    let valid = diagnostic.get("code").and_then(Value::as_str) == Some("J08001")
        && diagnostic.get("severity").and_then(Value::as_str) == Some("error")
        && diagnostic
            .get("file")
            .and_then(Value::as_str)
            .is_some_and(|file| file.ends_with("src/main/java/example/App.java"))
        && diagnostic
            .get("range")
            .and_then(|r| r.get("start"))
            .and_then(|s| s.get("line"))
            .and_then(Value::as_u64)
            == Some(9);
    ensure!(valid, "{diagnostic}");
    Ok(())
}

pub(crate) fn check_mcp(
    binary: &Path,
    project: &Path,
    env_vars: &BTreeMap<String, OsString>,
) -> Result<()> {
    let requests = [
        ("server/discover", json!({})),
        ("tools/list", json!({})),
        (
            "tools/call",
            json!({
                "name": "vlie_eval",
                "arguments": {
                    "script": SCRIPT,
                    "no_sync": true,
                }
            }),
        ),
    ];
    let mut frames = Vec::with_capacity(requests.len());
    for (idx, (method, mut params)) in requests.into_iter().enumerate() {
        let request_id = (idx + 1) as i64;
        if let Some(obj) = params.as_object_mut() {
            obj.insert(
                "_meta".to_owned(),
                json!({
                    "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                    "io.modelcontextprotocol/clientCapabilities": {"roots": {}},
                }),
            );
        }
        frames.push((
            request_id,
            serde_json::to_string(&json!({
                "jsonrpc": "2.0",
                "id": request_id,
                "method": method,
                "params": params,
            }))?,
        ));
    }

    let mut command = Command::new(binary);
    command
        .arg("mcp")
        .current_dir(project)
        .envs(env_vars)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    let mut child = spawn_retrying_busy(&mut command)
        .with_context(|| format!("spawning {} mcp", binary.display()))?;

    let mut stdin = child.stdin.take().context("missing MCP stdin")?;
    let stdout = child.stdout.take().context("missing MCP stdout")?;
    let (tx, rx) = mpsc::channel::<Option<String>>();
    let reader = thread::spawn(move || {
        let reader = BufReader::new(stdout);
        for line in reader.lines() {
            match line {
                Ok(line) => {
                    if tx.send(Some(line)).is_err() {
                        return;
                    }
                }
                Err(_) => break,
            }
        }
        let _ = tx.send(None);
    });

    let mut replies = BTreeMap::new();
    let deadline = Instant::now() + Duration::from_secs(180);
    let outcome = (|| -> Result<()> {
        for (request_id, frame) in &frames {
            writeln!(stdin, "{frame}")?;
            stdin.flush()?;
            while !replies.contains_key(request_id) {
                let remaining = deadline
                    .checked_duration_since(Instant::now())
                    .ok_or_else(|| anyhow!("MCP timed out waiting for reply {request_id}"))?;
                let line = match rx.recv_timeout(remaining) {
                    Ok(Some(line)) => line,
                    Ok(None) | Err(RecvTimeoutError::Disconnected) => {
                        bail!("MCP closed stdout before replying")
                    }
                    Err(RecvTimeoutError::Timeout) => {
                        bail!("MCP timed out waiting for reply {request_id}")
                    }
                };
                let reply: Value = serde_json::from_str(&line)?;
                ensure!(
                    reply.get("jsonrpc").and_then(Value::as_str) == Some("2.0"),
                    "Invalid MCP frame: {reply}"
                );
                if let Some(id) = reply.get("id") {
                    let result = reply
                        .get("result")
                        .filter(|_| id.as_i64() == Some(*request_id))
                        .ok_or_else(|| anyhow!("MCP failed: {reply}"))?;
                    replies.insert(*request_id, result.clone());
                }
            }
        }
        drop(stdin);
        let status = wait_until(&mut child, Instant::now() + Duration::from_secs(10))?;
        ensure!(status.code() == Some(0), "MCP exited unsuccessfully");
        match rx.recv_timeout(Duration::from_secs(10)) {
            Ok(None) | Err(RecvTimeoutError::Disconnected) => {}
            Ok(Some(extra)) => bail!("Unexpected MCP output after final response: {extra}"),
            Err(RecvTimeoutError::Timeout) => {
                bail!("Timed out waiting for MCP stdout to close")
            }
        }
        Ok(())
    })();

    if child.try_wait()?.is_none() {
        let _ = child.kill();
    }
    let _ = child.wait();
    let _ = reader.join();
    outcome?;

    let tools_reply = replies.get(&2).context("missing tools/list reply")?;
    let tools = tools_reply
        .get("tools")
        .and_then(Value::as_array)
        .with_context(|| format!("missing tools array in {tools_reply}"))?;
    let mut tool_names = Vec::with_capacity(tools.len());
    for tool in tools {
        let name = tool
            .get("name")
            .and_then(Value::as_str)
            .with_context(|| format!("tool missing string name in {tools_reply}"))?;
        tool_names.push(name);
    }
    ensure!(tool_names == ["vlie_eval"], "{tools_reply}");

    let answer = replies.get(&3).context("missing tools/call reply")?;
    ensure!(
        answer.get("isError").and_then(Value::as_bool) == Some(false),
        "{answer}"
    );
    let content_text = answer
        .get("content")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .and_then(|item| item.get("text"))
        .and_then(Value::as_str)
        .context("missing MCP tool content text")?;
    let callers: Vec<String> = serde_json::from_str(content_text)?;
    ensure!(callers == ["example.App#caller"], "{answer}");
    Ok(())
}

fn run_scenario(assets: &Path, version: &str) -> Result<()> {
    let root = workspace_root()?;
    let self_exe = env::current_exe().context("locating current xtask executable")?;
    let orig_path = env::var_os("PATH").unwrap_or_default();
    run_scenario_with(
        assets,
        version,
        &root,
        &self_exe,
        &orig_path,
        check_project,
        check_mcp,
    )
}

pub(crate) fn run_scenario_with<FP, FM>(
    assets: &Path,
    version: &str,
    root: &Path,
    xtask_bin: &Path,
    orig_path: &std::ffi::OsStr,
    mut check_proj: FP,
    mut check_mcp_fn: FM,
) -> Result<()>
where
    FP: FnMut(&Path, &Path, &BTreeMap<String, OsString>) -> Result<()>,
    FM: FnMut(&Path, &Path, &BTreeMap<String, OsString>) -> Result<()>,
{
    let here = root.join("tools/acceptance");
    let scratch = tempfile::Builder::new()
        .prefix("vlie-acceptance-")
        .tempdir()
        .context("creating acceptance scratch directory")?;
    let home = scratch.path().join("home");
    fs::create_dir(&home)?;

    let bin_dir = home.join(".local/bin");
    let mut path_entries = vec![bin_dir.clone()];
    path_entries.extend(env::split_paths(orig_path));
    let isolated_path = env::join_paths(path_entries)?;

    let mut env_vars = BTreeMap::new();
    env_vars.insert("HOME".to_owned(), home.as_os_str().to_owned());
    env_vars.insert(
        "XDG_CONFIG_HOME".to_owned(),
        home.join(".config").into_os_string(),
    );
    env_vars.insert(
        "XDG_CACHE_HOME".to_owned(),
        home.join(".cache").into_os_string(),
    );
    env_vars.insert(
        "XDG_DATA_HOME".to_owned(),
        home.join(".local/share").into_os_string(),
    );
    env_vars.insert(
        "GRADLE_USER_HOME".to_owned(),
        home.join(".gradle").into_os_string(),
    );
    env_vars.insert("VLIE_E2E_FIXTURES".to_owned(), here.as_os_str().to_owned());
    // Maven's Java user.home can differ from HOME. Use one explicit repository
    // for the warm-up, CLI and both editors.
    let maven_repo_arg = format!(
        "-Dmaven.repo.local={}",
        home.join(".m2/repository").display()
    );
    env_vars.insert("MAVEN_ARGS".to_owned(), OsString::from(&maven_repo_arg));
    env_vars.insert("PATH".to_owned(), isolated_path);
    env_vars.insert(
        "VLIE_E2E_BINARY".to_owned(),
        bin_dir.join("vlie").into_os_string(),
    );

    let install_status = Command::new("sh")
        .arg(assets.join("install.sh"))
        .arg("--assets")
        .arg(assets)
        .args(["--version", version])
        .envs(&env_vars)
        .status()
        .context("running install.sh from assembled assets")?;
    ensure!(install_status.success(), "install.sh failed");

    let binary = bin_dir.join("vlie");
    let version_out = Command::new(&binary)
        .arg("version")
        .envs(&env_vars)
        .output()
        .context("running installed vlie version")?;
    ensure!(
        version_out.status.success(),
        "installed vlie version failed"
    );
    ensure!(
        String::from_utf8(version_out.stdout)?.trim() == format!("vlie {version}"),
        "Installed version does not match the candidate"
    );

    let prepare_status = Command::new(xtask_bin)
        .args(["editor-test", "prepare-e2e", "--model-project"])
        .arg(here.join("maven"))
        .current_dir(root)
        .envs(&env_vars)
        .status()
        .context("running Maven model cache warm-up")?;
    ensure!(prepare_status.success(), "editor-test prepare-e2e failed");

    env_vars.insert(
        "MAVEN_ARGS".to_owned(),
        OsString::from(format!("{maven_repo_arg} -o")),
    );

    for name in PROJECTS {
        let project = scratch.path().join(name);
        copy_dir_all(&here.join(name), &project)?;
        check_proj(&binary, &project, &env_vars)?;
        check_mcp_fn(&binary, &project, &env_vars)?;
    }

    let mut editor_env = env_vars.clone();
    editor_env.insert("PATH".to_owned(), orig_path.to_owned());
    ensure!(
        which::which_in("vlie", Some(orig_path), root).is_err(),
        "VS Code acceptance requires an isolated PATH without a fallback Vlie"
    );

    let arch = match env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => bail!("unsupported acceptance architecture: {other}"),
    };
    let vscode_status = Command::new("xvfb-run")
        .args(["-a", "node", "scripts/e2e.ts"])
        .arg(assets.join(format!("vlie-{version}-linux-{arch}.vsix")))
        .current_dir(root.join("editors/vscode"))
        .envs(&editor_env)
        .status()
        .context("running VS Code acceptance scenario")?;
    ensure!(vscode_status.success(), "VS Code acceptance failed");

    let neovim_status = Command::new(xtask_bin)
        .args(["editor-test", "neovim-e2e"])
        .current_dir(root)
        .envs(&env_vars)
        .status()
        .context("running Neovim acceptance scenario")?;
    ensure!(neovim_status.success(), "Neovim acceptance failed");

    Ok(())
}
