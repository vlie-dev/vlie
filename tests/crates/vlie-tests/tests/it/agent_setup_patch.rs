// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Golden tests for the format-preserving agent configuration patcher (`REQ-6225`).

use std::path::Path;

use serde_json::json;
use vlie::agent_setup::patch::ApplyMode;
use vlie::agent_setup::patch::FilePatchResult;
use vlie::agent_setup::patch::Format;
use vlie::agent_setup::patch::PatchError;
use vlie::agent_setup::patch::PatchOp;
use vlie::agent_setup::patch::PatchResult;
use vlie::agent_setup::patch::apply_file;
use vlie::agent_setup::patch::backup_path;
use vlie::agent_setup::patch::read;
use vlie::agent_setup::patch::read_segments;
use vlie::agent_setup::patch::remove;
use vlie::agent_setup::patch::remove_segments;
use vlie::agent_setup::patch::upsert;
use vlie::agent_setup::patch::upsert_segments;

struct GoldenCase {
    format: Format,
    key_path: &'static str,
    before: &'static str,
    after: &'static str,
    file_name: &'static str,
}

const CASES: &[GoldenCase] = &[
    GoldenCase {
        format: Format::Json,
        key_path: "mcpServers.vlie",
        before: include_str!("../../../../fixtures/agent_setup_patch/json.before.json"),
        after: include_str!("../../../../fixtures/agent_setup_patch/json.after.json"),
        file_name: "mcp.json",
    },
    GoldenCase {
        format: Format::Json,
        key_path: "mcpServers.vlie",
        before: include_str!("../../../../fixtures/agent_setup_patch/compact.before.json"),
        after: include_str!("../../../../fixtures/agent_setup_patch/compact.after.json"),
        file_name: "compact.json",
    },
    GoldenCase {
        format: Format::Jsonc,
        key_path: "context_servers.vlie",
        before: include_str!("../../../../fixtures/agent_setup_patch/jsonc.before.jsonc"),
        after: include_str!("../../../../fixtures/agent_setup_patch/jsonc.after.jsonc"),
        file_name: "settings.jsonc",
    },
    GoldenCase {
        format: Format::Jsonc,
        key_path: "context_servers.vlie",
        before: include_str!("../../../../fixtures/agent_setup_patch/compact.before.jsonc"),
        after: include_str!("../../../../fixtures/agent_setup_patch/compact.after.jsonc"),
        file_name: "compact.jsonc",
    },
    GoldenCase {
        format: Format::Toml,
        key_path: "mcp_servers.vlie",
        before: include_str!("../../../../fixtures/agent_setup_patch/toml.before.toml"),
        after: include_str!("../../../../fixtures/agent_setup_patch/toml.after.toml"),
        file_name: "config.toml",
    },
    GoldenCase {
        format: Format::Yaml,
        key_path: "extensions.vlie",
        before: include_str!("../../../../fixtures/agent_setup_patch/yaml.before.yaml"),
        after: include_str!("../../../../fixtures/agent_setup_patch/yaml.after.yaml"),
        file_name: "config.yaml",
    },
];

#[test]
fn golden_patch_upsert_idempotency_and_remove_roundtrip_for_every_format() {
    let entry = json!({
        "command": "vlie",
        "args": ["mcp"]
    });

    for case in CASES {
        assert_eq!(
            Format::from_path(Path::new(case.file_name)),
            Some(case.format),
            "case: {}",
            case.file_name
        );

        let first: PatchResult = upsert(case.format, case.before, case.key_path, &entry).unwrap();
        assert!(first.changed, "case: {}", case.file_name);
        assert!(
            first.diff.starts_with(&format!(
                "--- {}\n+++ {}\n@@ ",
                case.key_path, case.key_path
            )),
            "diff header mismatch for {}: {}",
            case.file_name,
            first.diff
        );
        assert_eq!(
            first.content, case.after,
            "golden mismatch for {}",
            case.file_name
        );
        assert_eq!(
            read(case.format, &first.content, case.key_path).unwrap(),
            Some(entry.clone()),
            "case: {}",
            case.file_name
        );

        // Running the same upsert twice yields a zero diff.
        let second = upsert(case.format, &first.content, case.key_path, &entry).unwrap();
        assert!(!second.changed, "case: {}", case.file_name);
        assert!(second.diff.is_empty(), "case: {}", case.file_name);
        assert_eq!(second.content, first.content, "case: {}", case.file_name);

        // Upsert followed by remove restores the original bytes verbatim.
        let removed = remove(case.format, &first.content, case.key_path).unwrap();
        assert!(removed.changed, "case: {}", case.file_name);
        assert_eq!(
            removed.content, case.before,
            "round-trip mismatch for {}",
            case.file_name
        );
    }
}

#[test]
fn golden_apply_file_creates_bak_once_and_restores_original_on_remove() {
    let entry = json!({
        "command": "vlie",
        "args": ["mcp"]
    });
    let dir = tempfile::tempdir().unwrap();

    for case in CASES {
        let path = dir.path().join(case.file_name);
        std::fs::write(&path, case.before).unwrap();

        let dry: FilePatchResult = apply_file(
            &path,
            case.format,
            PatchOp::Upsert {
                key_path: case.key_path,
                entry: &entry,
            },
            ApplyMode::DryRun,
        )
        .unwrap();
        assert!(dry.changed, "case: {}", case.file_name);
        let label = path.to_string_lossy();
        assert!(
            dry.diff
                .starts_with(&format!("--- {label}\n+++ {label}\n@@ ")),
            "file diff header mismatch for {}: {}",
            case.file_name,
            dry.diff
        );
        assert!(dry.backup_created.is_none(), "case: {}", case.file_name);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            case.before,
            "dry-run must not write {}",
            case.file_name
        );

        let applied = apply_file(
            &path,
            case.format,
            PatchOp::Upsert {
                key_path: case.key_path,
                entry: &entry,
            },
            ApplyMode::Write,
        )
        .unwrap();
        assert!(applied.changed, "case: {}", case.file_name);
        assert_eq!(
            applied.backup_created,
            Some(backup_path(&path)),
            "case: {}",
            case.file_name
        );
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            case.after,
            "case: {}",
            case.file_name
        );
        assert_eq!(
            std::fs::read_to_string(backup_path(&path)).unwrap(),
            case.before,
            "case: {}",
            case.file_name
        );

        let removed = apply_file(
            &path,
            case.format,
            PatchOp::Remove {
                key_path: case.key_path,
            },
            ApplyMode::Write,
        )
        .unwrap();
        assert!(removed.changed, "case: {}", case.file_name);
        assert!(removed.backup_created.is_none(), "case: {}", case.file_name);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            case.before,
            "case: {}",
            case.file_name
        );
        assert_eq!(
            std::fs::read_to_string(backup_path(&path)).unwrap(),
            case.before,
            "case: {}",
            case.file_name
        );
    }
}

#[test]
fn missing_parent_and_missing_file_behavior_across_all_four_formats() {
    let entry = json!({
        "command": "vlie",
        "args": ["mcp"]
    });
    let dir = tempfile::tempdir().unwrap();

    let formats = [
        (Format::Json, "new.json", "mcpServers", "mcpServers.vlie"),
        (
            Format::Jsonc,
            "new.jsonc",
            "context_servers",
            "context_servers.vlie",
        ),
        (Format::Toml, "new.toml", "mcp_servers", "mcp_servers.vlie"),
        (Format::Yaml, "new.yaml", "extensions", "extensions.vlie"),
    ];

    for (format, name, parent, key_path) in formats {
        let path = dir.path().join("nested").join(name);

        // Removing from a missing file is a no-op and creates no file or .bak.
        let no_op = apply_file(
            &path,
            format,
            PatchOp::Remove { key_path },
            ApplyMode::Write,
        )
        .unwrap();
        assert!(!no_op.changed, "format: {format}");
        assert!(no_op.diff.is_empty(), "format: {format}");
        assert!(no_op.backup_created.is_none(), "format: {format}");
        assert!(!path.exists(), "format: {format}");

        // Upserting into a missing file creates it without a .bak copy.
        let created = apply_file(
            &path,
            format,
            PatchOp::Upsert {
                key_path,
                entry: &entry,
            },
            ApplyMode::Write,
        )
        .unwrap();
        assert!(created.changed, "format: {format}");
        assert!(created.backup_created.is_none(), "format: {format}");
        assert!(!backup_path(&path).exists(), "format: {format}");
        let content = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            read(format, &content, key_path).unwrap(),
            Some(entry.clone()),
            "format: {format}"
        );

        // Removing the leaf entry leaves the created empty parent intact in
        // JSON, JSONC, and YAML, and omits implicit empty parent headers in TOML.
        let removed = remove(format, &content, key_path).unwrap();
        assert!(removed.changed, "format: {format}");
        assert_eq!(
            read(format, &removed.content, key_path).unwrap(),
            None,
            "format: {format}"
        );
        if format == Format::Toml {
            assert_eq!(removed.content, "", "format: {format}");
        } else {
            assert_eq!(
                read(format, &removed.content, parent).unwrap(),
                Some(json!({})),
                "format: {format}"
            );
        }
    }
}

#[test]
fn literal_dot_segments_do_not_collide_with_nested_keys_across_all_formats() {
    let nested_entry = json!({
        "command": "nested-cmd",
        "args": ["run"]
    });
    let literal_entry = json!({
        "command": "vlie",
        "args": ["mcp"]
    });

    let docs = [
        (
            Format::Json,
            "{\n  \"amp\": {\n    \"mcpServers\": {\n      \"vlie\": {\n        \"command\": \"nested-cmd\",\n        \"args\": [\"run\"]\n      }\n    }\n  }\n}\n",
        ),
        (
            Format::Jsonc,
            "// comment kept\n{\n  \"amp\": {\n    \"mcpServers\": {\n      \"vlie\": {\n        \"command\": \"nested-cmd\",\n        \"args\": [\"run\"]\n      }\n    }\n  }\n}\n",
        ),
        (
            Format::Toml,
            "# comment kept\n[amp.mcpServers.vlie]\ncommand = \"nested-cmd\"\nargs = [\"run\"]\n",
        ),
        (
            Format::Yaml,
            "# comment kept\namp:\n  mcpServers:\n    vlie:\n      command: nested-cmd\n      args:\n        - run\n",
        ),
    ];

    for (format, doc) in docs {
        // Dotted `read` sees nested `amp.mcpServers.vlie`, while literal-segment
        // `read_segments` for `["amp.mcpServers", "vlie"]` sees `None`.
        assert_eq!(
            read(format, doc, "amp.mcpServers.vlie").unwrap(),
            Some(nested_entry.clone()),
            "format: {format}"
        );
        assert_eq!(
            read_segments(format, doc, &["amp.mcpServers", "vlie"]).unwrap(),
            None,
            "format: {format}"
        );

        // Upserting literal-dot segment keeps nested `amp.mcpServers.vlie` intact.
        let patched =
            upsert_segments(format, doc, &["amp.mcpServers", "vlie"], &literal_entry).unwrap();
        assert!(patched.changed, "format: {format}");
        assert_eq!(
            read_segments(format, &patched.content, &["amp.mcpServers", "vlie"]).unwrap(),
            Some(literal_entry.clone()),
            "format: {format}"
        );
        assert_eq!(
            read(format, &patched.content, "amp.mcpServers.vlie").unwrap(),
            Some(nested_entry.clone()),
            "nested key must remain untouched for {format}"
        );

        // Second upsert is a zero-diff no-op.
        let second = upsert_segments(
            format,
            &patched.content,
            &["amp.mcpServers", "vlie"],
            &literal_entry,
        )
        .unwrap();
        assert!(!second.changed, "format: {format}");
        assert!(second.diff.is_empty(), "format: {format}");

        // Removing the literal-dot segment leaves nested `amp.mcpServers.vlie` intact.
        let removed =
            remove_segments(format, &patched.content, &["amp.mcpServers", "vlie"]).unwrap();
        assert!(removed.changed, "format: {format}");
        assert_eq!(
            read_segments(format, &removed.content, &["amp.mcpServers", "vlie"]).unwrap(),
            None,
            "format: {format}"
        );
        assert_eq!(
            read(format, &removed.content, "amp.mcpServers.vlie").unwrap(),
            Some(nested_entry.clone()),
            "nested key must survive literal-dot remove for {format}"
        );
    }
}

#[test]
fn segment_apis_reject_empty_slices_and_empty_segments_across_all_formats() {
    let entry = json!({ "command": "vlie", "args": ["mcp"] });
    let invalid_paths: &[&[&str]] = &[&[], &[""], &["mcpServers", ""], &["", "vlie"]];
    let formats = [Format::Json, Format::Jsonc, Format::Toml, Format::Yaml];

    for format in formats {
        for &segments in invalid_paths {
            assert!(
                matches!(
                    read_segments(format, "", segments),
                    Err(PatchError::InvalidKeyPath { .. })
                ),
                "read_segments({format}, {segments:?})"
            );
            assert!(
                matches!(
                    upsert_segments(format, "", segments, &entry),
                    Err(PatchError::InvalidKeyPath { .. })
                ),
                "upsert_segments({format}, {segments:?})"
            );
            assert!(
                matches!(
                    remove_segments(format, "", segments),
                    Err(PatchError::InvalidKeyPath { .. })
                ),
                "remove_segments({format}, {segments:?})"
            );
        }
    }
}
