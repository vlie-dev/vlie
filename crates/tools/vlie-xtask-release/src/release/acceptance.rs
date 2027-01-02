// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Run the release acceptance scenario on the assembled Linux assets.

use std::collections::BTreeMap;
use std::env;
use std::ffi::OsString;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use clap::Args;
use serde_json::{Value, json};

use vlie_xtask_core::filesystem::copy_tree;
use vlie_xtask_core::workspace::workspace_root;

use super::commands::{Commands, SystemCommands};
use super::{canonical_path, private_directory, wait_until};
use vlie_xtask_core::process::receive_until;

const PROJECTS: &[&str] = &["maven", "gradle"];
const SCRIPT: &str =
    "[c.declaration.target for c in workspace.find('example.answer').items[0].callers().items]";

/// Arguments for `cargo xtask release-acceptance`.
#[derive(Args)]
pub struct AcceptanceArgs {
    /// Directory holding the assembled release assets.
    assets: PathBuf,
    /// Release version without leading `v`.
    version: String,
}

/// Runs the release acceptance scenario against assembled Linux assets.
pub fn run(args: &AcceptanceArgs) -> Result<()> {
    for name in [
        "VLIE_DAEMON_ADDRESS",
        "VLIE_DAEMON_ADDR",
        "VLIE_DAEMON_ENABLED",
        "VLIE_NO_DAEMON",
    ] {
        ensure!(
            env::var_os(name).is_none(),
            "unset {name}: the scenario runs the candidate's own daemon"
        );
    }
    let assets = canonical_path(&args.assets)?;
    run_scenario(&assets, &args.version)
}

/// A candidate client, its copied project and the isolated environment.
pub struct CandidateProject<'a> {
    /// Installed client executable.
    pub binary: &'a Path,
    /// Project to synchronize and check.
    pub project: &'a Path,
    /// Environment for the candidate's isolated home and daemon.
    pub environment: &'a BTreeMap<String, OsString>,
}

fn check_project(
    binary: &Path,
    project: &Path,
    environment: &BTreeMap<String, OsString>,
) -> Result<()> {
    check_project_with(
        &CandidateProject {
            binary,
            project,
            environment,
        },
        &mut SystemCommands,
        Path::is_file,
    )
}

/// Grants trust, synchronizes the project, and checks its exact diagnostic
/// against the recorded acceptance contract.
///
/// # Errors
///
/// A command fails, sync writes no model, or a diagnostic does not match.
pub fn check_project_with(
    candidate: &CandidateProject<'_>,
    io: &mut impl Commands,
    is_file: impl Fn(&Path) -> bool,
) -> Result<()> {
    let CandidateProject {
        binary,
        project,
        environment,
    } = *candidate;
    for args in [
        &["trust", "--grant"][..],
        &["sync", "--capture", "off", "--project-dir"],
    ] {
        let mut command = Command::new(binary);
        command
            .args(args)
            .arg(project)
            .current_dir(project)
            .envs(environment);
        let status = io
            .status(&mut command, Some(Duration::from_secs(300)))
            .with_context(|| format!("spawning {} {:?}", binary.display(), args))?;
        ensure!(
            status.success(),
            "{} {:?} failed with {status}",
            binary.display(),
            args
        );
    }
    ensure!(
        is_file(&project.join(".vlie/project.json")),
        "Sync did not produce the project model"
    );
    let mut command = Command::new(binary);
    command
        .args(["check", "--no-sync", "--format", "json"])
        .arg(project)
        .current_dir(project)
        .envs(environment);
    let output = io
        .output(&mut command, Some(Duration::from_secs(180)))
        .with_context(|| format!("spawning {} check", binary.display()))?;
    let stdout_text = String::from_utf8(output.stdout)?;
    let stderr_text = String::from_utf8_lossy(&output.stderr);
    ensure!(
        output.status.code() == Some(1),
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

/// Effects of an acceptance MCP conversation. Frames are newline-delimited
/// JSON objects, and completion requires both successful exit and EOF.
pub trait McpConnection {
    /// Sends one complete request frame.
    ///
    /// # Errors
    ///
    /// The frame cannot be delivered.
    fn send(&mut self, frame: &str) -> Result<()>;

    /// Receives the next frame before the shared request deadline.
    ///
    /// # Errors
    ///
    /// The stream cannot be read, closes, or reaches its deadline.
    fn receive(&mut self, request_id: i64) -> Result<String>;

    /// Closes input and requires a successful exit with no extra output.
    ///
    /// # Errors
    ///
    /// The server fails to finish cleanly.
    fn finish(&mut self) -> Result<()>;
}

struct McpProcess<'a> {
    child: &'a mut Child,
    stdin: Option<ChildStdin>,
    rx: Receiver<std::io::Result<String>>,
    deadline: Instant,
}

impl McpConnection for McpProcess<'_> {
    fn send(&mut self, frame: &str) -> Result<()> {
        let stdin = self.stdin.as_mut().context("MCP stdin closed")?;
        writeln!(stdin, "{frame}")?;
        stdin.flush()?;
        Ok(())
    }

    fn receive(&mut self, request_id: i64) -> Result<String> {
        match receive_until(&self.rx, self.deadline) {
            Ok(line) => Ok(line?),
            Err(RecvTimeoutError::Disconnected) => bail!("MCP closed stdout before replying"),
            Err(RecvTimeoutError::Timeout) => bail!("MCP timed out waiting for reply {request_id}"),
        }
    }

    fn finish(&mut self) -> Result<()> {
        drop(self.stdin.take());
        let deadline = Instant::now() + Duration::from_secs(10);
        let status = wait_until(self.child, deadline)?;
        ensure!(status.code() == Some(0), "MCP exited unsuccessfully");
        match receive_until(&self.rx, deadline) {
            Err(RecvTimeoutError::Disconnected) => Ok(()),
            Ok(extra) => bail!("Unexpected MCP output after final response: {}", extra?),
            Err(RecvTimeoutError::Timeout) => bail!("Timed out waiting for MCP stdout to close"),
        }
    }
}

fn check_mcp(binary: &Path, project: &Path, env_vars: &BTreeMap<String, OsString>) -> Result<()> {
    let mut child = Command::new(binary)
        .arg("mcp")
        .current_dir(project)
        .envs(env_vars)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .with_context(|| format!("spawning {} mcp", binary.display()))?;
    let stdin = child.stdin.take().context("missing MCP stdin")?;
    let stdout = child.stdout.take().context("missing MCP stdout")?;
    let (tx, rx) = mpsc::channel();
    // Do not join the reader on a failed or timed-out process: another
    // process can keep the inherited stdout pipe open.
    thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            if tx.send(line).is_err() {
                return;
            }
        }
    });
    let outcome = check_mcp_with(&mut McpProcess {
        child: &mut child,
        stdin: Some(stdin),
        rx,
        deadline: Instant::now() + Duration::from_secs(180),
    });
    if child.try_wait()?.is_none() {
        let _ = child.kill();
    }
    let _ = child.wait();
    outcome
}

/// Checks the MCP discovery, tool list, caller lookup and clean shutdown.
///
/// # Errors
///
/// An operation fails, the response does not match its request, or the
/// server reports the wrong tool or caller.
pub fn check_mcp_with(io: &mut impl McpConnection) -> Result<()> {
    let requests = [
        (1, "server/discover", serde_json::Map::new()),
        (2, "tools/list", serde_json::Map::new()),
        (
            3,
            "tools/call",
            serde_json::Map::from_iter([
                ("name".to_owned(), json!("vlie_eval")),
                (
                    "arguments".to_owned(),
                    json!({"script": SCRIPT, "no_sync":true}),
                ),
            ]),
        ),
    ];
    let mut replies = BTreeMap::new();
    for (request_id, method, mut params) in requests {
        params.insert(
            "_meta".to_owned(),
            json!({
                "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                "io.modelcontextprotocol/clientCapabilities": {"roots": {}},
            }),
        );
        let frame = serde_json::to_string(&json!({
            "jsonrpc": "2.0", "id": request_id, "method": method, "params": params,
        }))?;
        io.send(&frame)?;
        loop {
            let reply: Value = serde_json::from_str(&io.receive(request_id)?)?;
            ensure!(reply["jsonrpc"] == "2.0", "Invalid MCP frame: {reply}");
            if let Some(id) = reply.get("id") {
                let result = reply
                    .get("result")
                    .filter(|_| id.as_i64() == Some(request_id) && reply.get("error").is_none())
                    .with_context(|| format!("MCP failed: {reply}"))?;
                replies.insert(request_id, result.clone());
                break;
            }
        }
    }
    io.finish()?;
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

/// The private directories of one release acceptance run. They are removed
/// when the run finishes, including on an error.
pub struct ScenarioWorkspace {
    daemon: tempfile::TempDir,
    scratch: tempfile::TempDir,
}

impl ScenarioWorkspace {
    /// Allocates a private acceptance directory and daemon directory.
    ///
    /// # Errors
    ///
    /// A private directory or the isolated home cannot be created.
    pub fn create() -> Result<Self> {
        let scratch = private_directory("vlie-acceptance-")
            .tempdir()
            .context("creating acceptance scratch directory")?;
        fs::create_dir(scratch.path().join("home"))?;
        let daemon = private_directory("daemon-")
            .tempdir_in(scratch.path())
            .context("creating the daemon directory")?;
        Ok(Self { scratch, daemon })
    }

    /// The scratch directory with the copied projects and home.
    pub fn scratch(&self) -> &Path {
        self.scratch.path()
    }

    /// The candidate's daemon directory.
    pub fn daemon(&self) -> &Path {
        self.daemon.path()
    }
}

/// Parameters describing the candidate and the isolated workspace.
pub struct Scenario<'a> {
    /// Assembled distribution.
    pub assets: &'a Path,
    /// Expected release version.
    pub version: &'a str,
    /// Repository containing the acceptance fixtures.
    pub root: &'a Path,
    /// Already built xtask executable used by the editor jobs.
    pub xtask: &'a Path,
    /// Original path of the caller, without a fallback Vlie.
    pub original_path: &'a std::ffi::OsStr,
    /// Scratch directory containing the isolated home and project copies.
    pub scratch: &'a Path,
    /// Private daemon directory.
    pub daemon: &'a Path,
    /// Host Rust architecture.
    pub architecture: &'a str,
}

/// The outside-system operations needed by the acceptance workflow.
pub trait ScenarioIo: Commands {
    /// Copies a fixture to its scratch project.
    ///
    /// # Errors
    ///
    /// Copying the project fails.
    fn copy_project(&mut self, from: &Path, to: &Path) -> Result<()>;

    /// Runs CLI acceptance on a copied project.
    ///
    /// # Errors
    ///
    /// The candidate fails its CLI checks.
    fn check_project(&mut self, candidate: CandidateProject<'_>) -> Result<()>;

    /// Runs MCP acceptance on the same project.
    ///
    /// # Errors
    ///
    /// The candidate fails its MCP checks.
    fn check_mcp(&mut self, candidate: CandidateProject<'_>) -> Result<()>;

    /// Whether the original path would run a preexisting Vlie.
    fn fallback_vlie(&self, root: &Path, path: &std::ffi::OsStr) -> bool;
}

struct SystemScenario {
    commands: SystemCommands,
}

impl Commands for SystemScenario {
    fn status(
        &mut self,
        command: &mut Command,
        timeout: Option<Duration>,
    ) -> Result<std::process::ExitStatus> {
        self.commands.status(command, timeout)
    }

    fn output(
        &mut self,
        command: &mut Command,
        timeout: Option<Duration>,
    ) -> Result<std::process::Output> {
        self.commands.output(command, timeout)
    }
}

impl ScenarioIo for SystemScenario {
    fn copy_project(&mut self, from: &Path, to: &Path) -> Result<()> {
        copy_tree(from, to)
    }

    fn check_project(&mut self, candidate: CandidateProject<'_>) -> Result<()> {
        check_project(candidate.binary, candidate.project, candidate.environment)
    }

    fn check_mcp(&mut self, candidate: CandidateProject<'_>) -> Result<()> {
        check_mcp(candidate.binary, candidate.project, candidate.environment)
    }

    fn fallback_vlie(&self, root: &Path, path: &std::ffi::OsStr) -> bool {
        which::which_in("vlie", Some(path), root).is_ok()
    }
}

fn run_scenario(assets: &Path, version: &str) -> Result<()> {
    let root = workspace_root()?;
    let xtask = env::current_exe().context("locating current xtask executable")?;
    let orig_path = env::var_os("PATH").unwrap_or_default();
    let workspace = ScenarioWorkspace::create()?;
    run_scenario_with(
        &Scenario {
            assets,
            version,
            root: &root,
            xtask: &xtask,
            original_path: &orig_path,
            scratch: workspace.scratch(),
            daemon: workspace.daemon(),
            architecture: env::consts::ARCH,
        },
        &mut SystemScenario {
            commands: SystemCommands,
        },
    )
}

fn scenario_environment(
    home: &Path,
    daemon: &Path,
    here: &Path,
    original_path: &std::ffi::OsStr,
) -> Result<(BTreeMap<String, OsString>, String)> {
    let bin_dir = home.join(".local/bin");
    let mut path_entries = vec![bin_dir.clone()];
    path_entries.extend(env::split_paths(original_path));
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
    // The candidate's daemon keeps apart from the user's and leaves with its
    // last client, so none outlives the home it serves.
    env_vars.insert("VLIE_DAEMON_DIR".to_owned(), daemon.as_os_str().to_owned());
    env_vars.insert("VLIE_DAEMON_IDLE_TIMEOUT_SECS".to_owned(), "0".into());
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

    Ok((env_vars, maven_repo_arg))
}

/// Runs installation, Maven warm-up, each copied project's CLI and MCP checks,
/// and both editor acceptance jobs under the isolated environment.
///
/// # Errors
///
/// An invocation, isolation check, project copy, or acceptance check fails.
pub fn run_scenario_with(scenario: &Scenario<'_>, io: &mut impl ScenarioIo) -> Result<()> {
    let Scenario {
        assets,
        version,
        root,
        xtask,
        original_path,
        scratch,
        daemon,
        architecture,
    } = *scenario;
    let arch = match architecture {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => bail!("unsupported acceptance architecture: {other}"),
    };
    let here = root.join("tools/acceptance");
    let home = scratch.join("home");
    let bin_dir = home.join(".local/bin");
    let (mut env_vars, maven_repo_arg) = scenario_environment(&home, daemon, &here, original_path)?;

    let mut install = Command::new("sh");
    install
        .arg(assets.join("install.sh"))
        .arg("--assets")
        .arg(assets)
        .args(["--version", version])
        .envs(&env_vars);
    let install_status = io
        .status(&mut install, None)
        .context("running install.sh from assembled assets")?;
    ensure!(install_status.success(), "install.sh failed");

    let binary = bin_dir.join("vlie");
    let version_out = io
        .output(Command::new(&binary).arg("version").envs(&env_vars), None)
        .context("running installed vlie version")?;
    ensure!(
        version_out.status.success(),
        "installed vlie version failed"
    );
    ensure!(
        String::from_utf8(version_out.stdout)?.trim() == format!("vlie {version}"),
        "Installed version does not match the candidate"
    );

    let prepare_status = io
        .status(
            Command::new(xtask)
                .args(["editor-test", "prepare-e2e", "--model-project"])
                .arg(here.join("maven"))
                .current_dir(root)
                .envs(&env_vars),
            None,
        )
        .context("running Maven model cache warm-up")?;
    ensure!(prepare_status.success(), "editor-test prepare-e2e failed");

    env_vars.insert(
        "MAVEN_ARGS".to_owned(),
        OsString::from(format!("{maven_repo_arg} -o")),
    );

    for name in PROJECTS {
        let project = scratch.join(name);
        io.copy_project(&here.join(name), &project)?;
        let candidate = || CandidateProject {
            binary: &binary,
            project: &project,
            environment: &env_vars,
        };
        io.check_project(candidate())?;
        io.check_mcp(candidate())?;
    }

    let mut editor_env = env_vars.clone();
    editor_env.insert("PATH".to_owned(), original_path.to_owned());
    ensure!(
        !io.fallback_vlie(root, original_path),
        "VS Code acceptance requires an isolated PATH without a fallback Vlie"
    );

    let vscode_status = io
        .status(
            Command::new("xvfb-run")
                .args(["-a", "-s", "-screen 0 1280x1024x24"])
                .args(["node", "scripts/e2e.ts"])
                .arg(assets.join(format!("vlie-{version}-linux-{arch}.vsix")))
                .current_dir(root.join("editors/vscode"))
                .envs(&editor_env),
            None,
        )
        .context("running VS Code acceptance scenario")?;
    ensure!(vscode_status.success(), "VS Code acceptance failed");

    let neovim_status = io
        .status(
            Command::new(xtask)
                .args(["editor-test", "neovim-e2e"])
                .current_dir(root)
                .envs(&env_vars),
            None,
        )
        .context("running Neovim acceptance scenario")?;
    ensure!(neovim_status.success(), "Neovim acceptance failed");

    Ok(())
}
