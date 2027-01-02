// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;
use std::path::{Path, PathBuf};
use vlie::hook::{edited_paths, edited_paths_in_workspace, prior_text, read_event, response};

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
    let event = serde_json::json!({"tool_name":"apply_patch", "tool_input":{"command":command}});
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
    let current = "new first new second";
    let event = serde_json::json!({"tool_info":{"edits":[
        {"old_string":"old first", "new_string":"new first"},
        {"old_string":"old second", "new_string":"new second"}
    ]}});
    assert_eq!(
        prior_text(&event, current.as_bytes()).as_deref(),
        Some("old first old second")
    );
    let ambiguous = serde_json::json!({"old_string":"old", "new_string":"new"});
    assert_eq!(prior_text(&ambiguous, current.as_bytes()), None);
}

#[test]
fn physical_path_aliases_collapse_and_escapes_are_excluded() {
    let root = Path::new("workspace");
    let cwd = root.join("src");
    let event = serde_json::json!({"paths":["A.java","./A.java","Alias.java","Outside.kt","Lost.kts","B.kt","data.java","notes.txt"]});
    let resolved = edited_paths_in_workspace(&event, &cwd, root, |path| {
        match path.file_name()?.to_str()? {
            "A.java" | "Alias.java" => Some(root.join("src/A.java")),
            "B.kt" => Some(root.join("src/B.kt")),
            "Outside.kt" => Some(PathBuf::from("workspace-other/Outside.kt")),
            "data.java" => Some(root.join("plain.txt")),
            "Lost.kts" => None,
            other => panic!("a non-source path passed resolution: {other}"),
        }
    });
    assert_eq!(resolved, [root.join("src/A.java"), root.join("src/B.kt")]);
}

#[test]
fn patch_operation_paths_accept_tool_case_and_aliases() {
    let patch = "*** Add File: New.java\n*** Update File: A.kt\n*** Move to: B.kt\n*** Delete File: C.kts\n*** Update File: notes.txt";
    for event in [
        serde_json::json!({"tool_name":"Apply_Patch","tool_input":{"command":patch}}),
        serde_json::json!({"toolName":"patch","tool_input":{"patchText":patch}}),
    ] {
        assert_eq!(
            edited_paths(&event),
            [
                PathBuf::from("A.kt"),
                PathBuf::from("B.kt"),
                PathBuf::from("C.kts"),
                PathBuf::from("New.java")
            ]
        );
    }
    let event = serde_json::json!({"tool_name":"read","tool_input":{"command":patch}});
    assert!(edited_paths(&event).is_empty());
}

#[test]
fn bounded_event_reader_accepts_exact_limit_and_rejects_bad_input() {
    let limit = 1024 * 1024;
    let mut bytes = br#"{"paths":["A.kt"]}"#.to_vec();
    bytes.resize(limit, b' ');
    assert_eq!(read_event(bytes.as_slice()).unwrap()["paths"][0], "A.kt");
    bytes.push(b' ');
    assert!(read_event(bytes.as_slice()).is_none());
    for malformed in [b"".as_slice(), b"{", b"{}{}", &[0xff]] {
        assert!(read_event(malformed).is_none());
    }
    struct Failed;
    impl std::io::Read for Failed {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("agent input interrupted"))
        }
    }
    assert!(read_event(Failed).is_none());
}

#[test]
fn prior_text_bounds_utf8_and_reverses_replacements_in_reverse_order() {
    let event = serde_json::json!({"tool_input":{"edits":[
        {"oldText":"original", "newText":"intermediate"},
        {"oldString":"intermediate", "newString":"latest"}
    ]}});
    assert_eq!(
        prior_text(&event, b"latest".as_slice()).as_deref(),
        Some("original")
    );
    assert!(prior_text(&event, b"latest latest".as_slice()).is_none());
    assert!(prior_text(&event, b"absent".as_slice()).is_none());
    assert!(prior_text(&event, &[0xff][..]).is_none());
    let event = serde_json::json!({"old_string":"old", "new_string":"new"});
    let limit = 8 * 1024 * 1024;
    let mut current = vec![b'x'; limit];
    current[..3].copy_from_slice(b"new");
    let prior = prior_text(&event, current.as_slice()).unwrap();
    assert_eq!(&prior.as_bytes()[..3], b"old");
    assert_eq!(prior.len(), limit);
    current.push(b'x');
    assert!(prior_text(&event, current.as_slice()).is_none());
    for invalid in [
        serde_json::json!({"old_string":"old","new_string":""}),
        serde_json::json!({"new_string":"new"}),
        serde_json::json!({"old_string":"old"}),
    ] {
        assert!(prior_text(&invalid, b"new".as_slice()).is_none());
    }
}

#[test]
fn no_reported_replacement_cannot_supply_a_prior_buffer() {
    let event = serde_json::json!({"tool_input":{"edits":[]}});
    assert!(prior_text(&event, b"unchanged".as_slice()).is_none());
}

#[test]
fn many_dependent_replacements_reverse_in_order_or_refuse_the_whole_buffer() {
    let edits: Vec<_> = (0..512)
        .map(|index| {
            serde_json::json!({
                "old_string": format!("step{index:04}"),
                "new_string": format!("step{:04}", index + 1),
            })
        })
        .collect();
    let event = serde_json::json!({"tool_input":{"edits":edits}});
    assert_eq!(
        prior_text(&event, b"before step0512 after".as_slice()).as_deref(),
        Some("before step0000 after")
    );
    assert!(prior_text(&event, b"step0256 before step0512 after".as_slice()).is_none());
}
