// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Integration tests for embedded Agent Skills installation, updates,
//! uninstallation, and status reporting (`REQ-6225`, `REQ-6226`).

use std::fs;

use vlie::agent_setup::skills::BINARY_VERSION;
use vlie::agent_setup::skills::EmbeddedSkillFile;
use vlie::agent_setup::skills::MANIFEST_FILE_NAME;
use vlie::agent_setup::skills::MANIFEST_SCHEMA_VERSION;
use vlie::agent_setup::skills::SkillBundle;
use vlie::agent_setup::skills::SkillsError;
use vlie::agent_setup::skills::SkillsStatus;
use vlie::agent_setup::skills::embedded_bundle;
use vlie::agent_setup::skills::install;
use vlie::agent_setup::skills::install_bundle;
use vlie::agent_setup::skills::manifest_path;
use vlie::agent_setup::skills::read_manifest;
use vlie::agent_setup::skills::sha256_hex;
use vlie::agent_setup::skills::status;
use vlie::agent_setup::skills::status_bundle;
use vlie::agent_setup::skills::uninstall;
use vlie::agent_setup::skills::update_bundle;

fn v1_bundle() -> SkillBundle<'static> {
    SkillBundle {
        version: "0.0.3",
        files: vec![
            EmbeddedSkillFile {
                path: "vlie-cli/SKILL.md",
                contents: "---\nname: vlie-cli\nvlie-skill-version: 0.0.3\n---\n\n# CLI v1\n",
            },
            EmbeddedSkillFile {
                path: "vlie-cli/references/exit-codes.md",
                contents: "# Exit codes v1\n",
            },
            EmbeddedSkillFile {
                path: "vlie-legacy/SKILL.md",
                contents: "---\nname: vlie-legacy\nvlie-skill-version: 0.0.3\n---\n\n# Legacy\n",
            },
        ],
    }
}

fn v2_bundle() -> SkillBundle<'static> {
    SkillBundle {
        version: "0.0.4",
        files: vec![
            EmbeddedSkillFile {
                path: "vlie-cli/SKILL.md",
                contents: "---\nname: vlie-cli\nvlie-skill-version: 0.0.3\n---\n\n# CLI v2\n",
            },
            EmbeddedSkillFile {
                path: "vlie-mcp/SKILL.md",
                contents: "---\nname: vlie-mcp\n---\n\n# MCP v2\n",
            },
        ],
    }
}

#[test]
fn install_into_empty_dir_then_repeat_makes_zero_changes() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("skills");

    assert_eq!(status(&dir).unwrap(), SkillsStatus::NotInstalled);

    let first = install(&dir).unwrap();
    assert!(first.changed());
    assert!(first.manifest_written);
    assert!(first.warnings.is_empty());
    assert!(first.skipped.is_empty());

    let bundle = embedded_bundle();
    assert_eq!(first.written.len(), bundle.files.len());

    let manifest = read_manifest(&dir).unwrap().expect("manifest written");
    assert_eq!(manifest.schema_version, MANIFEST_SCHEMA_VERSION);
    assert_eq!(manifest.version, BINARY_VERSION);
    assert_eq!(manifest.files.len(), bundle.files.len());

    for file in &bundle.files {
        let on_disk = fs::read(dir.join(file.path)).unwrap();
        let entry = manifest.files.get(file.path).expect("entry in manifest");
        assert_eq!(entry.sha256, sha256_hex(&on_disk));
        assert_eq!(entry.version, BINARY_VERSION);
    }

    assert_eq!(
        status(&dir).unwrap(),
        SkillsStatus::Current {
            version: BINARY_VERSION.to_owned(),
        }
    );

    let second = install(&dir).unwrap();
    assert!(!second.changed());
    assert!(second.written.is_empty());
    assert!(!second.manifest_written);
    assert!(second.warnings.is_empty());
    assert_eq!(second.unchanged.len(), bundle.files.len());
}

#[test]
fn update_rewrites_untouched_files_atomically_and_stamps_version() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();

    let v1 = v1_bundle();
    let v2 = v2_bundle();
    install_bundle(dir, &v1).unwrap();

    // Hard-linking before update proves atomic rename replacement rather than
    // in-place truncation.
    let cli_skill = dir.join("vlie-cli/SKILL.md");
    let hardlink = temp.path().join("before-update.md");
    fs::hard_link(&cli_skill, &hardlink).unwrap();

    let report = update_bundle(dir, &v2, false).unwrap();
    assert!(report.changed());
    assert!(report.warnings.is_empty());
    assert!(report.written.contains(&"vlie-cli/SKILL.md".to_owned()));
    assert!(report.written.contains(&"vlie-mcp/SKILL.md".to_owned()));

    let updated_cli = fs::read_to_string(&cli_skill).unwrap();
    assert!(updated_cli.contains("vlie-skill-version: 0.0.4"));
    assert!(updated_cli.contains("# CLI v2"));

    let updated_mcp = fs::read_to_string(dir.join("vlie-mcp/SKILL.md")).unwrap();
    assert!(updated_mcp.contains("vlie-skill-version: 0.0.4"));

    // Previous hardlink still sees the v1 bytes untouched.
    let previous = fs::read_to_string(&hardlink).unwrap();
    assert!(previous.contains("# CLI v1"));

    assert_eq!(
        status_bundle(dir, &v2).unwrap(),
        SkillsStatus::Current {
            version: "0.0.4".to_owned(),
        }
    );
}

#[test]
fn update_keeps_user_modified_file_with_warning_and_force_replaces_it() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();

    let v1 = v1_bundle();
    let v2 = v2_bundle();
    install_bundle(dir, &v1).unwrap();

    let cli_skill = dir.join("vlie-cli/SKILL.md");
    let user_edit = "---\nname: vlie-cli\nvlie-skill-version: 0.0.3\n---\n\n# My custom notes\n";
    fs::write(&cli_skill, user_edit).unwrap();

    assert_eq!(
        status_bundle(dir, &v1).unwrap(),
        SkillsStatus::Modified {
            installed_version: "0.0.3".to_owned(),
            binary_version: "0.0.3".to_owned(),
            modified_files: vec!["vlie-cli/SKILL.md".to_owned()],
        }
    );

    let without_force = update_bundle(dir, &v2, false).unwrap();
    assert_eq!(without_force.skipped, vec!["vlie-cli/SKILL.md".to_owned()]);
    assert_eq!(without_force.warnings.len(), 1);
    assert_eq!(without_force.warnings[0].path, "vlie-cli/SKILL.md");
    assert_eq!(fs::read_to_string(&cli_skill).unwrap(), user_edit);
    assert!(dir.join("vlie-mcp/SKILL.md").is_file());

    let status_after_soft_update = status_bundle(dir, &v2).unwrap();
    assert_eq!(
        status_after_soft_update,
        SkillsStatus::Modified {
            installed_version: "0.0.3".to_owned(),
            binary_version: "0.0.4".to_owned(),
            modified_files: vec!["vlie-cli/SKILL.md".to_owned()],
        }
    );

    let with_force = update_bundle(dir, &v2, true).unwrap();
    assert!(with_force.warnings.is_empty());
    assert!(with_force.skipped.is_empty());
    assert!(with_force.written.contains(&"vlie-cli/SKILL.md".to_owned()));
    assert!(fs::read_to_string(&cli_skill).unwrap().contains("# CLI v2"));
    assert_eq!(
        status_bundle(dir, &v2).unwrap(),
        SkillsStatus::Current {
            version: "0.0.4".to_owned(),
        }
    );
}

#[test]
fn update_removes_dropped_vlie_files_and_leaves_non_vlie_siblings_alone() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();

    let v1 = v1_bundle();
    let v2 = v2_bundle();
    install_bundle(dir, &v1).unwrap();

    let sibling_dir = dir.join("my-custom-skill");
    fs::create_dir_all(&sibling_dir).unwrap();
    let sibling_file = sibling_dir.join("SKILL.md");
    fs::write(&sibling_file, "# User skill\n").unwrap();

    let extra_file = dir.join("vlie-cli/user-notes.md");
    fs::write(&extra_file, "# Extra notes\n").unwrap();

    let report = update_bundle(dir, &v2, false).unwrap();
    assert!(
        report
            .removed
            .contains(&"vlie-cli/references/exit-codes.md".to_owned())
    );
    assert!(report.removed.contains(&"vlie-legacy/SKILL.md".to_owned()));

    assert!(!dir.join("vlie-cli/references/exit-codes.md").exists());
    assert!(!dir.join("vlie-cli/references").exists());
    assert!(!dir.join("vlie-legacy").exists());

    assert_eq!(fs::read_to_string(&sibling_file).unwrap(), "# User skill\n");
    assert_eq!(fs::read_to_string(&extra_file).unwrap(), "# Extra notes\n");
}

#[test]
fn update_keeps_modified_dropped_file_unless_forced() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();

    let v1 = v1_bundle();
    let v2 = v2_bundle();
    install_bundle(dir, &v1).unwrap();

    let legacy = dir.join("vlie-legacy/SKILL.md");
    fs::write(&legacy, "# User modified legacy skill\n").unwrap();

    let soft = update_bundle(dir, &v2, false).unwrap();
    assert!(soft.skipped.contains(&"vlie-legacy/SKILL.md".to_owned()));
    assert_eq!(soft.warnings.len(), 1);
    assert!(legacy.is_file());

    let forced = update_bundle(dir, &v2, true).unwrap();
    assert!(forced.removed.contains(&"vlie-legacy/SKILL.md".to_owned()));
    assert!(!legacy.exists());
    assert!(!dir.join("vlie-legacy").exists());
}

#[test]
fn uninstall_leaves_only_non_vlie_files() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();

    install(dir).unwrap();

    let custom_skill = dir.join("team-conventions/SKILL.md");
    fs::create_dir_all(custom_skill.parent().unwrap()).unwrap();
    fs::write(&custom_skill, "# Team conventions\n").unwrap();
    let loose_file = dir.join("README.md");
    fs::write(&loose_file, "# Skills folder\n").unwrap();

    let report = uninstall(dir).unwrap();
    assert!(report.changed());
    assert!(report.manifest_removed);
    assert!(!manifest_path(dir).exists());
    assert!(!dir.join("vlie-cli").exists());
    assert!(!dir.join("vlie-mcp").exists());

    assert_eq!(
        fs::read_to_string(&custom_skill).unwrap(),
        "# Team conventions\n"
    );
    assert_eq!(
        fs::read_to_string(&loose_file).unwrap(),
        "# Skills folder\n"
    );
    assert_eq!(status(dir).unwrap(), SkillsStatus::NotInstalled);

    let second = uninstall(dir).unwrap();
    assert!(!second.changed());
    assert!(!second.manifest_removed);
    assert!(second.removed.is_empty());
}

#[test]
fn status_reports_not_installed_current_outdated_and_modified() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let v1 = v1_bundle();
    let v2 = v2_bundle();

    assert_eq!(status_bundle(dir, &v1).unwrap(), SkillsStatus::NotInstalled);
    assert_eq!(SkillsStatus::NotInstalled.to_string(), "not installed");

    install_bundle(dir, &v1).unwrap();
    let current = status_bundle(dir, &v1).unwrap();
    assert_eq!(
        current,
        SkillsStatus::Current {
            version: "0.0.3".to_owned(),
        }
    );
    assert_eq!(current.to_string(), "current (v0.0.3)");

    let outdated = status_bundle(dir, &v2).unwrap();
    assert_eq!(
        outdated,
        SkillsStatus::Outdated {
            installed_version: "0.0.3".to_owned(),
            binary_version: "0.0.4".to_owned(),
        }
    );
    assert_eq!(
        outdated.to_string(),
        "outdated (installed v0.0.3 < binary v0.0.4)"
    );

    fs::remove_file(dir.join("vlie-cli/references/exit-codes.md")).unwrap();
    let missing = status_bundle(dir, &v1).unwrap();
    assert_eq!(
        missing,
        SkillsStatus::Modified {
            installed_version: "0.0.3".to_owned(),
            binary_version: "0.0.3".to_owned(),
            modified_files: vec!["vlie-cli/references/exit-codes.md".to_owned()],
        }
    );
    assert!(missing.to_string().contains("modified"));
}

#[test]
fn malformed_or_unsafe_manifest_returns_typed_error() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("skills");
    fs::create_dir_all(&dir).unwrap();

    // Invalid JSON.
    fs::write(dir.join(MANIFEST_FILE_NAME), "{not json").unwrap();
    assert!(matches!(
        status(&dir),
        Err(SkillsError::InvalidManifest { .. })
    ));

    // Unsupported schema version.
    fs::write(
        dir.join(MANIFEST_FILE_NAME),
        r#"{"schema_version": 99, "version": "0.0.3", "files": {}}"#,
    )
    .unwrap();
    assert!(matches!(
        status(&dir),
        Err(SkillsError::UnsupportedManifestVersion { found: 99, .. })
    ));

    // Path traversal must be rejected without touching files outside `dir`.
    let outside = temp.path().join("outside.md");
    fs::write(&outside, "keep me").unwrap();
    fs::write(
        dir.join(MANIFEST_FILE_NAME),
        r#"{"schema_version": 1, "version": "0.0.3", "files": {"../outside.md": {"sha256": "00", "version": "0.0.3"}}}"#,
    )
    .unwrap();
    assert!(matches!(
        uninstall(&dir),
        Err(SkillsError::InvalidPath { .. })
    ));
    assert_eq!(fs::read_to_string(&outside).unwrap(), "keep me");
}

#[test]
fn untracked_collisions_are_never_adopted_overwritten_or_uninstalled() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let v1 = v1_bundle();
    let v2 = v2_bundle();

    // Pre-create a file whose bytes happen to match Vlie's v1 bundle verbatim.
    let unmanaged = dir.join("vlie-cli/SKILL.md");
    fs::create_dir_all(unmanaged.parent().unwrap()).unwrap();
    let original_bytes = v1.files[0].contents;
    fs::write(&unmanaged, original_bytes).unwrap();

    // Install must NOT adopt the untracked file even though bytes match.
    let installed = install_bundle(dir, &v1).unwrap();
    assert_eq!(installed.skipped, vec!["vlie-cli/SKILL.md".to_owned()]);
    assert_eq!(installed.warnings.len(), 1);
    let manifest = read_manifest(dir).unwrap().expect("manifest exists");
    assert!(!manifest.files.contains_key("vlie-cli/SKILL.md"));
    assert!(
        manifest
            .files
            .contains_key("vlie-cli/references/exit-codes.md")
    );
    assert!(manifest.files.contains_key("vlie-legacy/SKILL.md"));

    // Even `update(..., force = true)` must NOT overwrite an untracked file.
    let forced = update_bundle(dir, &v2, true).unwrap();
    assert_eq!(forced.skipped, vec!["vlie-cli/SKILL.md".to_owned()]);
    assert_eq!(forced.warnings.len(), 1);
    assert_eq!(fs::read_to_string(&unmanaged).unwrap(), original_bytes);
    let manifest = read_manifest(dir).unwrap().expect("manifest exists");
    assert!(!manifest.files.contains_key("vlie-cli/SKILL.md"));
    assert!(manifest.files.contains_key("vlie-mcp/SKILL.md"));

    // Subsequent uninstall removes Vlie's tracked files and manifest, leaving
    // the unmanaged file completely intact.
    let removed = uninstall(dir).unwrap();
    assert!(removed.manifest_removed);
    assert!(!dir.join("vlie-mcp/SKILL.md").exists());
    assert_eq!(fs::read_to_string(&unmanaged).unwrap(), original_bytes);
}

#[test]
fn uninstall_preserves_locally_modified_tracked_files_with_warning() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let v1 = v1_bundle();
    install_bundle(dir, &v1).unwrap();

    let cli_skill = dir.join("vlie-cli/SKILL.md");
    let user_edit = "---\nname: vlie-cli\nvlie-skill-version: 0.0.3\n---\n\n# User edits\n";
    fs::write(&cli_skill, user_edit).unwrap();

    let report = uninstall(dir).unwrap();
    assert!(report.changed());
    assert!(report.manifest_removed);
    assert!(
        report
            .removed
            .contains(&"vlie-cli/references/exit-codes.md".to_owned())
    );
    assert!(report.removed.contains(&"vlie-legacy/SKILL.md".to_owned()));
    assert_eq!(report.skipped, vec!["vlie-cli/SKILL.md".to_owned()]);
    assert_eq!(report.warnings.len(), 1);

    assert_eq!(fs::read_to_string(&cli_skill).unwrap(), user_edit);
    assert!(!dir.join("vlie-legacy").exists());
    assert!(!manifest_path(dir).exists());
    assert!(!dir.join(".vlie-skills.lock").exists());
    assert_eq!(status_bundle(dir, &v1).unwrap(), SkillsStatus::NotInstalled);
}

#[test]
fn status_distinguishes_newer_installed_version_and_same_version_drift() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let v1 = v1_bundle();
    let v2 = v2_bundle();

    install_bundle(dir, &v2).unwrap();

    // Older binary inspecting a newer installed bundle must report `Newer`,
    // never `Outdated` with a false `<` comparison.
    let newer = status_bundle(dir, &v1).unwrap();
    assert_eq!(
        newer,
        SkillsStatus::Newer {
            installed_version: "0.0.4".to_owned(),
            binary_version: "0.0.3".to_owned(),
        }
    );
    assert_eq!(
        newer.to_string(),
        "newer (installed v0.0.4 > binary v0.0.3)"
    );

    // Same version with different content reports same-version drift clearly.
    let v2_drifted = SkillBundle {
        version: "0.0.4",
        files: vec![
            EmbeddedSkillFile {
                path: "vlie-cli/SKILL.md",
                contents: "---\nname: vlie-cli\nvlie-skill-version: 0.0.4\n---\n\n# CLI v2 updated\n",
            },
            EmbeddedSkillFile {
                path: "vlie-mcp/SKILL.md",
                contents: "---\nname: vlie-mcp\n---\n\n# MCP v2\n",
            },
        ],
    };
    let drifted = status_bundle(dir, &v2_drifted).unwrap();
    assert_eq!(
        drifted,
        SkillsStatus::Outdated {
            installed_version: "0.0.4".to_owned(),
            binary_version: "0.0.4".to_owned(),
        }
    );
    assert_eq!(
        drifted.to_string(),
        "outdated (installed v0.0.4 differs from binary v0.0.4)"
    );
}

#[test]
fn confinement_rejects_non_regular_target_and_symlinks() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("skills");
    fs::create_dir_all(&dir).unwrap();

    // A directory at a skill file path must be rejected.
    fs::create_dir_all(dir.join("vlie-cli/SKILL.md")).unwrap();
    assert!(matches!(
        install_bundle(&dir, &v1_bundle()),
        Err(SkillsError::NotRegularFile { .. })
    ));

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;

        let outside = temp.path().join("outside");
        fs::create_dir_all(&outside).unwrap();
        let outside_file = outside.join("SKILL.md");
        fs::write(&outside_file, "outside secret").unwrap();

        // Symlinked skill directory pointing outside `skills/`.
        let dir_sym_parent = temp.path().join("skills-sym-dir");
        fs::create_dir_all(&dir_sym_parent).unwrap();
        symlink(&outside, dir_sym_parent.join("vlie-cli")).unwrap();
        assert!(matches!(
            install_bundle(&dir_sym_parent, &v1_bundle()),
            Err(SkillsError::SymlinkNotAllowed { .. })
        ));
        assert_eq!(fs::read_to_string(&outside_file).unwrap(), "outside secret");

        // Symlinked skill file pointing outside `skills/`.
        let dir_sym_file = temp.path().join("skills-sym-file");
        fs::create_dir_all(dir_sym_file.join("vlie-cli")).unwrap();
        symlink(&outside_file, dir_sym_file.join("vlie-cli/SKILL.md")).unwrap();
        assert!(matches!(
            install_bundle(&dir_sym_file, &v1_bundle()),
            Err(SkillsError::SymlinkNotAllowed { .. })
        ));
        assert_eq!(fs::read_to_string(&outside_file).unwrap(), "outside secret");

        // Symlinked manifest pointing outside `skills/`.
        let dir_sym_manifest = temp.path().join("skills-sym-manifest");
        fs::create_dir_all(&dir_sym_manifest).unwrap();
        symlink(&outside_file, dir_sym_manifest.join(MANIFEST_FILE_NAME)).unwrap();
        assert!(matches!(
            status(&dir_sym_manifest),
            Err(SkillsError::SymlinkNotAllowed { .. })
        ));
    }
}

#[test]
fn overlapping_install_and_update_threads_serialize_cleanly() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().to_path_buf();

    std::thread::scope(|scope| {
        for _ in 0..4 {
            let dir = dir.clone();
            scope.spawn(move || {
                install_bundle(&dir, &v1_bundle()).unwrap();
                update_bundle(&dir, &v2_bundle(), false).unwrap();
            });
        }
    });

    assert_eq!(
        status_bundle(&dir, &v2_bundle()).unwrap(),
        SkillsStatus::Current {
            version: "0.0.4".to_owned(),
        }
    );
}
