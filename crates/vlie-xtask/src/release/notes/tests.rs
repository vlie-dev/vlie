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
