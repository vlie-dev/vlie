// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::cell::RefCell;
use std::io;
use std::path::Path;

use vlie_agent_setup::skills::DirectoryStore;
use vlie_agent_setup::skills::EmbeddedSkillFile;
use vlie_agent_setup::skills::SkillBundle;
use vlie_agent_setup::skills::SkillInstallation;
use vlie_agent_setup::skills::SkillStore;
use vlie_agent_setup::skills::SkillsError;
use vlie_agent_setup::skills::SkillsStatus;
use vlie_agent_setup::skills::install_bundle;
use vlie_agent_setup::skills::read_manifest;
use vlie_agent_setup::skills::status_bundle;
use vlie_test_mocks::agent_setup::MemoryStore;

use super::patch_faults::CompetingWriter;

#[test]
fn concurrent_modification_before_persist_returns_conflict_and_keeps_writer_bytes() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();

    let v1 = SkillBundle {
        version: "0.0.3",
        files: vec![EmbeddedSkillFile {
            path: "vlie-cli/SKILL.md",
            contents: "---\nname: vlie-cli\nvlie-skill-version: 0.0.3\n---\n\n# v1\n",
        }],
    };
    let v2 = SkillBundle {
        version: "0.0.4",
        files: vec![EmbeddedSkillFile {
            path: "vlie-cli/SKILL.md",
            contents: "---\nname: vlie-cli\nvlie-skill-version: 0.0.4\n---\n\n# v2\n",
        }],
    };
    install_bundle(dir, &v1).unwrap();

    let concurrent_edit =
        "---\nname: vlie-cli\nvlie-skill-version: 0.0.3\n---\n\n# concurrent user edit\n";
    let operations = CompetingWriter(RefCell::new(move |target: &Path| {
        // Simulate another process replacing the target file after read
        // and before atomic rename.
        let sibling = target.with_extension("concurrent");
        std::fs::write(&sibling, concurrent_edit)?;
        std::fs::rename(&sibling, target)?;
        Ok(())
    }));
    let store = DirectoryStore::with_operations(dir, &operations);
    let err = SkillInstallation::new(&store)
        .update(&v2, false)
        .unwrap_err();

    assert!(matches!(err, SkillsError::Conflict { .. }));
    assert_eq!(
        std::fs::read_to_string(dir.join("vlie-cli/SKILL.md")).unwrap(),
        concurrent_edit
    );
}

#[test]
fn mid_install_failure_preserves_manifest_tracking_for_already_written_files() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();

    let bundle = SkillBundle {
        version: "0.0.3",
        files: vec![
            EmbeddedSkillFile {
                path: "vlie-cli/SKILL.md",
                contents: "---\nname: vlie-cli\nvlie-skill-version: 0.0.3\n---\n\n# CLI\n",
            },
            EmbeddedSkillFile {
                path: "vlie-mcp/SKILL.md",
                contents: "---\nname: vlie-mcp\nvlie-skill-version: 0.0.3\n---\n\n# MCP\n",
            },
        ],
    };

    let operations = CompetingWriter(RefCell::new(|path: &Path| {
        if path.ends_with("vlie-mcp/SKILL.md") {
            return Err(io::Error::other("injected disk failure"));
        }
        Ok(())
    }));
    let store = DirectoryStore::with_operations(dir, &operations);
    let err = SkillInstallation::new(&store).install(&bundle).unwrap_err();

    assert!(matches!(err, SkillsError::Io { .. }));
    // The first file was written AND checkpointed into the manifest so it
    // is neither orphaned nor lost on recovery or uninstall.
    let manifest = read_manifest(dir).unwrap().expect("checkpointed manifest");
    assert!(manifest.files.contains_key("vlie-cli/SKILL.md"));
    assert!(!manifest.files.contains_key("vlie-mcp/SKILL.md"));

    // Re-running install recovers cleanly and finishes the second file.
    let recovered = install_bundle(dir, &bundle).unwrap();
    assert_eq!(recovered.written, vec!["vlie-mcp/SKILL.md".to_owned()]);
    assert_eq!(recovered.unchanged, vec!["vlie-cli/SKILL.md".to_owned()]);
    assert_eq!(
        status_bundle(dir, &bundle).unwrap(),
        SkillsStatus::Current {
            version: "0.0.3".to_owned(),
        }
    );
}

#[test]
fn reconcile_force_prune_rejects_non_utf8_edit_between_preview_and_apply() {
    let store = MemoryStore::default();
    let installation = SkillInstallation::new(&store);

    let v1 = SkillBundle {
        version: "0.0.3",
        files: vec![
            EmbeddedSkillFile {
                path: "vlie-cli/SKILL.md",
                contents: "---\nname: vlie-cli\nvlie-skill-version: 0.0.3\n---\n\n# v1\n",
            },
            EmbeddedSkillFile {
                path: "vlie-old/SKILL.md",
                contents: "---\nname: vlie-old\nvlie-skill-version: 0.0.3\n---\n\n# old\n",
            },
        ],
    };
    let v2 = SkillBundle {
        version: "0.0.4",
        files: vec![EmbeddedSkillFile {
            path: "vlie-cli/SKILL.md",
            contents: "---\nname: vlie-cli\nvlie-skill-version: 0.0.4\n---\n\n# v2\n",
        }],
    };
    installation.install(&v1).unwrap();
    let dropped_path = "vlie-old/SKILL.md";
    store.set_file(dropped_path, b"user \xff one\n");
    let preview = installation.preview_update(&v2, true, &[]).unwrap();
    assert!(preview.removed.contains(&dropped_path.to_owned()));

    // Return the approved bytes on the preflight read, then simulate a
    // competing writer before reconciliation consults the raw-byte digest.
    store.replace_after_read(dropped_path, b"user \xfe one\n");
    let err = installation
        .apply_update(&v2, true, &[], &preview)
        .unwrap_err();
    assert!(matches!(err, SkillsError::Conflict { .. }));
    assert_eq!(
        store.read(dropped_path).unwrap().as_deref(),
        Some(b"user \xfe one\n".as_slice())
    );
}

#[test]
fn reconcile_force_prune_rejects_concurrent_edit_during_deletion() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();

    let v1 = SkillBundle {
        version: "0.0.3",
        files: vec![
            EmbeddedSkillFile {
                path: "vlie-cli/SKILL.md",
                contents: "---\nname: vlie-cli\nvlie-skill-version: 0.0.3\n---\n\n# v1\n",
            },
            EmbeddedSkillFile {
                path: "vlie-old/SKILL.md",
                contents: "---\nname: vlie-old\nvlie-skill-version: 0.0.3\n---\n\n# old\n",
            },
        ],
    };
    let v2 = SkillBundle {
        version: "0.0.4",
        files: vec![EmbeddedSkillFile {
            path: "vlie-cli/SKILL.md",
            contents: "---\nname: vlie-cli\nvlie-skill-version: 0.0.4\n---\n\n# v2\n",
        }],
    };
    install_bundle(dir, &v1).unwrap();

    let dropped_path = dir.join("vlie-old/SKILL.md");
    let competing = b"user concurrent edit\n";
    let changed = dropped_path.clone();
    let operations = CompetingWriter(RefCell::new(move |target: &Path| {
        if target == changed {
            let sibling = target.with_extension("concurrent");
            std::fs::write(&sibling, competing)?;
            std::fs::rename(&sibling, target)?;
        }
        Ok(())
    }));
    let store = DirectoryStore::with_operations(dir, &operations);
    let err = SkillInstallation::new(&store)
        .update(&v2, true)
        .unwrap_err();
    assert!(matches!(err, SkillsError::Conflict { .. }));
    assert_eq!(std::fs::read(&dropped_path).unwrap(), competing);
}

#[test]
fn uninstall_rejects_concurrent_edit_during_deletion() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();

    let bundle = SkillBundle {
        version: "0.0.3",
        files: vec![EmbeddedSkillFile {
            path: "vlie-cli/SKILL.md",
            contents: "---\nname: vlie-cli\nvlie-skill-version: 0.0.3\n---\n\n# v1\n",
        }],
    };
    install_bundle(dir, &bundle).unwrap();

    let target_path = dir.join("vlie-cli/SKILL.md");
    let competing = b"edited during uninstall\n";
    let operations = CompetingWriter(RefCell::new(move |target: &Path| {
        let sibling = target.with_extension("concurrent");
        std::fs::write(&sibling, competing)?;
        std::fs::rename(&sibling, target)?;
        Ok(())
    }));
    let store = DirectoryStore::with_operations(dir, &operations);
    let err = SkillInstallation::new(&store).uninstall().unwrap_err();
    assert!(matches!(err, SkillsError::Conflict { .. }));
    assert_eq!(std::fs::read(&target_path).unwrap(), competing);
}
