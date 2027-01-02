// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use vlie_project_model::trust::paths::*;

#[test]
fn windows_verbatim_prefix_stripping_and_case_folding_helpers() {
    assert_eq!(
        strip_windows_verbatim_str(r"\\?\C:\Users\dev\repo"),
        r"C:\Users\dev\repo"
    );
    assert_eq!(
        strip_windows_verbatim_str(r"\\?\UNC\server\share\repo"),
        r"\\server\share\repo"
    );
    assert_eq!(
        strip_windows_verbatim_str("/Users/dev/repo"),
        "/Users/dev/repo"
    );

    assert!(paths_equal(
        Path::new("/Users/Alice/Repo"),
        Path::new("/users/alice/repo"),
        true
    ));
    assert!(!paths_equal(
        Path::new("/Users/Alice/Repo"),
        Path::new("/users/alice/repo"),
        false
    ));
    assert!(path_starts_with(
        Path::new("/Users/Alice/Repo/.config/vlie/trust.toml"),
        Path::new("/users/alice/repo"),
        true
    ));
    assert!(!path_starts_with(
        Path::new("/Users/Alice/Repo-other/trust.toml"),
        Path::new("/users/alice/repo"),
        true
    ));
    assert_eq!(flip_ascii_case("AbC12"), Some("aBc12".into()));
    assert_eq!(flip_ascii_case("12345"), None);
}

#[test]
fn iso8601_utc_timestamp_formats_known_dates() {
    assert_eq!(format_unix_seconds_iso8601(0), "1970-01-01T00:00:00Z");
    // 2000-02-29T12:34:56Z (leap year)
    assert_eq!(
        format_unix_seconds_iso8601(951_827_696),
        "2000-02-29T12:34:56Z"
    );
    // 2026-12-19T23:42:12Z
    assert_eq!(
        format_unix_seconds_iso8601(1_797_723_732),
        "2026-12-19T23:42:12Z"
    );
}

#[test]
fn trust_path_observations_reject_unresolved_escape_and_handle_case_aliases() {
    use vlie_project_model::trust::{
        TrustError, has_nested_vcs_root_from, is_nested_under_canonical_from,
        same_canonical_root_from,
    };
    use vlie_test_mocks::MemoryWorkspaceSource;
    let base = std::path::absolute("virtual-trust").unwrap();
    let mut source = MemoryWorkspaceSource::new(&base);
    let root = base.join("Workspace");
    let config = base.join("config");
    source.directory(root.join("child"));
    source.directory(&config);
    source.case_alias(base.join("wORKSPACE"), &root);
    let workspace = normalize_existing_root_from(&source, &root).unwrap();
    assert!(workspace.case_insensitive);
    let numeric = root.join("123");
    source.directory(&numeric);
    assert!(
        normalize_existing_root_from(&source, &numeric)
            .unwrap()
            .case_insensitive
    );
    source.device_at(&numeric, 2);
    assert!(
        !normalize_existing_root_from(&source, &numeric)
            .unwrap()
            .case_insensitive
    );
    source.device_at(&root, 2);
    assert!(
        normalize_existing_root_from(&source, &numeric)
            .unwrap()
            .case_insensitive
    );
    let other = base.join("Other");
    source.directory(&other);
    source.link(base.join("oTHER"), &other);
    assert!(
        !normalize_existing_root_from(&source, &other)
            .unwrap()
            .case_insensitive
    );
    assert!(same_canonical_root_from(
        &source,
        &base.join("wORKSPACE"),
        &root
    ));
    assert!(is_nested_under_canonical_from(
        &source,
        &root.join("child"),
        &root
    ));
    assert!(!has_nested_vcs_root_from(
        &source,
        &root.join("child"),
        &root
    ));
    source.link(root.join("child/.git"), base.join("missing-marker"));
    assert!(has_nested_vcs_root_from(
        &source,
        &root.join("child"),
        &root
    ));
    assert!(has_nested_vcs_root_from(&source, &config, &root));
    assert!(!same_canonical_root_from(&source, &config, &root));
    assert!(normalize_existing_root_from(&source, &root.join("absent")).is_err());
    let removed = normalize_root_for_revoke_from(&source, &root.join("absent/sub")).unwrap();
    assert_eq!(removed.path, root.join("absent/sub"));
    assert!(removed.case_insensitive);

    assert_eq!(
        resolve_trust_file_from(&source, &config, &workspace).unwrap(),
        config.join("trust.toml")
    );
    assert!(matches!(
        resolve_trust_file_from(&source, &root.join("config"), &workspace),
        Err(TrustError::ConfigInsideWorkspace { .. })
    ));
    source.link(base.join("alias"), &root);
    assert!(matches!(
        resolve_trust_file_from(&source, &base.join("alias/config"), &workspace),
        Err(TrustError::ConfigInsideWorkspace { .. })
    ));
    source.link(config.join("trust.toml"), root.join("absent"));
    assert!(matches!(
        resolve_trust_file_from(&source, &config, &workspace),
        Err(TrustError::ConfigInsideWorkspace { .. })
    ));
    assert_eq!(
        resolved_path_from(&source, &base.join("alias/missing")),
        root.join("missing")
    );
    source.link(base.join("loop"), base.join("loop"));
    assert!(normalize_root_for_revoke_from(&source, &base.join("loop")).is_err());
}
