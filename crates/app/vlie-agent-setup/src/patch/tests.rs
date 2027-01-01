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




#[test]
fn edit_json_array_validates_segments_rejects_non_array_and_roundtrips() {
    let item = json!({"command": "vlie agent hook"});
    assert!(matches!(
        edit_json_array("{}", &[], &item, true),
        Err(PatchError::InvalidKeyPath { .. })
    ));
    assert!(matches!(
        edit_json_array("{\"hooks\": 42}", &["hooks"], &item, true),
        Err(PatchError::Parse {
            format: Format::Jsonc,
            ..
        })
    ));

    let initial = "{\n  \"hooks\": {\n    \"PostToolUse\": [{\"command\": \"other\"}]\n  }\n}\n";
    let added = edit_json_array(initial, &["hooks", "PostToolUse"], &item, true).unwrap();
    let again = edit_json_array(&added, &["hooks", "PostToolUse"], &item, true).unwrap();
    assert_eq!(added, again);
    let removed = edit_json_array(&added, &["hooks", "PostToolUse"], &item, false).unwrap();
    assert_eq!(
        read_segments(Format::Jsonc, &removed, &["hooks", "PostToolUse"]).unwrap(),
        Some(json!([{"command": "other"}]))
    );
}


#[test]
fn delete_existing_file_rejects_concurrent_replacement_and_keeps_new_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("cfg.json");
    std::fs::write(&target, "v1\n").unwrap();

    let err = atomic::delete_existing_file(&target, "v1\n", |path| {
        let replacement = dir.path().join("replacement.tmp");
        std::fs::write(&replacement, "concurrent\n")?;
        std::fs::rename(&replacement, path)?;
        Ok(())
    })
    .unwrap_err();
    assert!(matches!(err, PatchError::Conflict { .. }));
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "concurrent\n");
}



#[cfg(unix)]
#[test]
fn dangling_symlink_cycle_returns_io_error() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.json");
    let b = dir.path().join("b.json");
    std::os::unix::fs::symlink(&b, &a).unwrap();
    std::os::unix::fs::symlink(&a, &b).unwrap();

    // Verify both public resolution and the direct MAX_SYMLINK_DEPTH guard.
    assert!(matches!(
        atomic::resolve_target(&a),
        Err(PatchError::Io { .. })
    ));
    let err = atomic::resolve_dangling_symlink(&a).unwrap_err();
    assert!(matches!(
        err,
        PatchError::Io { ref source, .. }
            if source.to_string().contains("too many levels of symbolic links")
    ));
}

