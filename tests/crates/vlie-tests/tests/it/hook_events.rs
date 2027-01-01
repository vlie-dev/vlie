// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;
use serde_json::Value;
use vlie::hook::{edited_paths, prior_text, response};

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
