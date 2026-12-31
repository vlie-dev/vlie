// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::cmp::Ordering;
use std::io;

use super::manifest::validate_relative_path;
use super::status::compare_versions;
use super::*;

fn writing(prune: bool) -> Reconcile<'static> {
    Reconcile {
        force: false,
        prune,
        mode: ApplyMode::Write,
        owners: &[],
        approved_digests: None,
    }
}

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
    let err = reconcile(dir, &v2, writing(true), &mut |target| {
        // Simulate another process replacing the target file after read
        // and before atomic rename.
        let sibling = target.with_extension("concurrent");
        std::fs::write(&sibling, concurrent_edit)?;
        std::fs::rename(&sibling, target)?;
        Ok(())
    })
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
    let err = reconcile(dir, &bundle, writing(false), &mut |_| {
        calls += 1;
        if calls == 2 {
            return Err(io::Error::other("injected disk failure"));
        }
        Ok(())
    })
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

    let preview = reconcile(
        dir,
        &v2,
        Reconcile {
            force: true,
            prune: true,
            mode: ApplyMode::DryRun,
            owners: &[],
            approved_digests: None,
        },
        &mut |_| Ok(()),
    )
    .unwrap();
    assert!(preview.removed.contains(&"vlie-old/SKILL.md".to_owned()));

    std::fs::write(&dropped_path, b"user \xfe one\n").unwrap();
    let err = reconcile(
        dir,
        &v2,
        Reconcile {
            force: true,
            prune: true,
            mode: ApplyMode::Write,
            owners: &[],
            approved_digests: Some(&preview.before_digests),
        },
        &mut |_| Ok(()),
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
    let err = reconcile(
        dir,
        &v2,
        Reconcile {
            force: true,
            prune: true,
            mode: ApplyMode::Write,
            owners: &[],
            approved_digests: None,
        },
        &mut |target| {
            if target == dropped_path {
                let sibling = target.with_extension("concurrent");
                std::fs::write(&sibling, competing)?;
                std::fs::rename(&sibling, target)?;
            }
            Ok(())
        },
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
    let err =
        super::reconcile::remove_installed_with_hook(dir, None, ApplyMode::Write, &mut |target| {
            let sibling = target.with_extension("concurrent");
            std::fs::write(&sibling, competing)?;
            std::fs::rename(&sibling, target)?;
            Ok(())
        })
        .unwrap_err();
    assert!(matches!(err, SkillsError::Conflict { .. }));
    assert_eq!(std::fs::read(&target_path).unwrap(), competing);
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
