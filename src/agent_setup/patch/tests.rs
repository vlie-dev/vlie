// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;

use super::*;

fn sample_entry() -> Value {
    json!({
        "command": "vlie",
        "args": ["mcp"]
    })
}

#[test]
fn unified_diff_emits_headers_hunks_three_context_lines_and_empty_when_equal() {
    assert_eq!(unified_diff("config.toml", "a\nb\n", "a\nb\n"), "");

    let before = "l1\nl2\nl3\nl4\nold\nl6\nl7\nl8\nl9\n";
    let after = "l1\nl2\nl3\nl4\nnew\nl6\nl7\nl8\nl9\n";
    let diff = unified_diff("path/to/config.toml", before, after);
    let expected = "\
--- path/to/config.toml
+++ path/to/config.toml
@@ -2,7 +2,7 @@
 l2
 l3
 l4
-old
+new
 l6
 l7
 l8
";
    assert_eq!(diff, expected);
}

#[test]
fn json_and_jsonc_enforce_trailing_commas_comments_and_duplicate_keys() {
    let entry = sample_entry();

    let with_comment = "// comment\n{}\n";
    assert!(matches!(
        read(Format::Json, with_comment, "mcpServers.vlie"),
        Err(PatchError::Parse {
            format: Format::Json,
            ..
        })
    ));
    assert_eq!(
        read(Format::Jsonc, with_comment, "mcpServers.vlie").unwrap(),
        None
    );

    let with_trailing_comma =
        "{\n  \"mcpServers\": {\n    \"other\": { \"command\": \"npx\", },\n  },\n}\n";
    assert!(matches!(
        read(Format::Json, with_trailing_comma, "mcpServers.vlie"),
        Err(PatchError::Parse {
            format: Format::Json,
            ..
        })
    ));
    let up = upsert(
        Format::Jsonc,
        with_trailing_comma,
        "mcpServers.vlie",
        &entry,
    )
    .unwrap();
    assert!(up.changed);
    assert_eq!(
        read(Format::Jsonc, &up.content, "mcpServers.vlie").unwrap(),
        Some(entry.clone())
    );

    let dup_leaf = "{\n  \"mcpServers\": {\n    \"vlie\": 1,\n    \"vlie\": 2\n  }\n}\n";
    let dup_parent = "{\n  \"mcpServers\": {},\n  \"mcpServers\": {}\n}\n";
    for format in [Format::Json, Format::Jsonc] {
        for (doc, expected_seg) in [(dup_leaf, "vlie"), (dup_parent, "mcpServers")] {
            assert!(matches!(
                read(format, doc, "mcpServers.vlie"),
                Err(PatchError::DuplicateKey { segment, .. }) if segment == expected_seg
            ));
            assert!(matches!(
                upsert(format, doc, "mcpServers.vlie", &entry),
                Err(PatchError::DuplicateKey { segment, .. }) if segment == expected_seg
            ));
            assert!(matches!(
                remove(format, doc, "mcpServers.vlie"),
                Err(PatchError::DuplicateKey { segment, .. }) if segment == expected_seg
            ));
        }
    }
}

#[test]
fn compact_json_and_jsonc_preserve_unrelated_bytes_and_roundtrip_on_remove() {
    let entry = sample_entry();

    let compact_json = "{\"mcpServers\":{\"other\":{\"command\":\"npx\"}}}\n";
    let up = upsert(Format::Json, compact_json, "mcpServers.vlie", &entry).unwrap();
    assert!(up.changed);
    assert!(
        up.content
            .starts_with("{\"mcpServers\":{\"other\":{\"command\":\"npx\"},")
    );
    assert_eq!(up.content.lines().count(), 1);
    assert_eq!(
        read(Format::Json, &up.content, "mcpServers.vlie").unwrap(),
        Some(entry.clone())
    );
    let rm = remove(Format::Json, &up.content, "mcpServers.vlie").unwrap();
    assert_eq!(rm.content, compact_json);

    let compact_jsonc = "/* keep */ {\"context_servers\": {\"other\": {\"command\": \"npx\"}}}\n";
    let up_c = upsert(Format::Jsonc, compact_jsonc, "context_servers.vlie", &entry).unwrap();
    assert!(up_c.changed);
    assert!(
        up_c.content
            .starts_with("/* keep */ {\"context_servers\": {\"other\": {\"command\": \"npx\"}, ")
    );
    let rm_c = remove(Format::Jsonc, &up_c.content, "context_servers.vlie").unwrap();
    assert_eq!(rm_c.content, compact_jsonc);
}

#[test]
fn toml_rejects_nonfinite_floats_datetimes_and_nested_nulls() {
    let with_inf = "[mcp_servers]\nvlie = inf\n";
    assert!(matches!(
        read(Format::Toml, with_inf, "mcp_servers.vlie"),
        Err(PatchError::UnsupportedValue {
            format: Format::Toml,
            ..
        })
    ));
    assert!(matches!(
        upsert(Format::Toml, with_inf, "mcp_servers.vlie", &Value::Null),
        Err(PatchError::UnsupportedValue {
            format: Format::Toml,
            ..
        })
    ));
    // Replacing an existing inf with a valid value succeeds.
    let replaced = upsert(Format::Toml, with_inf, "mcp_servers.vlie", &sample_entry()).unwrap();
    assert!(replaced.changed);
    assert_eq!(
        read(Format::Toml, &replaced.content, "mcp_servers.vlie").unwrap(),
        Some(sample_entry())
    );

    let with_date = "[mcp_servers]\nvlie = 2026-01-01\n";
    assert!(matches!(
        read(Format::Toml, with_date, "mcp_servers.vlie"),
        Err(PatchError::UnsupportedValue {
            format: Format::Toml,
            ..
        })
    ));
    let replaced_date = upsert(
        Format::Toml,
        with_date,
        "mcp_servers.vlie",
        &json!("2026-01-01"),
    )
    .unwrap();
    assert!(replaced_date.changed);
    assert_eq!(
        read(Format::Toml, &replaced_date.content, "mcp_servers.vlie").unwrap(),
        Some(json!("2026-01-01"))
    );

    assert!(matches!(
        upsert(
            Format::Toml,
            "",
            "mcp_servers.vlie",
            &json!({ "env": { "BAD": null } })
        ),
        Err(PatchError::UnsupportedValue {
            format: Format::Toml,
            ..
        })
    ));
}

#[test]
fn yaml_distinguishes_empty_documents_from_explicit_null_roots() {
    let entry = sample_entry();

    for empty in ["", "   \n", "# comment only\n"] {
        assert_eq!(read(Format::Yaml, empty, "extensions.vlie").unwrap(), None);
        let rm = remove(Format::Yaml, empty, "extensions.vlie").unwrap();
        assert!(!rm.changed);
        let up = upsert(Format::Yaml, empty, "extensions.vlie", &entry).unwrap();
        assert!(up.changed);
        assert_eq!(
            read(Format::Yaml, &up.content, "extensions.vlie").unwrap(),
            Some(entry.clone())
        );
    }

    for explicit_null in ["null\n", "~\n", "null # explicit\n"] {
        assert!(matches!(
            read(Format::Yaml, explicit_null, "extensions.vlie"),
            Err(PatchError::NotAnObject { format: Format::Yaml, segment, .. })
                if segment == "<root>"
        ));
        assert!(matches!(
            upsert(Format::Yaml, explicit_null, "extensions.vlie", &entry),
            Err(PatchError::NotAnObject { format: Format::Yaml, segment, .. })
                if segment == "<root>"
        ));
        assert!(matches!(
            remove(Format::Yaml, explicit_null, "extensions.vlie"),
            Err(PatchError::NotAnObject { format: Format::Yaml, segment, .. })
                if segment == "<root>"
        ));
    }
}

#[test]
fn invalid_paths_malformed_docs_and_non_object_parents_return_typed_errors() {
    let entry = sample_entry();
    for bad in ["", ".", "a.", ".b", "a..b"] {
        assert!(
            matches!(
                read(Format::Json, "{}", bad),
                Err(PatchError::InvalidKeyPath { .. })
            ),
            "path: {bad:?}"
        );
    }

    let malformed = [
        (Format::Json, "{ broken"),
        (Format::Jsonc, "{ /* unclosed"),
        (Format::Toml, "[unclosed"),
        (Format::Yaml, "a: [1, 2\n"),
    ];
    for (format, doc) in malformed {
        assert!(
            matches!(
                read(format, doc, "a.b"),
                Err(PatchError::Parse { format: got, .. }) if got == format
            ),
            "format: {format}"
        );
    }

    assert!(matches!(
        upsert(Format::Json, "{\"mcpServers\": 42}", "mcpServers.vlie", &entry),
        Err(PatchError::NotAnObject { segment, .. }) if segment == "mcpServers"
    ));
    assert!(matches!(
        upsert(Format::Toml, "mcp_servers = 42\n", "mcp_servers.vlie", &entry),
        Err(PatchError::NotAnObject { segment, .. }) if segment == "mcp_servers"
    ));
    assert!(matches!(
        upsert(Format::Yaml, "extensions: 42\n", "extensions.vlie", &entry),
        Err(PatchError::NotAnObject { segment, .. }) if segment == "extensions"
    ));
}

#[test]
fn remove_leaves_empty_parents_intact_across_all_four_formats() {
    let entry = sample_entry();
    let cases = [
        (
            Format::Json,
            "mcpServers.vlie",
            "mcpServers",
            "{\n  \"mcpServers\": {}\n}\n",
        ),
        (
            Format::Jsonc,
            "context_servers.vlie",
            "context_servers",
            "// comment\n{\n  \"context_servers\": {}\n}\n",
        ),
        (
            Format::Toml,
            "mcp_servers.vlie",
            "mcp_servers",
            "[mcp_servers]\n",
        ),
        (
            Format::Yaml,
            "extensions.vlie",
            "extensions",
            "extensions: {}\n",
        ),
    ];
    for (format, path, parent, doc) in cases {
        let up = upsert(format, doc, path, &entry).unwrap();
        assert!(up.changed, "format: {format}");
        let rm = remove(format, &up.content, path).unwrap();
        assert_eq!(
            read(format, &rm.content, path).unwrap(),
            None,
            "format: {format}"
        );
        assert_eq!(
            read(format, &rm.content, parent).unwrap(),
            Some(json!({})),
            "format: {format}"
        );
    }
}

#[test]
fn interrupted_write_competing_backup_and_concurrent_conflict_keep_original_intact() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("settings.jsonc");
    let original = concat!(
        "// comment\n",
        "{\n",
        "  \"context_servers\": {\n",
        "    \"other\": {\n",
        "      \"command\": \"npx\"\n",
        "    }\n",
        "  }\n",
        "}\n",
    );
    std::fs::write(&target, original).unwrap();
    let entry = sample_entry();

    let resolved = atomic::resolve_target(&target).unwrap();

    // Interrupted write leaves original intact, creates no .bak, leaves no temp files.
    let interrupted = atomic::apply_file_write(
        &resolved,
        "settings.jsonc",
        true,
        |before| upsert(Format::Jsonc, before, "context_servers.vlie", &entry),
        |_| {
            Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "simulated interruption",
            ))
        },
    );
    assert!(matches!(interrupted, Err(PatchError::Io { .. })));
    assert_eq!(std::fs::read_to_string(&target).unwrap(), original);
    assert!(!backup_path(&target).exists());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);

    // Concurrent replacement before persist is rejected as Conflict.
    let conflict = atomic::apply_file_write(
        &resolved,
        "settings.jsonc",
        true,
        |before| upsert(Format::Jsonc, before, "context_servers.vlie", &entry),
        |_| {
            let replacement = dir.path().join("other.tmp");
            std::fs::write(&replacement, "{\"replaced\": true}\n")?;
            std::fs::rename(&replacement, &target)?;
            Ok(())
        },
    );
    assert!(matches!(conflict, Err(PatchError::Conflict { .. })));
    assert_eq!(
        std::fs::read_to_string(&target).unwrap(),
        "{\"replaced\": true}\n"
    );

    // Restore original and test competing .bak creation (must never clobber).
    std::fs::write(&target, original).unwrap();
    let bak = backup_path(&target);
    let resolved2 = atomic::resolve_target(&target).unwrap();
    let result = atomic::apply_file_write(
        &resolved2,
        "settings.jsonc",
        true,
        |before| upsert(Format::Jsonc, before, "context_servers.vlie", &entry),
        |_| {
            std::fs::write(&bak, "pre-existing backup\n")?;
            Ok(())
        },
    )
    .unwrap();
    assert!(result.changed);
    assert!(result.backup_created.is_none());
    assert_eq!(
        std::fs::read_to_string(&bak).unwrap(),
        "pre-existing backup\n"
    );
}

#[cfg(unix)]
#[test]
fn apply_file_preserves_unix_permissions_follows_symlinks_and_surfaces_io_errors() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real.json");
    let original = "{\n  \"mcpServers\": {}\n}\n";
    std::fs::write(&real, original).unwrap();
    std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o640)).unwrap();

    let link = dir.path().join("link.json");
    std::os::unix::fs::symlink(&real, &link).unwrap();

    let entry = sample_entry();
    let res = apply_file(
        &link,
        Format::Json,
        PatchOp::Upsert {
            key_path: "mcpServers.vlie",
            entry: &entry,
        },
        ApplyMode::Write,
    )
    .unwrap();
    assert!(res.changed);
    // Symlink itself must remain a symlink pointing to `real`.
    assert!(
        std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(
        std::fs::metadata(&real).unwrap().permissions().mode() & 0o777,
        0o640
    );
    assert_eq!(res.backup_created, Some(backup_path(&real)));
    assert_eq!(
        read(
            Format::Json,
            &std::fs::read_to_string(&real).unwrap(),
            "mcpServers.vlie"
        )
        .unwrap(),
        Some(entry.clone())
    );

    // Passing a directory surfaces an Io error instead of treating it as missing.
    let err = apply_file(
        dir.path(),
        Format::Json,
        PatchOp::Upsert {
            key_path: "mcpServers.vlie",
            entry: &entry,
        },
        ApplyMode::DryRun,
    );
    assert!(matches!(err, Err(PatchError::Io { .. })));
}

#[test]
fn format_from_path_recognizes_supported_extensions() {
    assert_eq!(Format::from_path(Path::new("a.json")), Some(Format::Json));
    assert_eq!(Format::from_path(Path::new("a.JSONC")), Some(Format::Jsonc));
    assert_eq!(Format::from_path(Path::new("a.toml")), Some(Format::Toml));
    assert_eq!(Format::from_path(Path::new("a.yaml")), Some(Format::Yaml));
    assert_eq!(Format::from_path(Path::new("a.yml")), Some(Format::Yaml));
    assert_eq!(Format::from_path(Path::new("a.txt")), None);
    assert_eq!(Format::from_path(Path::new("no_ext")), None);
}
