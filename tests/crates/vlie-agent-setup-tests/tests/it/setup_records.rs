// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use vlie_agent_setup::agents::{HostEnv, TargetOs};
use vlie_agent_setup::record::{Records, Removal};

const PATH: &str = "/h/mcp.json";

fn removal(records: &Records, current: &str, backup: Option<&str>) -> Removal {
    records.removal(Path::new(PATH), current, "removed".to_owned(), backup)
}

#[test]
fn only_an_unbroken_chain_of_writes_is_reversed() {
    let mut records = Records::default();
    records.wrote(Path::new(PATH), None, "one", false, false);
    records.wrote(Path::new(PATH), Some("one"), "two", true, true);

    let chained = removal(&records, "two", Some("one"));
    assert_eq!(chained.after, None);
    assert!(chained.drop_backup);
    // Edited since, so only the entry goes.
    assert_eq!(
        removal(&records, "edited", None).after.as_deref(),
        Some("removed")
    );

    records.wrote(Path::new(PATH), Some("edited"), "three", true, false);
    assert_eq!(records.render(), None);
}

#[test]
fn an_entry_the_user_added_is_never_recorded_or_its_backup_dropped() {
    let mut records = Records::default();
    records.wrote(Path::new(PATH), Some("manual"), "refreshed", true, true);

    let manual = removal(&records, "refreshed", Some("manual"));

    assert_eq!(manual.after.as_deref(), Some("removed"));
    assert!(!manual.drop_backup);
}

#[test]
fn parse_rejects_malformed_json_and_unsupported_schema_version() {
    assert_eq!(Records::parse(None).unwrap(), Records::default());
    assert!(Records::parse(Some("{not json")).is_err());
    let bad_version = r#"{"schema_version": 99, "configs": {}}"#;
    let err = Records::parse(Some(bad_version)).unwrap_err();
    assert!(err.contains("99"), "unexpected error: {err}");
}

#[test]
fn removal_restores_from_backup_and_falls_back_when_original_unrecoverable() {
    let mut records = Records::default();
    records.wrote(Path::new(PATH), Some("orig-bytes"), "patched", false, true);

    // When unpatched text differs from original, restore from matching `.bak`.
    let restored = removal(&records, "patched", Some("orig-bytes"));
    assert_eq!(restored.after.as_deref(), Some("orig-bytes"));
    assert!(restored.drop_backup);
    assert!(!restored.back_up);

    // When neither unpatched text nor `.bak` matches original, keep only entry removal + backup.
    let fallback = removal(&records, "patched", None);
    assert_eq!(fallback.after.as_deref(), Some("removed"));
    assert!(!fallback.drop_backup);
    assert!(fallback.back_up);
}

#[test]
fn load_missing_and_malformed_record_includes_path() {
    let dir = tempfile::tempdir().unwrap();
    let env = HostEnv::new(TargetOs::Linux, dir.path(), Vec::new());
    assert_eq!(Records::load(&env).unwrap(), Records::default());

    let record_path = Records::path(&env).unwrap();
    std::fs::create_dir_all(record_path.parent().unwrap()).unwrap();
    std::fs::write(&record_path, "{broken").unwrap();
    let err = Records::load(&env).unwrap_err();
    assert!(
        err.contains(&record_path.display().to_string()),
        "expected path in error: {err}"
    );
}

#[test]
fn records_render_and_parse_roundtrip_property() {
    let mut state: u64 = 0x1234_2744_ABCD;
    let mut next = || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        state
    };
    for case in 0..20 {
        let mut records = Records::default();
        let count = 1 + (next() as usize % 5);
        for i in 0..count {
            let path = PathBuf::from(format!("/tmp/case-{case}/cfg-{i}.json"));
            let has_before = (next() & 1) == 0;
            let backed_up = has_before && (next() & 1) == 0;
            let before = has_before.then(|| format!("before-{case}-{i}"));
            let after = format!("after-{case}-{i}");
            records.wrote(&path, before.as_deref(), &after, false, backed_up);
        }
        let rendered = records.render().expect("non-empty records render");
        let parsed = Records::parse(Some(&rendered)).unwrap();
        assert_eq!(parsed, records, "case {case}");
    }
}

#[cfg(any(unix, windows))]
#[test]
fn records_keep_distinct_native_path_identities_across_serialization() {
    use std::ffi::OsString;

    #[cfg(unix)]
    let (a, b) = {
        use std::os::unix::ffi::OsStringExt as _;
        (
            OsString::from_vec(vec![b'a', 0xfe]),
            OsString::from_vec(vec![b'a', 0xff]),
        )
    };
    #[cfg(windows)]
    let (a, b) = {
        use std::os::windows::ffi::OsStringExt as _;
        (
            OsString::from_wide(&[97, 0xd800]),
            OsString::from_wide(&[97, 0xd801]),
        )
    };
    let a = PathBuf::from(a);
    let b = PathBuf::from(b);
    let unicode = PathBuf::from("a\u{fffd}");
    assert_eq!(a.to_string_lossy(), b.to_string_lossy());
    assert_eq!(a.to_string_lossy(), unicode.to_string_lossy());

    let mut records = Records::default();
    records.wrote(&a, None, "first", false, false);
    assert!(!records.contains(&b));
    assert!(!records.contains(&unicode));
    records.wrote(&b, Some("original"), "second", false, true);
    records.wrote(&unicode, None, "third", false, false);
    let text = records.render().unwrap();
    let mut parsed = Records::parse(Some(&text)).unwrap();
    assert_eq!(parsed, records);
    assert!(parsed.matches(&a, Some("first")));
    assert!(!parsed.matches(&a, Some("second")));
    assert!(parsed.matches(&b, Some("second")));
    assert!(parsed.matches(&unicode, Some("third")));
    assert_eq!(
        parsed.removal(&a, "first", "removed".into(), None).after,
        None
    );
    assert_eq!(
        parsed.removal(&b, "second", "removed".into(), Some("original")),
        Removal {
            after: Some("original".into()),
            drop_backup: true,
            back_up: false
        }
    );
    parsed.forget(&a);
    assert!(!parsed.contains(&a));
    assert!(parsed.contains(&b));
    assert!(parsed.contains(&unicode));
}

#[test]
fn legacy_lossy_record_keys_cannot_claim_a_replacement_character_path() {
    let text = r#"{"schema_version":1,"configs":{"a�":{"written":"unknown"}}}"#;
    let records = Records::parse(Some(text)).unwrap();
    assert!(!records.contains(Path::new("a�")));
    assert!(!records.matches(Path::new("a�"), Some("unknown")));
}
