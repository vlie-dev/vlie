// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsString;
use vlied::invocation::options;
use vlie::cli::LogFormat;

#[test]
fn foreground_options_are_order_independent_and_reject_duplicates() {
    let _cache = crate::engine_test_cache();
    for args in [
        &["--verbose", "--log-format", "json"][..],
        &["--log-format", "json", "--verbose"],
    ] {
        let mut args = args.iter().copied().map(OsString::from).collect();
        let (listen, verbose, format) = options(&mut args, true).unwrap();
        assert!(listen.is_none());
        assert!(verbose);
        assert_eq!(format, LogFormat::Json);
    }
    for args in [
        &["--verbose", "--verbose"][..],
        &["--log-format", "json", "--log-format", "json"],
        &["--log-format"],
        &["--log-format", "text"],
        &["--listen"],
        &["--allow-root"],
        &["--token-file", "token"],
    ] {
        let mut args = args.iter().copied().map(OsString::from).collect();
        assert!(matches!(options(&mut args, true), Err(2)));
    }
    let mut args = vec![OsString::from("--verbose")];
    assert!(matches!(options(&mut args, false), Err(2)));
}

#[test]
fn options_rejects_duplicate_listen_and_token_file_and_handles_root_flags() {
    let _cache = crate::engine_test_cache();
    for args in [
        &[
            "--listen",
            "tcp://127.0.0.1:0",
            "--listen",
            "tcp://127.0.0.1:1",
        ][..],
        &[
            "--listen",
            "tcp://127.0.0.1:0",
            "--token-file",
            "a",
            "--token-file",
            "b",
        ][..],
        &["--token-root"][..],
        &["--allow-library-root"][..],
    ] {
        let mut args = args.iter().copied().map(OsString::from).collect();
        assert!(matches!(options(&mut args, false), Err(2)), "args rejected");
    }

    let dir = tempfile::tempdir().unwrap();
    let root_str = dir.path().to_str().unwrap();
    let token_path = dir.path().join("token");
    std::fs::write(&token_path, "secret-token\n").unwrap();
    let token_str = token_path.to_str().unwrap();

    // --allow-library-root alone is valid without a listener.
    let mut args = vec![
        OsString::from("--allow-library-root"),
        OsString::from(root_str),
    ];
    let (listen, verbose, format) = options(&mut args, false).unwrap();
    assert!(listen.is_some());
    assert!(!verbose);
    assert_eq!(format, LogFormat::Human);

    // --token-root without a TCP listener fails Listen::new with exit 1.
    let mut args = vec![OsString::from("--token-root"), OsString::from(root_str)];
    assert!(matches!(options(&mut args, false), Err(1)));

    // --token-root + --allow-library-root with a TCP listener and --token-file succeeds.
    let mut args = vec![
        OsString::from("--listen"),
        OsString::from("tcp://127.0.0.1:0"),
        OsString::from("--token-file"),
        OsString::from(token_str),
        OsString::from("--token-root"),
        OsString::from(root_str),
        OsString::from("--allow-library-root"),
        OsString::from(root_str),
    ];
    let (listen, _, _) = options(&mut args, false).unwrap();
    assert!(listen.is_some());
}
