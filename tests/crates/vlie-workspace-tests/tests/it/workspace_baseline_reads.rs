// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::{io, path::Path};
use vlie_workspace::baseline::*;

#[test]
fn baseline_reads_regular_utf8_reports_through_vfs() {
    let root = tempfile::tempdir().unwrap();
    let report = root.path().join("baseline.jsonl");
    let record = "{\"file\":\"A.java\",\"code\":\"E\",\"message\":\"café\"}\n";
    std::fs::write(&report, record).unwrap();
    let mut baseline = read_baseline(&report, root.path()).unwrap();
    assert!(baseline.suppress(Path::new("A.java"), "E", "café"));

    let mut invalid = record.as_bytes().to_vec();
    invalid.extend_from_slice(&[0xff, b'\n']);
    std::fs::write(&report, invalid).unwrap();
    let error = read_baseline(&report, root.path()).unwrap_err();
    assert_eq!(error.line, Some(2));
    assert!(matches!(error.source, BaselineCause::Io(ref cause)
        if cause.kind() == io::ErrorKind::InvalidData));

    let error = read_baseline(root.path(), root.path()).unwrap_err();
    assert_eq!(error.line, None);
    assert!(matches!(error.source, BaselineCause::Io(ref cause)
        if cause.kind() == io::ErrorKind::InvalidInput));
}

#[test]
fn baseline_rejects_malformed_records_and_accepts_metadata() {
    let root = tempfile::tempdir().unwrap();
    for text in [
        "no json",
        "{}",
        r#"{"file":"A.java","code":"E"}"#,
        r#"{"file":3,"code":"E","message":"bad"}"#,
    ] {
        let error = parse_baseline(text.as_bytes(), root.path(), Path::new("baseline.jsonl"))
            .unwrap_err();
        assert!(error.to_string().contains("line 1"));
        assert!(std::error::Error::source(&error).is_some());
    }
    let metadata = b"{\"file\":\"A.java\",\"text_source\":\"disk\"}\n{\"skipped_extensions\":[],\"message\":\"skipped\"}\n";
    assert!(
        parse_baseline(&metadata[..], root.path(), Path::new("baseline.jsonl"))
            .unwrap()
            .is_empty()
    );
    assert!(
        parse_baseline(&b""[..], root.path(), Path::new("baseline.jsonl"))
            .unwrap()
            .is_empty()
    );

    // Empty file or code key is rejected.
    for empty_key in [
        r#"{"file":"","code":"E","message":"bad"}"#,
        r#"{"file":"A.java","code":"","message":"bad"}"#,
    ] {
        let err = parse_baseline(
            empty_key.as_bytes(),
            root.path(),
            Path::new("baseline.jsonl"),
        )
        .unwrap_err();
        assert!(matches!(err.source, BaselineCause::EmptyKey), "{err:?}");
    }

    // Partial metadata with extra fields is rejected, while diagnostic with
    // text_source is accepted.
    let partial_meta = r#"{"file":"A.java","text_source":"disk","extra":1}"#;
    assert!(
        parse_baseline(
            partial_meta.as_bytes(),
            root.path(),
            Path::new("baseline.jsonl")
        )
        .is_err()
    );
    let diag_with_source =
        r#"{"file":"A.java","code":"E","message":"bad","text_source":"disk"}"#;
    let mut parsed = parse_baseline(
        diag_with_source.as_bytes(),
        root.path(),
        Path::new("baseline.jsonl"),
    )
    .unwrap();
    assert!(parsed.suppress(Path::new("A.java"), "E", "bad"));
}
