// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Bounded, silent agent hook client.

use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

fn edited_paths(event: &Value) -> Vec<PathBuf> {
    let tool = event["tool_name"]
        .as_str()
        .or_else(|| event["toolName"].as_str())
        .or_else(|| event["toolCall"]["name"].as_str())
        .or_else(|| event["postToolUse"]["toolName"].as_str());
    if let Some(tool) = tool
        && !matches!(
            tool.to_ascii_lowercase().as_str(),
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
    if matches!(event["tool_name"].as_str(), Some("apply_patch" | "patch"))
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
    paths.retain(|path| {
        matches!(
            path.extension().and_then(|ext| ext.to_str()),
            Some("java" | "kt" | "kts")
        )
    });
    paths.sort();
    paths.dedup();
    paths
}

// Reverse a reported replacement only when its new text occurs exactly once.
// Otherwise no prior buffer is inferred from that event.
fn prior_text(event: &Value, path: &Path) -> Option<String> {
    let input = if event["tool_input"].is_object() {
        &event["tool_input"]
    } else if event["tool_info"].is_object() {
        &event["tool_info"]
    } else {
        event
    };
    if !path.metadata().ok()?.is_file() {
        return None;
    }
    let mut text = String::new();
    std::fs::File::open(path)
        .ok()?
        .take(8 * 1024 * 1024 + 1)
        .read_to_string(&mut text)
        .ok()?;
    if text.len() > 8 * 1024 * 1024 {
        return None;
    }
    let replacements = input["edits"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_else(|| std::slice::from_ref(input));
    for edit in replacements.iter().rev() {
        let old = edit["old_string"]
            .as_str()
            .or_else(|| edit["oldText"].as_str())
            .or_else(|| edit["oldString"].as_str())?;
        let new = edit["new_string"]
            .as_str()
            .or_else(|| edit["newText"].as_str())
            .or_else(|| edit["newString"].as_str())?;
        if new.is_empty() || text.find(new).is_none() || text.find(new) != text.rfind(new) {
            return None;
        }
        text = text.replacen(new, old, 1);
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
    let paths: Vec<_> = edited_paths(&event)
        .into_iter()
        .filter_map(|path| {
            let path = cwd.join(path);
            let canonical = path
                .canonicalize()
                .ok()
                .or_else(|| Some(path.parent()?.canonicalize().ok()?.join(path.file_name()?)))?;
            canonical.starts_with(project).then_some(canonical)
        })
        .collect();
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
        && let Some(text) = prior_text(&event, &paths[0])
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

fn response(agent: Option<&str>, event: &Value, message: &str) -> String {
    use vlie::agent_setup::agents::{HookShape, find};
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

pub(crate) fn run(timeout_ms: u64, agent: Option<&str>) -> i32 {
    let start = Instant::now();
    let timeout = Duration::from_millis(timeout_ms);
    let (send, receive) = std::sync::mpsc::channel();
    // Input and filesystem preparation can block, even before a daemon call
    // exists. Wait for them only within the hook's deadline.
    let reader = std::thread::Builder::new().spawn(move || {
        let mut bytes = Vec::new();
        if std::io::stdin()
            .take(1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .is_ok()
            && bytes.len() <= 1024 * 1024
        {
            let prepared = serde_json::from_slice::<Value>(&bytes)
                .ok()
                .and_then(prepare);
            let _ = send.send(prepared);
        }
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
    vlie::handoff::console::withhold_streams();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_only_source_paths() {
        let event = serde_json::json!({
            "tool_input": {"file_path": "A.java"},
            "paths": ["B.kt", "A.java", "README.md"]
        });
        assert_eq!(
            edited_paths(&event),
            [PathBuf::from("A.java"), PathBuf::from("B.kt")]
        );
    }

    #[test]
    fn accepts_patch_and_native_event_paths_but_ignores_reads() {
        let command = concat!(
            "*** Begin Patch\n",
            "*** Update File: A.java\n",
            "*** Add File: B.kt\n",
            "*** End Patch"
        );
        let event =
            serde_json::json!({"tool_name":"apply_patch", "tool_input":{"command":command}});
        assert_eq!(
            edited_paths(&event),
            [PathBuf::from("A.java"), PathBuf::from("B.kt")]
        );
        let event = serde_json::json!({"toolName":"edit", "toolArgs":"{\"path\":\"C.kt\"}"});
        assert_eq!(edited_paths(&event), [PathBuf::from("C.kt")]);
        let event = serde_json::json!({"tool_name":"read", "tool_input":{"file_path":"A.java"}});
        assert!(edited_paths(&event).is_empty());
    }

    #[test]
    fn adapter_events_and_responses() {
        let cases = [
            (
                "cursor",
                serde_json::json!({"tool_name":"Edit", "tool_input":{"file_path":"A.java"}}),
                "additional_context",
            ),
            (
                "copilot",
                serde_json::json!({"toolName":"edit", "toolArgs":{"path":"A.java"}}),
                "additionalContext",
            ),
            (
                "cline",
                serde_json::json!({"postToolUse": {
                    "toolName": "write_to_file", "parameters": {"path": "A.java"}
                }}),
                "contextModification",
            ),
            (
                "antigravity",
                serde_json::json!({
                    "toolCall": {"name": "edit_file", "args": {"TargetFile": "A.java"}},
                    "result": "previous"
                }),
                "overwriteResult",
            ),
            (
                "windsurf",
                serde_json::json!({"tool_name":"edit", "tool_input":{"path":"A.java"}}),
                "hookSpecificOutput",
            ),
        ];
        for agent in ["claude-code", "codex", "continue", "kiro"] {
            let event =
                serde_json::json!({"tool_name": "Write", "tool_input": {"file_path": "A.java"}});
            assert_eq!(edited_paths(&event), [PathBuf::from("A.java")]);
            let value: Value =
                serde_json::from_str(&response(Some(agent), &event, "diagnostic")).unwrap();
            assert_eq!(
                value["hookSpecificOutput"]["additionalContext"],
                "diagnostic"
            );
        }
        for agent in ["pi", "opencode", "amp"] {
            let event = serde_json::json!({"tool_input": {"path": "A.java"}});
            assert_eq!(edited_paths(&event), [PathBuf::from("A.java")]);
            assert_eq!(response(Some(agent), &event, "diagnostic"), "diagnostic");
        }
        let event = serde_json::json!({"tool_info": {"file_path": "A.java"}});
        assert_eq!(edited_paths(&event), [PathBuf::from("A.java")]);
        for (agent, event, key) in cases {
            assert_eq!(edited_paths(&event), [PathBuf::from("A.java")]);
            let value: Value =
                serde_json::from_str(&response(Some(agent), &event, "diagnostic")).unwrap();
            assert!(value[key].to_string().contains("diagnostic"));
        }
    }

    #[test]
    fn prior_text_reverses_edits_and_rejects_ambiguous_replacements() {
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), "new first new second").unwrap();
        let event = serde_json::json!({"tool_info":{"edits":[
            {"old_string":"old first", "new_string":"new first"},
            {"old_string":"old second", "new_string":"new second"}
        ]}});
        assert_eq!(
            prior_text(&event, file.path()).as_deref(),
            Some("old first old second")
        );
        let ambiguous = serde_json::json!({"old_string":"old", "new_string":"new"});
        assert_eq!(prior_text(&ambiguous, file.path()), None);
    }
}
