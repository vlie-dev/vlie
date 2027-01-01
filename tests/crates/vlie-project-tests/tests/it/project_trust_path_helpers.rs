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
