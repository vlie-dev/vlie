// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie::daemon::parse_env_path_map;

#[test]
fn parse_env_path_map_splits_entries_and_rejects_non_unicode() {
    use std::ffi::OsStr;

    assert!(parse_env_path_map(None).unwrap().is_empty());
    assert!(parse_env_path_map(Some(OsStr::new(""))).unwrap().is_empty());
    assert_eq!(
        parse_env_path_map(Some(OsStr::new("/a:/b;/c:/d"))).unwrap(),
        vec!["/a:/b".to_owned(), "/c:/d".to_owned()]
    );
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt as _;
        assert_eq!(
            parse_env_path_map(Some(OsStr::from_bytes(&[0xff]))).unwrap_err(),
            "VLIE_PATH_MAP must be Unicode"
        );
    }
}
