// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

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
fn breaking_commit_goes_under_breaking_heading() {
    let log = "feat(cli)!: drop the old flag\0Refs: #5\x1efix(cli): keep going\0\x1e";
    let drafted = draft(log, "").unwrap();
    assert!(drafted.starts_with("### Breaking\n\n- Drop the old flag (#5)"));
    assert!(drafted.contains("### Fixed\n\n- Keep going"));
    assert!(!drafted.contains("**Breaking:**"));
}

#[test]
fn handwritten_breaking_section_is_kept_apart() {
    let existing = "### Fixed\n\n- Old fix.\n\n### Breaking\n\n- Old break.";
    let drafted = draft("fix(cli): new fix\0\x1e", existing).unwrap();
    assert!(drafted.contains("### Breaking\n\n- Old break."));
    assert!(drafted.contains("### Fixed\n\n- Old fix.\n- New fix"));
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

/// What this checkout declares is complete, so that a change to one file is
/// the only problem of a copy.
#[test]
fn every_file_that_carries_the_version_is_required_to() {
    let root = vlie_xtask_core::workspace::workspace_root().unwrap();
    let v = crate::release::readiness::workspace_version(&root).unwrap();
    let copy = tempfile::tempdir().unwrap();
    let copy_file = |path: &Path| {
        let target = copy.path().join(path.strip_prefix(&root).unwrap());
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::copy(path, target).unwrap();
    };
    for (path, _) in manifests(&root, &v).unwrap() {
        copy_file(&path);
    }
    copy_file(&root.join("Cargo.lock"));
    let changelog = format!("## [{v}] - 2026-12-31\n\nChanges.\n");
    fs::write(copy.path().join("CHANGELOG.md"), changelog).unwrap();
    check(copy.path(), &v).unwrap();

    let numeric = version::numeric(&v);
    let stale = "don't carry the workspace version";
    for (name, text, other, message) in [
        (
            EXTENSION,
            format!("\"vlieVersion\": \"{v}\","),
            String::new(),
            "declares no vlieVersion",
        ),
        (
            EXTENSION,
            format!("\"vlieVersion\": \"{v}\""),
            "\"vlieVersion\": \"0.0.1\"".to_owned(),
            stale,
        ),
        (
            "editors/vscode/package-lock.json",
            "\"packages\": {\n    \"\": {".to_owned(),
            "\"packages\": {\n    \"other\": {".to_owned(),
            "declares no version of its root package",
        ),
        (
            "editors/vscode/package-lock.json",
            format!("\"version\": \"{numeric}\""),
            "\"version\": \"0.0.1\"".to_owned(),
            stale,
        ),
        (
            "Cargo.lock",
            format!("name = \"vlied\"\nversion = \"{v}\""),
            "name = \"vlied\"\nversion = \"0.0.1\"".to_owned(),
            stale,
        ),
    ] {
        let path = copy.path().join(name);
        let original = read_text(&path).unwrap();
        assert!(original.contains(&text), "{name}: {text}");
        fs::write(&path, original.replacen(&text, &other, 1)).unwrap();
        let error = check(copy.path(), &v).unwrap_err().to_string();
        assert!(error.contains(name), "{name}: {error}");
        assert!(error.contains(message), "{message}: {error}");
        fs::write(&path, original).unwrap();
    }
}

#[test]
fn a_lock_file_without_a_workspace_crate_is_refused() {
    let v = Version::new(1, 0, 0);
    let local = "[[package]]\nname = \"vlie\"\nversion = \"1.0.0\"\n";
    let registry = "[[package]]\nname = \"serde\"\nversion = \"2.0.0\"\nsource = \"registry\"\n";
    assert!(lock_carries(&format!("{local}{registry}"), &v).unwrap());
    assert!(!lock_carries(&local.replace("1.0.0", "1.0.0-alpha"), &v).unwrap());
    assert!(lock_carries(registry, &v).is_err());
}

#[test]
fn rejects_invalid_and_noncanonical_frontmatter() {
    for (text, error) in [
        ("# No frontmatter\n", "no YAML frontmatter"),
        ("---\nname: a\n---\n\nBody.\n", "no vlie-skill-version"),
        (
            "---\nname: a\ndescription: [unterminated\nvlie-skill-version: 0.0.1\n---\n",
            "malformed YAML",
        ),
        (
            "---\nname: a\ndescription: \"unterminated\nvlie-skill-version: 0.0.1\n---\n",
            "malformed YAML",
        ),
        (
            "---\nname: a\nvlie-skill-version: 0.0.1\nvlie-skill-version: 0.0.1\n---\n",
            "duplicate vlie-skill-version",
        ),
        (
            "---\nname: a\n\"vlie-skill-version\": 0.0.1\n---\n",
            "unquoted vlie-skill-version",
        ),
        (
            "---\nname: a\n'vlie-skill-version': 0.0.1\n---\n",
            "unquoted vlie-skill-version",
        ),
        (
            "---\nname: a\nvlie-skill-version: >-\n  0.0.1\n---\n",
            "single-line vlie-skill-version",
        ),
        (
            "---\nname: a\nvlie-skill-version:\n  0.0.1\n---\n",
            "single-line vlie-skill-version",
        ),
    ] {
        let result = skill::update(Path::new("skills/a/SKILL.md"), text, "0.0.2-pre-alpha");
        assert!(result.unwrap_err().to_string().contains(error), "{text}");
    }
}

#[test]
fn only_an_entry_that_names_the_same_issue_replaces_a_commit() {
    let log = "fix(cli): new fix\0Refs: #12\x1e";
    let other = draft(log, "### Fixed\n\n- Old fix (#123).").unwrap();
    assert!(other.contains("- New fix (#12)"), "{other}");
    let same = draft(log, "### Fixed\n\n- Old fix (#12).").unwrap();
    assert!(!same.contains("New fix"), "{same}");
}
