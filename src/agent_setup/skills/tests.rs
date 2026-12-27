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
        approved: None,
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
