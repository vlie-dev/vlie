// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::cmp::Ordering;

use vlie_agent_setup::skills::*;
use vlie_test_mocks::agent_setup::MemoryStore;

#[test]
fn embedded_bundle_includes_canonical_skills_with_binary_version() {
    let bundle = embedded_bundle();
    assert_eq!(bundle.version, BINARY_VERSION);
    let paths: Vec<&str> = bundle.files.iter().map(|file| file.path).collect();
    assert!(paths.contains(&"vlie-cli/SKILL.md"));
    assert!(paths.contains(&"vlie-cli/references/exit-codes.md"));
    assert!(paths.contains(&"vlie-mcp/SKILL.md"));
    assert!(paths.contains(&"vlie-mcp/references/transactions.md"));

    let expected_line = format!("vlie-skill-version: {BINARY_VERSION}");
    for file in &bundle.files {
        if file.path.ends_with("/SKILL.md") {
            assert!(
                file.contents.lines().any(|line| line == expected_line),
                "{} missing `{expected_line}`",
                file.path
            );
            let stamped = stamp_skill_version(file.path, file.contents, BINARY_VERSION);
            assert_eq!(stamped, file.contents);
        }
    }
}

#[test]
fn stamp_skill_version_updates_existing_or_inserts_frontmatter_field() {
    let with_version = "---\nname: vlie-cli\nvlie-skill-version: 0.0.1\n---\n\n# Body\n";
    assert_eq!(
        stamp_skill_version("vlie-cli/SKILL.md", with_version, "0.0.4"),
        "---\nname: vlie-cli\nvlie-skill-version: 0.0.4\n---\n\n# Body\n"
    );

    let without_version = "---\nname: vlie-cli\n---\n\n# Body\n";
    assert_eq!(
        stamp_skill_version("vlie-cli/SKILL.md", without_version, "0.0.4"),
        "---\nname: vlie-cli\nvlie-skill-version: 0.0.4\n---\n\n# Body\n"
    );

    let reference = "# Exit codes\n\nNo frontmatter here.\n";
    assert_eq!(
        stamp_skill_version("vlie-cli/references/exit-codes.md", reference, "0.0.4"),
        reference
    );
}

#[test]
fn sha256_hex_matches_known_vector() {
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        sha256_hex(b"hello"),
        "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
    );
}

#[test]
fn apply_update_force_replaces_non_utf8_modified_tracked_file() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();

    install(dir).unwrap();
    let skill_path = dir.join("vlie-cli/SKILL.md");
    std::fs::write(&skill_path, [0xff, 0xfe, b'\n', 0x80]).unwrap();

    let preview = preview_update(dir, true, &["cursor"]).unwrap();
    assert!(preview.written.contains(&"vlie-cli/SKILL.md".to_owned()));

    let applied = apply_update(dir, true, &["cursor"], &preview).unwrap();
    assert!(applied.written.contains(&"vlie-cli/SKILL.md".to_owned()));
    assert!(matches!(status(dir).unwrap(), SkillsStatus::Current { .. }));
}

#[test]
fn apply_update_force_rejects_non_utf8_edit_between_preview_and_apply() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();

    install(dir).unwrap();
    let skill_path = dir.join("vlie-cli/SKILL.md");
    std::fs::write(&skill_path, b"user \xff one\n").unwrap();

    let preview = preview_update(dir, true, &["cursor"]).unwrap();
    // Mutate to different non-UTF-8 bytes that have the same lossy UTF-8 text.
    std::fs::write(&skill_path, b"user \xfe one\n").unwrap();

    let err = apply_update(dir, true, &["cursor"], &preview).unwrap_err();
    assert!(matches!(err, SkillsError::Conflict { .. }));
    assert_eq!(std::fs::read(&skill_path).unwrap(), b"user \xfe one\n");
}

#[test]
fn preview_and_apply_detect_conflicts_and_manage_shared_owners() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();

    let preview = preview_update(dir, false, &["zed", "cursor"]).unwrap();
    apply_update(dir, false, &["zed", "cursor"], &preview).unwrap();

    // Release one owner: skills stay installed for the remaining owner.
    let release_one = preview_uninstall(dir, Some(&["zed"])).unwrap();
    assert_eq!(release_one.owners_left, vec!["cursor".to_owned()]);
    assert!(!release_one.changes.is_empty());
    apply_uninstall(dir, Some(&["zed"]), &release_one).unwrap();
    assert!(dir.join("vlie-cli/SKILL.md").is_file());

    // Preview uninstall of the last owner, then mutate on disk -> Conflict.
    let release_last = preview_uninstall(dir, Some(&["cursor"])).unwrap();
    assert!(release_last.owners_left.is_empty());
    std::fs::write(dir.join("vlie-cli/SKILL.md"), "edited after preview\n").unwrap();
    let conflict = apply_uninstall(dir, Some(&["cursor"]), &release_last).unwrap_err();
    assert!(matches!(conflict, SkillsError::Conflict { .. }));
}

#[test]
fn stamp_skill_version_handles_empty_unclosed_and_empty_frontmatter() {
    assert_eq!(stamp_skill_version("SKILL.md", "", "1.0.0"), "");
    let unclosed = "---\nname: vlie-cli\n";
    assert_eq!(stamp_skill_version("SKILL.md", unclosed, "1.0.0"), unclosed);
    let empty_fm = "---\n---\nBody\n";
    assert_eq!(
        stamp_skill_version("SKILL.md", empty_fm, "1.0.0"),
        "---\nvlie-skill-version: 1.0.0\n---\nBody\n"
    );
}

#[test]
fn uninstall_preserves_stable_lock_identity() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    install(dir).unwrap();
    let path = dir.join(LOCK_FILE_NAME);
    let original = same_file::Handle::from_path(&path).unwrap();

    uninstall(dir).unwrap();
    assert_eq!(same_file::Handle::from_path(&path).unwrap(), original);
    assert_eq!(status(dir).unwrap(), SkillsStatus::NotInstalled);

    install(dir).unwrap();
    assert_eq!(same_file::Handle::from_path(&path).unwrap(), original);

    let preview = preview_uninstall(dir, None).unwrap();
    apply_uninstall(dir, None, &preview).unwrap();
    assert_eq!(same_file::Handle::from_path(&path).unwrap(), original);
}

#[test]
fn non_directory_skills_root_returns_io_error() {
    let temp = tempfile::tempdir().unwrap();
    let file_path = temp.path().join("not-a-dir");
    std::fs::write(&file_path, "plain file\n").unwrap();

    let err = install(&file_path).unwrap_err();
    assert!(matches!(err, SkillsError::Io { .. }));
}

// The installed manifest is the public boundary where skill path validity
// and version precedence affect behavior.
fn validate_relative_path(path: &str) -> Result<(), SkillsError> {
    let store = MemoryStore::default();
    let installation = SkillInstallation::new(&store);
    let bundle = SkillBundle {
        version: "1.0.0",
        files: vec![EmbeddedSkillFile {
            path,
            contents: "reference",
        }],
    };
    installation.preview_update(&bundle, false, &[]).map(|_| ())
}

fn compare_versions(installed: &str, binary: &str) -> Ordering {
    let store = MemoryStore::default();
    let installation = SkillInstallation::new(&store);
    // An empty bundle isolates version comparison from content differences.
    installation
        .install(&SkillBundle {
            version: installed,
            files: Vec::new(),
        })
        .unwrap();
    match installation
        .status(&SkillBundle {
            version: binary,
            files: Vec::new(),
        })
        .unwrap()
    {
        SkillsStatus::Outdated { .. } => Ordering::Less,
        SkillsStatus::Current { .. } => Ordering::Equal,
        SkillsStatus::Newer { .. } => Ordering::Greater,
        other => panic!("unexpected status: {other:?}"),
    }
}

#[test]
fn validate_relative_path_rejects_traversal_reserved_and_metadata_paths() {
    assert!(validate_relative_path("vlie-cli/SKILL.md").is_ok());
    assert!(validate_relative_path("vlie-cli/references/exit-codes.md").is_ok());
    for bad in [
        "",
        ".vlie-skills.manifest.json",
        ".vlie-skills.lock",
        "/etc/passwd",
        "../outside.md",
        "vlie-cli/../escape.md",
        "vlie-cli/./SKILL.md",
        "vlie-cli\\SKILL.md",
        "vlie-cli/",
        "vlie-cli//SKILL.md",
        "C:vlie-cli/SKILL.md",
        "vlie-cli/CON.md",
        "vlie-cli/nul",
        "vlie-cli/SKILL.md ",
        "vlie-cli/SKILL.md.",
    ] {
        assert!(
            validate_relative_path(bad).is_err(),
            "expected `{bad}` to be rejected"
        );
    }
}

#[test]
fn compare_versions_follows_semver_precedence() {
    assert_eq!(compare_versions("0.0.3", "0.0.4"), Ordering::Less);
    assert_eq!(compare_versions("0.0.4", "0.0.3"), Ordering::Greater);
    assert_eq!(compare_versions("0.0.3-pre-alpha", "0.0.3"), Ordering::Less);
    assert_eq!(
        compare_versions("0.0.3", "0.0.3-pre-alpha"),
        Ordering::Greater
    );
    assert_eq!(
        compare_versions("0.0.3-alpha.2", "0.0.3-alpha.10"),
        Ordering::Less
    );
    assert_eq!(
        compare_versions("0.0.3+build1", "0.0.3+build2"),
        Ordering::Equal
    );
}

#[test]
fn validate_relative_path_property_accepts_safe_and_rejects_unsafe_paths() {
    let mut state: u64 = 0xCAFE_2744_0001;
    let mut next = || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        state
    };
    let chars = b"abcdefghijklmnopqrstuvwxyz0123456789_-";
    for _ in 0..40 {
        let depth = 1 + (next() as usize % 3);
        let mut parts = Vec::with_capacity(depth);
        for _ in 0..depth {
            let len = 2 + (next() as usize % 8);
            let mut seg = String::with_capacity(len);
            for _ in 0..len {
                seg.push(chars[next() as usize % chars.len()] as char);
            }
            parts.push(seg);
        }
        let safe = format!("{}.md", parts.join("/"));
        assert!(validate_relative_path(&safe).is_ok(), "safe: {safe}");
        for unsafe_variant in [
            format!("/{safe}"),
            format!("../{safe}"),
            format!("{safe}/"),
            format!("{safe}."),
            format!("{safe} "),
            format!("dir\\{safe}"),
            format!("C:{safe}"),
        ] {
            assert!(
                validate_relative_path(&unsafe_variant).is_err(),
                "unsafe: {unsafe_variant}"
            );
        }
    }
}

#[test]
fn compare_versions_property_satisfies_total_order_and_ignores_build_metadata() {
    let versions = [
        "0.0.1-alpha",
        "0.0.1-alpha.1",
        "0.0.1-alpha.2",
        "0.0.1-alpha.10",
        "0.0.1-alpha.beta",
        "0.0.1-beta",
        "0.0.1",
        "0.1.0-1",
        "0.1.0-rc.1",
        "0.1.0",
        "1.0.0",
    ];
    for (i, a) in versions.iter().enumerate() {
        assert_eq!(compare_versions(a, a), Ordering::Equal, "reflexive: {a}");
        assert_eq!(
            compare_versions(&format!("{a}+build.1"), &format!("{a}+build.99")),
            Ordering::Equal,
            "build metadata: {a}"
        );
        for (j, b) in versions.iter().enumerate() {
            let expected = i.cmp(&j);
            assert_eq!(compare_versions(a, b), expected, "{a} vs {b}");
            assert_eq!(
                compare_versions(b, a),
                expected.reverse(),
                "antisymmetry {b} vs {a}"
            );
        }
    }
}

#[test]
fn compare_versions_handles_prerelease_lengths_types_and_lexical_fallback() {
    assert_eq!(compare_versions("1.0.0-1", "1.0.0-alpha"), Ordering::Less);
    assert_eq!(
        compare_versions("1.0.0-alpha", "1.0.0-1"),
        Ordering::Greater
    );
    assert_eq!(
        compare_versions("1.0.0-alpha", "1.0.0-alpha.1"),
        Ordering::Less
    );
    assert_eq!(
        compare_versions("1.0.0-alpha.1", "1.0.0-alpha"),
        Ordering::Greater
    );
    assert_eq!(compare_versions("custom-a", "custom-b"), Ordering::Less);
    assert_eq!(
        compare_versions("1.0.0-99999999999999999999", "1.0.0-100000000000000000000"),
        Ordering::Less
    );
    assert_eq!(
        compare_versions("1.0.0-18446744073709551616", "1.0.0-0alpha"),
        Ordering::Less
    );
    assert_eq!(compare_versions("1.0.0-01", "1.0.0-1"), Ordering::Less);
}

#[test]
fn malformed_manifest_version_does_not_hide_locally_modified_files() {
    let store = MemoryStore::default();
    let installation = SkillInstallation::new(&store);
    let file = EmbeddedSkillFile {
        path: "skill/body.md",
        contents: "contents",
    };
    installation
        .install(&SkillBundle {
            version: "custom-z",
            files: vec![file],
        })
        .unwrap();
    let bundle = SkillBundle {
        version: "custom-a",
        files: vec![file],
    };
    assert_eq!(
        installation.status(&bundle).unwrap(),
        SkillsStatus::Newer {
            installed_version: "custom-z".to_owned(),
            binary_version: "custom-a".to_owned()
        }
    );
    store.set_file(file.path, b"modified");
    assert_eq!(
        installation.status(&bundle).unwrap(),
        SkillsStatus::Modified {
            installed_version: "custom-z".to_owned(),
            binary_version: "custom-a".to_owned(),
            modified_files: vec![file.path.to_owned()]
        }
    );
}

#[test]
fn failed_second_skill_creation_checkpoints_only_completed_changes() {
    let store = MemoryStore::default();
    let installation = SkillInstallation::new(&store);
    let bundle = SkillBundle {
        version: "1.0.0",
        files: vec![
            EmbeddedSkillFile {
                path: "skill/first.md",
                contents: "first",
            },
            EmbeddedSkillFile {
                path: "skill/second.md",
                contents: "second",
            },
        ],
    };
    store.fail_create("skill/second.md");
    assert!(matches!(
        installation.install(&bundle),
        Err(SkillsError::Io { .. })
    ));
    let manifest: SkillsManifest =
        serde_json::from_slice(&store.manifest().unwrap().unwrap()).unwrap();
    assert_eq!(
        manifest
            .files
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["skill/first.md"]
    );
    assert_eq!(
        manifest.files["skill/first.md"].sha256,
        sha256_hex(b"first")
    );
    assert_eq!(store.read("skill/second.md").unwrap(), None);
    let report = installation.install(&bundle).unwrap();
    assert_eq!(report.written, ["skill/second.md"]);
    assert_eq!(report.unchanged, ["skill/first.md"]);
    assert_eq!(
        installation.status(&bundle).unwrap(),
        SkillsStatus::Current {
            version: "1.0.0".into()
        }
    );
}

#[test]
fn in_memory_update_and_uninstall_preserve_unmanaged_and_modified_files() {
    let store = MemoryStore::default();
    let installation = SkillInstallation::new(&store);
    let original = EmbeddedSkillFile {
        path: "skill/old.md",
        contents: "old",
    };
    let retained = EmbeddedSkillFile {
        path: "skill/retained.md",
        contents: "retained",
    };
    let untracked = EmbeddedSkillFile {
        path: "skill/untracked.md",
        contents: "owned by caller",
    };
    let first = SkillBundle {
        version: "1.0.0",
        files: vec![original, retained, untracked],
    };
    store.set_file(untracked.path, untracked.contents.as_bytes());
    let report = installation.install(&first).unwrap();
    assert_eq!(report.written, [original.path, retained.path]);
    assert_eq!(report.skipped, [untracked.path]);
    let second = SkillBundle {
        version: "2.0.0",
        files: vec![retained, untracked],
    };
    store.set_file(retained.path, b"user edit");
    let preview = installation
        .preview_update(&second, false, &["one", "two"])
        .unwrap();
    assert_eq!(preview.removed, [original.path]);
    assert_eq!(preview.skipped, [retained.path, untracked.path]);
    assert_eq!(
        store.read(original.path).unwrap().as_deref(),
        Some(b"old".as_slice())
    );
    installation
        .apply_update(&second, false, &["one", "two"], &preview)
        .unwrap();
    assert_eq!(store.read(original.path).unwrap(), None);
    let release_one = installation.preview_uninstall(Some(&["one"])).unwrap();
    assert_eq!(release_one.owners_left, ["two"]);
    installation
        .apply_uninstall(Some(&["one"]), &release_one)
        .unwrap();
    let release_two = installation.preview_uninstall(Some(&["two"])).unwrap();
    assert!(release_two.owners_left.is_empty());
    assert_eq!(release_two.skipped, [retained.path]);
    installation
        .apply_uninstall(Some(&["two"]), &release_two)
        .unwrap();
    assert_eq!(
        store.read(retained.path).unwrap().as_deref(),
        Some(b"user edit".as_slice())
    );
    assert_eq!(
        store.read(untracked.path).unwrap().as_deref(),
        Some(untracked.contents.as_bytes())
    );
    assert_eq!(store.manifest().unwrap(), None);
}

#[test]
fn approved_skill_update_propagates_post_write_read_errors() {
    let store = MemoryStore::default();
    let installation = SkillInstallation::new(&store);
    let path = "skill/references/body.md";
    let original = SkillBundle {
        version: "1.0.0",
        files: vec![EmbeddedSkillFile {
            path,
            contents: "old",
        }],
    };
    let next = SkillBundle {
        version: "2.0.0",
        files: vec![EmbeddedSkillFile {
            path,
            contents: "new",
        }],
    };
    installation.install(&original).unwrap();
    let preview = installation.preview_update(&next, false, &[]).unwrap();
    let mut native = store.root().to_path_buf();
    native.extend(path.split('/'));
    assert!(
        preview
            .changes
            .iter()
            .any(|change| change.path.as_os_str() == native.as_os_str())
    );
    store.fail_read_after_replace(path);
    let error = installation
        .apply_update(&next, false, &[], &preview)
        .unwrap_err();
    assert!(matches!(error, SkillsError::Io { path, .. } if path == native));
    assert_eq!(
        store.read(path).unwrap().as_deref(),
        Some(b"new".as_slice())
    );
}

#[test]
fn uninstall_keeps_file_created_after_absence_was_observed() {
    let store = MemoryStore::default();
    let installation = SkillInstallation::new(&store);
    let path = "skill/body.md";
    let bundle = SkillBundle {
        version: "1.0.0",
        files: vec![EmbeddedSkillFile {
            path,
            contents: "old",
        }],
    };
    installation.install(&bundle).unwrap();
    store.remove(path, None).unwrap();
    store.replace_after_read(path, b"new user file");
    installation.uninstall().unwrap();
    assert_eq!(
        store.read(path).unwrap().as_deref(),
        Some(b"new user file".as_slice())
    );
}

#[test]
fn uninstall_prunes_empty_parents_of_missing_tracked_file() {
    let dir = tempfile::tempdir().unwrap();
    let bundle = SkillBundle {
        version: "1.0.0",
        files: vec![EmbeddedSkillFile {
            path: "skill/references/body.md",
            contents: "old",
        }],
    };
    install_bundle(dir.path(), &bundle).unwrap();
    std::fs::remove_file(dir.path().join("skill/references/body.md")).unwrap();
    uninstall(dir.path()).unwrap();
    assert!(!dir.path().join("skill").exists());
    assert!(dir.path().join(LOCK_FILE_NAME).is_file());
}

#[test]
fn update_prunes_empty_parents_of_missing_obsolete_file() {
    let dir = tempfile::tempdir().unwrap();
    let retained = EmbeddedSkillFile {
        path: "current/body.md",
        contents: "current",
    };
    let old = SkillBundle {
        version: "1.0.0",
        files: vec![
            retained,
            EmbeddedSkillFile {
                path: "obsolete/references/body.md",
                contents: "old",
            },
        ],
    };
    let new = SkillBundle {
        version: "2.0.0",
        files: vec![retained],
    };
    install_bundle(dir.path(), &old).unwrap();
    std::fs::remove_file(dir.path().join("obsolete/references/body.md")).unwrap();
    let preview = preview_bundle_update(dir.path(), &new, false, &[]).unwrap();
    assert!(dir.path().join("obsolete/references").is_dir());
    apply_bundle_update(dir.path(), &new, false, &[], &preview).unwrap();
    assert!(!dir.path().join("obsolete").exists());
    assert_eq!(
        std::fs::read_to_string(dir.path().join(retained.path)).unwrap(),
        retained.contents
    );
    let manifest = read_manifest(dir.path()).unwrap().unwrap();
    assert_eq!(
        manifest
            .files
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        [retained.path]
    );
}
