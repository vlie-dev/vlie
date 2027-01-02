// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::cell::RefCell;
use std::io;
use std::path::Path;

use serde_json::Value;
use serde_json::json;
use vlie_agent_setup::atomic_output::AtomicFileOps;
use vlie_agent_setup::atomic_output::NativeFileOps;
use vlie_agent_setup::patch::Format;
use vlie_agent_setup::patch::PatchError;
use vlie_agent_setup::patch::backup_path;
#[cfg(unix)]
use vlie_agent_setup::patch::backup_target;
use vlie_agent_setup::patch::commit_with;
#[cfg(unix)]
use vlie_agent_setup::patch::resolve_dangling_symlink;
use vlie_agent_setup::patch::upsert;

/// Substitute for only the atomic publication boundary, keeping real file
/// locks, snapshots, backups and temporary-file handling in the test.
pub(super) struct CompetingWriter<F>(pub(super) RefCell<F>);

impl<F: FnMut(&Path) -> io::Result<()>> AtomicFileOps for CompetingWriter<F> {
    fn current_metadata(&self, path: &Path) -> io::Result<std::fs::Metadata> {
        (self.0.borrow_mut())(path)?;
        NativeFileOps.current_metadata(path)
    }

    fn publish(&self, temporary: tempfile::NamedTempFile, path: &Path) -> io::Result<()> {
        NativeFileOps.publish(temporary, path)
    }

    fn publish_new(&self, temporary: tempfile::NamedTempFile, path: &Path) -> io::Result<()> {
        (self.0.borrow_mut())(path)?;
        NativeFileOps.publish_new(temporary, path)
    }

    fn remove(&self, path: &Path) -> io::Result<()> {
        NativeFileOps.remove(path)
    }
}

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
    let patched = upsert(Format::Jsonc, original, "context_servers.vlie", &entry).unwrap();
    assert!(patched.changed);

    // Interrupted write leaves original intact, creates no .bak, leaves no temp files.
    let apply = |operations: &dyn AtomicFileOps| {
        commit_with(
            &target,
            Some(original),
            Some(&patched.content),
            true,
            operations,
        )
    };
    let interrupted = apply(&CompetingWriter(RefCell::new(|_: &Path| {
        Err(std::io::Error::new(
            std::io::ErrorKind::Interrupted,
            "simulated interruption",
        ))
    })));
    assert!(matches!(interrupted, Err(PatchError::Io { .. })));
    assert_eq!(std::fs::read_to_string(&target).unwrap(), original);
    assert!(!backup_path(&target).exists());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);

    // Concurrent replacement before persist is rejected as Conflict.
    let conflict = apply(&CompetingWriter(RefCell::new(|path: &Path| {
        let replacement = path.with_extension("other.tmp");
        std::fs::write(&replacement, "{\"replaced\": true}\n")?;
        std::fs::rename(&replacement, path)?;
        Ok(())
    })));
    assert!(matches!(conflict, Err(PatchError::Conflict { .. })));
    assert_eq!(
        std::fs::read_to_string(&target).unwrap(),
        "{\"replaced\": true}\n"
    );

    // Restore original and test competing .bak creation (must never clobber).
    std::fs::write(&target, original).unwrap();
    let bak = backup_path(&target);
    let result = apply(&CompetingWriter(RefCell::new(|path: &Path| {
        if path == bak {
            std::fs::write(path, "pre-existing backup\n")?;
        }
        Ok(())
    })))
    .unwrap();
    assert_eq!(std::fs::read_to_string(&target).unwrap(), patched.content);
    assert!(result.is_none());
    assert_eq!(
        std::fs::read_to_string(&bak).unwrap(),
        "pre-existing backup\n"
    );
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
}

#[test]
fn delete_existing_file_rejects_concurrent_replacement_and_keeps_new_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("cfg.json");
    std::fs::write(&target, "v1\n").unwrap();

    let operations = CompetingWriter(RefCell::new(|path: &Path| {
        let replacement = path.with_extension("replacement.tmp");
        std::fs::write(&replacement, "concurrent\n")?;
        std::fs::rename(&replacement, path)?;
        Ok(())
    }));
    let err = commit_with(&target, Some("v1\n"), None, false, &operations).unwrap_err();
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

#[test]
fn native_publication_removes_temporary_file_on_rename_failure() {
    let dir = tempfile::tempdir().unwrap();
    let temp = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
    let temp_path = temp.path().to_path_buf();
    let destination = dir.path().join("missing").join("unwritable");
    assert!(NativeFileOps.publish(temp, &destination).is_err());
    assert!(!temp_path.exists());
    assert!(!destination.exists());
}

#[test]
fn new_file_publish_rejects_competing_creation_without_overwriting() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("new.json");
    let operations = CompetingWriter(RefCell::new(|path: &Path| {
        std::fs::write(path, "competing")
    }));
    let result = commit_with(&path, None, Some("proposed"), false, &operations);
    assert!(matches!(result, Err(PatchError::Conflict { .. })));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "competing");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}
