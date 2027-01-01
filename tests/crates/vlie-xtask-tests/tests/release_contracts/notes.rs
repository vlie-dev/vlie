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
