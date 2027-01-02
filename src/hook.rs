// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Bounded, silent agent hook client.

use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

/// Maximum bytes read from an edited source to reconstruct its earlier text.
const MAX_PRIOR_BYTES: usize = 8 * 1024 * 1024;

/// Select edited Java and Kotlin source paths from an agent hook event.
pub fn edited_paths(event: &Value) -> Vec<PathBuf> {
    let tool = event["tool_name"]
        .as_str()
        .or_else(|| event["toolName"].as_str())
        .or_else(|| event["toolCall"]["name"].as_str())
        .or_else(|| event["postToolUse"]["toolName"].as_str())
        .map(str::to_ascii_lowercase);
    if let Some(tool) = tool.as_deref()
        && !matches!(
            tool,
            "edit"
                | "write"
                | "multiedit"
                | "multi_edit"
                | "apply_patch"
                | "patch"
                | "edit_file"
                | "write_file"
                | "write_to_file"
                | "replace_in_file"
                | "strreplace"
                | "str_replace"
                | "str_replace_editor"
                | "create"
                | "create_file"
                | "fs_write"
                | "replace_file_content"
                | "writefile"
                | "editfile"
        )
    {
        return Vec::new();
    }
    let mut paths = Vec::new();
    let copilot_args = event["toolArgs"]
        .as_str()
        .and_then(|args| serde_json::from_str::<Value>(args).ok());
    let copilot_args = copilot_args.as_ref().unwrap_or(&event["toolArgs"]);
    for input in [
        event,
        &event["tool_input"],
        &event["tool_info"],
        &event["toolCall"]["args"],
        &event["postToolUse"]["parameters"],
        &event["tool_input"]["parameters"],
        copilot_args,
    ] {
        for key in ["file_path", "path", "filePath", "TargetFile"] {
            if let Some(path) = input[key].as_str() {
                paths.push(PathBuf::from(path));
            }
        }
        if let Some(files) = input["paths"].as_array() {
            paths.extend(files.iter().filter_map(Value::as_str).map(PathBuf::from));
        }
    }
    if matches!(tool.as_deref(), Some("apply_patch" | "patch"))
        && let Some(patch) = event["tool_input"]["command"]
            .as_str()
            .or_else(|| event["tool_input"]["patchText"].as_str())
    {
        for line in patch.lines() {
            for prefix in [
                "*** Add File: ",
                "*** Update File: ",
                "*** Move to: ",
                "*** Delete File: ",
            ] {
                if let Some(path) = line.strip_prefix(prefix) {
                    paths.push(PathBuf::from(path));
                }
            }
        }
    }
    paths.retain(|path| source_path(path));
    paths.sort();
    paths.dedup();
    paths
}

fn source_path(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|ext| ext.to_str()),
        Some("java" | "kt" | "kts")
    )
}

/// Resolve each edited source path to its physical identity, retaining only
/// Java and Kotlin files under the workspace. The resolver can also identify
/// a deleted file by its canonical parent and original file name.
pub fn edited_paths_in_workspace(
    event: &Value,
    cwd: &Path,
    project: &Path,
    mut resolve: impl FnMut(&Path) -> Option<PathBuf>,
) -> Vec<PathBuf> {
    let mut paths: Vec<_> = edited_paths(event)
        .into_iter()
        .filter_map(|path| resolve(&cwd.join(path)))
        .filter(|path| path.starts_with(project) && source_path(path))
        .collect();
    paths.sort();
    paths.dedup();
    paths
}

/// Read one JSON hook event, refusing invalid input or more than one MiB.
pub fn read_event(input: impl Read) -> Option<Value> {
    const LIMIT: usize = 1024 * 1024;
    let mut bytes = Vec::new();
    input
        .take((LIMIT + 1) as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > LIMIT {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}

// Reverse a reported replacement only when its new text occurs exactly once.
// Otherwise no prior buffer is inferred from that event.
/// Recover pre-edit source text from unambiguous reported replacements.
pub fn prior_text(event: &Value, current: impl Read) -> Option<String> {
    let input = if event["tool_input"].is_object() {
        &event["tool_input"]
    } else if event["tool_info"].is_object() {
        &event["tool_info"]
    } else {
        event
    };
    let replacements = input["edits"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_else(|| std::slice::from_ref(input));
    if replacements.is_empty() {
        return None;
    }
    let mut text = String::new();
    current
        .take((MAX_PRIOR_BYTES + 1) as u64)
        .read_to_string(&mut text)
        .ok()?;
    if text.len() > MAX_PRIOR_BYTES {
        return None;
    }
    for edit in replacements.iter().rev() {
        let old = edit["old_string"]
            .as_str()
            .or_else(|| edit["oldText"].as_str())
            .or_else(|| edit["oldString"].as_str())?;
        let new = edit["new_string"]
            .as_str()
            .or_else(|| edit["newText"].as_str())
            .or_else(|| edit["newString"].as_str())?;
        if new.is_empty() {
            return None;
        }
        let start = text.find(new)?;
        if text.rfind(new) != Some(start) {
            return None;
        }
        text.replace_range(start..start + new.len(), old);
    }
    Some(text)
}

struct Prepared {
    event: Value,
    command: Command,
    output: std::fs::File,
    prior_files: Vec<tempfile::NamedTempFile>,
}

fn prepare(event: Value) -> Option<Prepared> {
    let cwd = event["cwd"]
        .as_str()
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok());
    let cwd = cwd?;
    let cwd = cwd.canonicalize().ok()?;
    let project = cwd
        .ancestors()
        .find(|dir| dir.join(".vlie/project.json").is_file())?;
    let paths = edited_paths_in_workspace(&event, &cwd, project, |path| {
        path.canonicalize()
            .ok()
            .or_else(|| Some(path.parent()?.canonicalize().ok()?.join(path.file_name()?)))
    });
    if paths.is_empty() {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    let output = tempfile::tempfile().ok()?;
    let writer = output.try_clone().ok()?;
    let mut command = Command::new(exe);
    command
        .args([
            "--quiet",
            "--format",
            "compact",
            "check",
            "--no-sync",
            "--disk",
            "--min-severity",
            "error",
            "--agent-hook",
            "--project",
        ])
        .arg(project)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(writer);
    command.current_dir(&cwd);
    let mut prior = Vec::new();
    if paths.len() == 1
        && matches!(
            paths[0].extension().and_then(|ext| ext.to_str()),
            Some("java" | "kt")
        )
        && paths[0].metadata().is_ok_and(|metadata| metadata.is_file())
        && let Ok(current) = std::fs::File::open(&paths[0])
        && let Some(text) = prior_text(&event, current)
        && let Ok(mut file) = tempfile::NamedTempFile::new()
        && let Some(path) = paths[0].to_str().filter(|path| !path.contains('='))
        && file.write_all(text.as_bytes()).is_ok()
    {
        command
            .arg("--overlay")
            .arg(format!("{path}={}", file.path().display()));
        prior.push(file);
    }
    command.arg("--").args(paths);
    Some(Prepared {
        event,
        command,
        output,
        prior_files: prior,
    })
}

/// Render a diagnostic message in the agent adapter's response shape.
pub fn response(agent: Option<&str>, event: &Value, message: &str) -> String {
    use vlie_agent_setup::agents::{HookShape, find};
    let shape = agent
        .and_then(find)
        .and_then(|adapter| adapter.hook)
        .map(|target| target.shape);
    let value = match shape {
        Some(HookShape::Grouped | HookShape::Kiro) => serde_json::json!({
            "hookSpecificOutput": {"hookEventName": "PostToolUse", "additionalContext": message}
        }),
        Some(HookShape::Copilot) => serde_json::json!({"additionalContext": message}),
        Some(HookShape::Antigravity) => {
            let previous = event["result"].as_str().unwrap_or_default();
            serde_json::json!({"overwriteResult": format!("{previous}\n{message}")})
        }
        Some(HookShape::ClineScript) => serde_json::json!({"contextModification": message}),
        Some(HookShape::Cursor) => serde_json::json!({"additional_context": message}),
        _ => return message.to_owned(),
    };
    value.to_string()
}

/// Run a bounded agent hook on this client's standard streams.
pub fn run(timeout_ms: u64, agent: Option<&str>) -> i32 {
    let start = Instant::now();
    let timeout = Duration::from_millis(timeout_ms);
    let (send, receive) = std::sync::mpsc::channel();
    // Input and filesystem preparation can block, even before a daemon call
    // exists. Wait for them only within the hook's deadline.
    let reader = std::thread::Builder::new().spawn(move || {
        let prepared = read_event(std::io::stdin()).and_then(prepare);
        let _ = send.send(prepared);
    });
    if reader.is_err() {
        return 0;
    }
    let Ok(Some(Prepared {
        event,
        mut command,
        mut output,
        prior_files: _prior_files,
    })) = receive.recv_timeout(timeout)
    else {
        return 0;
    };
    if start.elapsed() >= timeout {
        return 0;
    }
    // The check may start the daemon, which would hold the agent's pipes for as
    // long as it runs.
    #[cfg(windows)]
    crate::handoff::console::withhold_streams();
    let Ok(mut child) = command.spawn() else {
        return 0;
    };
    loop {
        if start.elapsed() >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            return 0;
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                if status.code() == Some(1) {
                    let mut bytes = Vec::new();
                    if output.rewind().is_ok()
                        && output.read_to_end(&mut bytes).is_ok()
                        && start.elapsed() < timeout
                        && !bytes.is_empty()
                    {
                        let message = String::from_utf8_lossy(&bytes);
                        let response = response(agent, &event, &message);
                        let _ = std::io::stdout().write_all(response.as_bytes());
                    }
                }
                return 0;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(5)),
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return 0;
            }
        }
    }
}
