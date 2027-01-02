// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_xtask_release::release::notes::*;

#[test]
fn uses_only_tagged_notes() {
    let changelog = "## [Unreleased]\n\nNext\n\n## [0.0.1] - 2026-12-21\n\nFirst.\n\n## Older\n";
    assert_eq!(notes(changelog, "0.0.1").unwrap(), "First.");
    assert!(
        notes(changelog, "0.0.2")
            .unwrap_err()
            .to_string()
            .contains("no release section")
    );
}

#[test]
fn verification_links_run_and_commands() {
    let text = verification(
        "v0.0.2",
        "vlie-dev/vlie",
        "https://github.com/vlie-dev/vlie/actions/runs/9",
    );
    for expected in [
        "(https://github.com/vlie-dev/vlie/actions/runs/9)",
        "https://github.com/vlie-dev/vlie/attestations",
        "gh attestation verify <asset> --repo vlie-dev/vlie --source-ref refs/tags/v0.0.2",
        "tools/verify-release.sh v0.0.2 <directory> vlie-dev/vlie",
    ] {
        assert!(text.contains(expected));
    }
}

#[test]
fn changelog_headings_must_match_the_complete_literal_version() {
    let changelog =
        "## [1.2.30]\nWrong\n## [1x2x3]\nAlso wrong\n## 1.2.3\n### Fixed\n- A fix\n## 1.2.2\nOld\n";
    assert_eq!(notes(changelog, "1.2.3").unwrap(), "### Fixed\n- A fix");
    let empty = notes("## [1.2.3]\n\n## [1.2.2]\nold", "1.2.3").unwrap_err();
    assert!(empty.to_string().contains("empty release section"));
}

const SKILL: &str = "skills/example/SKILL.md";
const VERSION: &str = "0.2.0-alpha";

fn versioned_files() -> vlie_test_mocks::xtask_external::MemoryTree {
    use std::path::Path;
    use vlie_test_mocks::xtask_external::MemoryTree;

    let mut tree = MemoryTree::default();
    for (name, value) in [
        (
            "Cargo.toml",
            "[workspace.package]\nversion = \"0.2.0-alpha\"\n",
        ),
        (
            "Cargo.lock",
            "[[package]]\nname = \"vlie\"\nversion = \"0.2.0-alpha\"\n",
        ),
        ("editors/zed/Cargo.toml", "version = \"0.2.0-alpha\"\n"),
        (
            "editors/zed/Cargo.lock",
            "[[package]]\nname = \"vlie-zed\"\nversion = \"0.2.0-alpha\"\n",
        ),
        ("editors/zed/extension.toml", "version = \"0.2.0-alpha\"\n"),
        (
            "editors/neovim/lua/vlie/version.lua",
            "return '0.2.0-alpha'\n",
        ),
        (
            "editors/vscode/package.json",
            r#"{"version": "0.2.0", "vlieVersion": "0.2.0-alpha", "description": "Vlie. Vlie version 0.2.0-alpha."}"#,
        ),
        (
            "editors/vscode/package-lock.json",
            r#"{"version": "0.2.0", "packages": {"": {"version": "0.2.0"}}}"#,
        ),
        (
            "editors/vim/coc-vlie/package.json",
            r#"{"version": "0.2.0-alpha"}"#,
        ),
        (
            "editors/vim/coc-vlie/package-lock.json",
            r#"{"version": "0.2.0-alpha", "packages": {"": {"version": "0.2.0-alpha"}}}"#,
        ),
        (
            "editors/sublime/package.json",
            r#"{"version": "0.2.0-alpha"}"#,
        ),
        ("grammars/package.json", r#"{"version": "0.2.0-alpha"}"#),
        (
            "grammars/package-lock.json",
            r#"{"version": "0.2.0-alpha", "packages": {"": {"version": "0.2.0-alpha"}}}"#,
        ),
        (
            SKILL,
            "---\nname: example\nvlie-skill-version: 0.2.0-alpha\n---\nBody.\n",
        ),
        ("CHANGELOG.md", "## [0.2.0-alpha]\nA release.\n"),
    ] {
        tree.write(Path::new(name), value);
    }
    tree
}

fn check_versions(tree: &vlie_test_mocks::xtask_external::MemoryTree) -> anyhow::Result<()> {
    use std::path::PathBuf;
    use vlie_xtask_release::release::version::parse;

    check(
        |path| tree.read(path),
        &[PathBuf::from(SKILL)],
        &parse(VERSION)?,
    )
}

#[test]
fn every_versioned_manifest_and_its_release_notes_must_agree() {
    use std::path::Path;

    let tree = versioned_files();
    check_versions(&tree).unwrap();
    for name in [
        "Cargo.toml",
        "Cargo.lock",
        "editors/zed/Cargo.lock",
        "editors/zed/Cargo.toml",
        "editors/zed/extension.toml",
        "editors/neovim/lua/vlie/version.lua",
        "editors/vscode/package.json",
        "editors/vscode/package-lock.json",
        "grammars/package.json",
        "grammars/package-lock.json",
        "editors/sublime/package.json",
        "editors/vim/coc-vlie/package.json",
        "editors/vim/coc-vlie/package-lock.json",
        SKILL,
    ] {
        let mut tree = versioned_files();
        let path = Path::new(name);
        let stale = tree.read(path).unwrap().replace("0.2.0", "0.1.0");
        tree.write(path, stale);
        let error = check_versions(&tree).unwrap_err().to_string();
        assert!(
            error.contains(path.to_str().unwrap())
                || error.contains(path.file_name().unwrap().to_str().unwrap()),
            "{name}: {error}"
        );
    }
    let mut tree = versioned_files();
    tree.write(
        Path::new("Cargo.lock"),
        "[[package]]\nname = \"serde\"\nsource = \"registry+x\"\n",
    );
    assert!(
        check_versions(&tree)
            .unwrap_err()
            .to_string()
            .contains("no crate of the workspace")
    );
    tree.remove(Path::new("Cargo.lock"));
    assert!(
        check_versions(&tree)
            .unwrap_err()
            .to_string()
            .contains("reading Cargo.lock")
    );
    let mut tree = versioned_files();
    tree.write(Path::new("CHANGELOG.md"), "## [Unreleased]\nNew\n");
    assert!(
        check_versions(&tree)
            .unwrap_err()
            .to_string()
            .contains("no release section")
    );
}

#[test]
fn skill_versions_require_a_canonical_single_top_level_entry() {
    use std::path::Path;

    let mut tree = versioned_files();
    let path = Path::new(SKILL);
    for (text, error) in [
        ("# No frontmatter\n", "no YAML frontmatter"),
        ("---\nname: a\n---\nBody.\n", "no vlie-skill-version"),
        (
            "---\nname: a\ndescription: [unterminated\nvlie-skill-version: 0.2.0-alpha\n---\n",
            "malformed YAML",
        ),
        (
            "---\nname: a\ndescription: \"unterminated\nvlie-skill-version: 0.2.0-alpha\n---\n",
            "malformed YAML",
        ),
        (
            "---\nvlie-skill-version: 0.2.0-alpha\nvlie-skill-version: 0.2.0-alpha\n---\n",
            "duplicate vlie-skill-version",
        ),
        (
            "---\n\"vlie-skill-version\": 0.2.0-alpha\n---\n",
            "unquoted vlie-skill-version",
        ),
        (
            "---\n'vlie-skill-version': 0.2.0-alpha\n---\n",
            "unquoted vlie-skill-version",
        ),
        (
            "---\nvlie-skill-version: >-\n  0.2.0-alpha\n---\n",
            "single-line vlie-skill-version",
        ),
        (
            "---\nvlie-skill-version:\n  0.2.0-alpha\n---\n",
            "single-line vlie-skill-version",
        ),
        (
            "---\nvlie-skill-version: [0.2.0-alpha]\n---\n",
            "single-line vlie-skill-version",
        ),
        (
            "---\n\tname: a\nvlie-skill-version: 0.2.0-alpha\n---\n",
            "malformed YAML",
        ),
        (
            "---\ndescription: [wrong}\nvlie-skill-version: 0.2.0-alpha\n---\n",
            "malformed YAML",
        ),
    ] {
        tree.write(path, text);
        assert!(
            check_versions(&tree)
                .unwrap_err()
                .to_string()
                .contains(error),
            "{text}"
        );
    }
    let valid = "---\r\nname: example\r\ndescription: >-\r\n  vlie-skill-version: irrelevant\r\n  [a block scalar]\r\ntags: [a,\r\n  'b''c', {nested: value}]\r\nvlie-skill-version: 0.2.0-alpha\r\n---\r\nBody: vlie-skill-version: old\r\n";
    tree.write(path, valid);
    check_versions(&tree).unwrap();
    tree.write(
        path,
        valid.replace(
            "vlie-skill-version: 0.2.0-alpha",
            "vlie-skill-version: 0.1.0-alpha",
        ),
    );
    assert!(
        check_versions(&tree)
            .unwrap_err()
            .to_string()
            .contains("SKILL.md")
    );
}

mod preparation {
    use super::{versioned_files, *};
    use crate::ports::{ScriptedCommands, output};
    use std::path::Path;
    use vlie_test_mocks::xtask_effects::MemoryFileSystem;
    use vlie_xtask_core::filesystem::{ReadFileSystem, effects::FileSystem};

    const FILES: &[&str] = &[
        "Cargo.toml",
        "Cargo.lock",
        "editors/zed/Cargo.lock",
        "editors/zed/Cargo.toml",
        "editors/zed/extension.toml",
        "editors/neovim/lua/vlie/version.lua",
        "editors/vscode/package.json",
        "editors/vscode/package-lock.json",
        "grammars/package.json",
        "grammars/package-lock.json",
        "editors/sublime/package.json",
        "editors/vim/coc-vlie/package.json",
        "editors/vim/coc-vlie/package-lock.json",
        SKILL,
        "CHANGELOG.md",
    ];

    fn fixture() -> MemoryFileSystem {
        let source = versioned_files();
        let mut files = MemoryFileSystem::default();
        for name in FILES {
            files.put_file(
                Path::new("/repo").join(name),
                source.read(Path::new(name)).unwrap(),
            );
        }
        files.put_file("/repo/CHANGELOG.md", "# Changelog\n\n## [Unreleased]\n\n### Fixed\n\n- Reviewed (#4)\n\n## [0.2.0-alpha]\nOld\n");
        files
    }

    fn args(apply: bool) -> Prepare {
        Prepare {
            apply,
            next: Bump::Patch,
            version: None,
            channel: Some(Channel::PreRelease),
        }
    }

    fn prepare(
        files: &mut MemoryFileSystem,
        commands: &mut ScriptedCommands,
        args: &Prepare,
    ) -> anyhow::Result<String> {
        prepare_with(
            files,
            commands,
            Path::new("/repo"),
            args,
            "2027-01-02".parse().unwrap(),
        )
    }

    #[test]
    fn draft_orders_sections_retains_reviewed_notes_and_filters_references() {
        let mut files = fixture();
        let log = "feat(cli): new command\0Refs: #11 #11 #12\x1e\nfix(cli): duplicate\0Refs: #4\x1e\nperf(cli): faster\0\x1e\nrefactor(cli)!: api change\0\x1e\ndocs(cli): docs\0\x1e\nfix(cli): other repair (#44)\0Refs: #44\x1e";
        let mut commands = ScriptedCommands::new([
            output(0, "v0.2.0-alpha\n", ""),
            output(0, "", ""),
            output(0, log, ""),
        ]);
        let text = prepare(&mut files, &mut commands, &args(false)).unwrap();
        assert_eq!(
            text,
            "## [0.2.1-alpha] - 2027-01-02\n\n### Breaking\n\n- Api change\n\n### Added\n\n- New command (#11, #12)\n\n### Changed\n\n- Faster\n\n### Fixed\n\n- Reviewed (#4)\n- Other repair (#44)"
        );
        assert_eq!(
            commands.calls()[1].args,
            ["merge-base", "--is-ancestor", "v0.2.0-alpha", "HEAD"]
        );
        assert!(
            commands.calls()[2]
                .args
                .contains(&"v0.2.0-alpha..HEAD".into())
        );
        assert!(
            files
                .read_text(Path::new("/repo/CHANGELOG.md"))
                .unwrap()
                .contains("Reviewed")
        );
    }

    #[test]
    fn prep_without_a_tag_uses_reviewed_changes_and_checks_version_policy() {
        let mut files = fixture();
        let mut commands = ScriptedCommands::new([output(0, "", "")]);
        assert!(
            prepare(&mut files, &mut commands, &args(false))
                .unwrap()
                .starts_with("## [0.0.1-pre-alpha]")
        );
        assert_eq!(commands.calls().len(), 1);
        for (next, version, channel) in [
            (Bump::Major, None, Channel::PreRelease),
            (Bump::Patch, Some("0.2.0"), Channel::Release),
            (Bump::Patch, Some("0.2.1"), Channel::Release),
            (Bump::Patch, Some("0.2.1-alpha"), Channel::Release),
            (Bump::Patch, Some("0.1.1-alpha"), Channel::PreRelease),
        ] {
            let mut commands = ScriptedCommands::new([output(0, "v0.2.0-alpha", "")]);
            let bad = Prepare {
                apply: false,
                next,
                version: version.map(str::to_owned),
                channel: Some(channel),
            };
            assert!(prepare(&mut files, &mut commands, &bad).is_err());
            assert_eq!(commands.calls().len(), 1);
        }
        assert!(notes("## [1.2.3]\r\n\r\nA\r\n", "1.2.3").is_ok());
        assert!(notes("## [1.2.3]\nA\n## [1.2.3]\nB", "1.2.3").is_err());
    }

    #[test]
    fn preparation_checks_cleanliness_stamps_every_file_and_rolls_back_if_cargo_fails() {
        for code in [0, 1] {
            let mut files = fixture();
            let old = FILES
                .iter()
                .map(|name| files.read_bytes(&Path::new("/repo").join(name)).unwrap())
                .collect::<Vec<_>>();
            let mut commands = ScriptedCommands::new([
                output(0, "v0.2.0-alpha", ""),
                output(0, "", ""),
                output(0, "", ""),
                output(0, "", ""),
                output(code, "", "cargo"),
            ]);
            let result = prepare(&mut files, &mut commands, &args(true));
            assert_eq!(result.is_err(), code != 0);
            assert_eq!(
                commands.calls()[4].args,
                ["update", "--workspace", "--offline"]
            );
            for (name, old) in FILES.iter().zip(old) {
                let bytes = files.read_bytes(&Path::new("/repo").join(name)).unwrap();
                if code != 0 || *name == "Cargo.lock" {
                    assert_eq!(bytes, old, "{name}");
                } else {
                    assert!(
                        String::from_utf8_lossy(&bytes).contains(
                            if name.starts_with("editors/vscode/") {
                                "0.2.1"
                            } else {
                                "0.2.1-alpha"
                            }
                        ),
                        "{name}"
                    );
                }
            }
        }
        let mut files = fixture();
        let mut commands = ScriptedCommands::new([
            output(0, "v0.2.0-alpha", ""),
            output(0, "", ""),
            output(0, "", ""),
            output(0, " M Cargo.toml", ""),
        ]);
        assert!(
            prepare(&mut files, &mut commands, &args(true))
                .unwrap_err()
                .to_string()
                .contains("clean working tree")
        );
        assert_eq!(commands.calls().len(), 4);
        assert!(
            files
                .read_text(Path::new("/repo/Cargo.toml"))
                .unwrap()
                .contains("0.2.0-alpha")
        );
    }

    #[test]
    fn preparation_allows_missing_lock_and_restores_absence_on_failed_cargo_update() {
        use std::io::ErrorKind;

        let lock = Path::new("/repo/Cargo.lock");
        let manifest = Path::new("/repo/Cargo.toml");
        for code in [0, 1] {
            let mut files = fixture();
            files.remove_file(lock).unwrap();
            let original = files.read_text(manifest).unwrap();
            let mut commands = ScriptedCommands::new([
                output(0, "v0.2.0-alpha", ""),
                output(0, "", ""),
                output(0, "", ""),
                output(0, "", ""),
                output(code, "", "cargo"),
            ]);
            let result = prepare(&mut files, &mut commands, &args(true));
            assert_eq!(
                commands.calls()[4].args,
                ["update", "--workspace", "--offline"]
            );
            if code == 0 {
                assert!(result.unwrap().contains("Prepared 0.2.1-alpha"));
                assert!(files.read_text(manifest).unwrap().contains("0.2.1-alpha"));
            } else {
                assert!(
                    result
                        .unwrap_err()
                        .to_string()
                        .contains("cargo update failed")
                );
                assert_eq!(files.read_text(manifest).unwrap(), original);
            }
            assert_eq!(
                files.entry_kind(lock).unwrap_err().kind(),
                ErrorKind::NotFound
            );
        }
    }

    #[test]
    fn preparation_rejects_nonregular_or_unreadable_lock_before_writing() {
        use std::io::ErrorKind;
        use vlie_test_mocks::xtask_effects::FileOperation;
        use vlie_xtask_core::filesystem::effects::EntryKind;

        let lock = Path::new("/repo/Cargo.lock");
        let manifest = Path::new("/repo/Cargo.toml");
        for kind in [EntryKind::Directory, EntryKind::Symlink, EntryKind::File] {
            let mut files = fixture();
            match kind {
                EntryKind::Directory => {
                    files.remove_file(lock).unwrap();
                    files.put_directory(lock);
                }
                EntryKind::Symlink => files.put_symlink(lock, "missing-lock"),
                EntryKind::File => {
                    files.set_failure(FileOperation::Read, lock, ErrorKind::PermissionDenied);
                }
                EntryKind::Other => unreachable!(),
            }
            let original = files.read_text(manifest).unwrap();
            let mut commands = ScriptedCommands::new([
                output(0, "v0.2.0-alpha", ""),
                output(0, "", ""),
                output(0, "", ""),
                output(0, "", ""),
            ]);
            let error = prepare(&mut files, &mut commands, &args(true)).unwrap_err();
            assert!(error.to_string().contains("Cargo.lock"), "{error}");
            assert_eq!(commands.calls().len(), 4);
            assert_eq!(files.entry_kind(lock).unwrap(), kind);
            assert_eq!(files.read_text(manifest).unwrap(), original);
        }
    }
}
