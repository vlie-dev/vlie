// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
use vlie_agent_setup::faults::{Point, with_fault};
use vlie_agent_setup::patch::{
    ApplyMode, Format, PatchError, PatchOp, apply_file, backup_path, commit,
};
#[cfg(unix)]
use vlie_agent_setup::patch::{backup_target, resolve_dangling_symlink};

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

    // Interrupted write leaves original intact, creates no .bak, leaves no temp files.
    let apply = || {
        apply_file(
            &target,
            Format::Jsonc,
            PatchOp::Upsert {
                key_path: "context_servers.vlie",
                entry: &entry,
            },
            ApplyMode::Write,
        )
    };
    let interrupted = with_fault(
        |point, _| {
            assert!(point == Point::BeforePublish);
            Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "simulated interruption",
            ))
        },
        apply,
    );
    assert!(matches!(interrupted, Err(PatchError::Io { .. })));
    assert_eq!(std::fs::read_to_string(&target).unwrap(), original);
    assert!(!backup_path(&target).exists());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);

    // Concurrent replacement before persist is rejected as Conflict.
    let conflict = with_fault(
        |point, path| {
            assert!(point == Point::BeforePublish);
            let replacement = path.with_extension("other.tmp");
            std::fs::write(&replacement, "{\"replaced\": true}\n")?;
            std::fs::rename(&replacement, path)?;
            Ok(())
        },
        apply,
    );
    assert!(matches!(conflict, Err(PatchError::Conflict { .. })));
    assert_eq!(
        std::fs::read_to_string(&target).unwrap(),
        "{\"replaced\": true}\n"
    );

    // Restore original and test competing .bak creation (must never clobber).
    std::fs::write(&target, original).unwrap();
    let bak = backup_path(&target);
    let result = with_fault(
        |point, path| {
            assert!(point == Point::BeforePublish);
            std::fs::write(backup_path(path), "pre-existing backup\n")?;
            Ok(())
        },
        apply,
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
fn delete_existing_file_rejects_concurrent_replacement_and_keeps_new_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("cfg.json");
    std::fs::write(&target, "v1\n").unwrap();

    let err = with_fault(
        |point, path| {
            assert!(point == Point::BeforeRemove);
            let replacement = path.with_extension("replacement.tmp");
            std::fs::write(&replacement, "concurrent\n")?;
            std::fs::rename(&replacement, path)?;
            Ok(())
        },
        || commit(&target, Some("v1\n"), None, false),
    )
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
    assert!(matches!(backup_target(&a), Err(PatchError::Io { .. })));
    let err = resolve_dangling_symlink(&a).unwrap_err();
    assert!(matches!(
        err,
        PatchError::Io { ref source, .. }
            if source.to_string().contains("too many levels of symbolic links")
    ));
}
