// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io;

use vlie_agent_setup::faults::{Point, with_fault};
use vlie_agent_setup::skills::{
    EmbeddedSkillFile, SkillBundle, SkillsError, SkillsStatus, apply_bundle_update, install_bundle,
    preview_bundle_update, read_manifest, status_bundle, uninstall, update_bundle,
};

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
    let err = with_fault(
        move |point, target| {
            assert!(point == Point::BeforePublish);
            // Simulate another process replacing the target file after read
            // and before atomic rename.
            let sibling = target.with_extension("concurrent");
            std::fs::write(&sibling, concurrent_edit)?;
            std::fs::rename(&sibling, target)?;
            Ok(())
        },
        || update_bundle(dir, &v2, false),
    )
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

    let mut calls = 0;
    let err = with_fault(
        move |point, _| {
            assert!(point == Point::BeforePublish);
            calls += 1;
            if calls == 2 {
                return Err(io::Error::other("injected disk failure"));
            }
            Ok(())
        },
        || install_bundle(dir, &bundle),
    )
    .unwrap_err();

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
    std::fs::write(&dropped_path, b"user \xff one\n").unwrap();

    let preview = preview_bundle_update(dir, &v2, true, &[]).unwrap();
    assert!(preview.removed.contains(&"vlie-old/SKILL.md".to_owned()));

    let changed = dropped_path.clone();
    let err = with_fault(
        move |point, _| {
            if point == Point::AfterPreview {
                // Competing edit after the public preflight, before reconciliation
                // consults the approved raw-byte digest.
                std::fs::write(&changed, b"user \xfe one\n")?;
            }
            Ok(())
        },
        || apply_bundle_update(dir, &v2, true, &[], &preview),
    )
    .unwrap_err();
    assert!(matches!(err, SkillsError::Conflict { .. }));
    assert_eq!(std::fs::read(&dropped_path).unwrap(), b"user \xfe one\n");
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
    let err = with_fault(
        move |point, target| {
            if point == Point::BeforeRemove && target == changed {
                let sibling = target.with_extension("concurrent");
                std::fs::write(&sibling, competing)?;
                std::fs::rename(&sibling, target)?;
            }
            Ok(())
        },
        || update_bundle(dir, &v2, true),
    )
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
    let err = with_fault(
        move |point, target| {
            assert!(point == Point::BeforeRemove);
            let sibling = target.with_extension("concurrent");
            std::fs::write(&sibling, competing)?;
            std::fs::rename(&sibling, target)?;
            Ok(())
        },
        || uninstall(dir),
    )
    .unwrap_err();
    assert!(matches!(err, SkillsError::Conflict { .. }));
    assert_eq!(std::fs::read(&target_path).unwrap(), competing);
}
