// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_xtask_release::release::macos::*;


#[test]
fn the_secrets_are_all_set_or_none_is() {
    let values = |set: usize| {
        let mut values = [const { String::new() }; 5];
        for value in &mut values[..set] {
            "secret".clone_into(value);
        }
        values
    };
    assert!(secrets(values(0)).unwrap().is_none());
    assert!(secrets(values(5)).unwrap().is_some());
    for some in 1..5 {
        let error = secrets(values(some)).err().unwrap().to_string();
        assert_eq!(
            error,
            format!("only {some} of the 5 Apple signing secrets are set")
        );
    }
}

#[test]
fn the_identity_is_the_one_of_the_team() {
    let found = "Policy: Code Signing\n  \
        1) AAAA \"Developer ID Application: Other (OTHERTEAM)\"\n  \
        2) BBBB \"Apple Development: Vlie (TEAM)\"\n  \
        3) CCCC \"Developer ID Application: Vlie (TEAM)\"\n     \
        3 valid identities found\n";
    assert_eq!(identity(found, "TEAM"), Some("CCCC"));
    assert_eq!(identity(found, "NONE"), None);
    assert_eq!(identity("     0 valid identities found\n", "TEAM"), None);
}

#[test]
fn the_search_list_is_read_without_its_quotes() {
    let text = "    \"/Users/runner/Library/Keychains/login.keychain-db\"\n    \"/a b.keychain\"\n";
    assert_eq!(
        search_list(text),
        [
            "/Users/runner/Library/Keychains/login.keychain-db",
            "/a b.keychain"
        ]
    );
    assert!(search_list("").is_empty());
}

#[test]
fn a_submission_names_its_status_and_id_also_when_rejected() {
    let (status, id) = submission_result(r#"{"status":"Invalid","id":"7"}"#);
    assert_eq!(
        (status.as_deref(), id.as_deref()),
        (Some("Invalid"), Some("7"))
    );
    assert_eq!(submission_result("Error: timeout"), (None, None));
    assert_eq!(submission_result(""), (None, None));
}

#[test]
fn a_signature_needs_the_runtime_the_identity_and_a_timestamp() {
    let details = "Executable=/tmp/vlie\n\
        CodeDirectory v=20500 size=1 flags=0x10000(runtime) hashes=1+2\n\
        Authority=Developer ID Application: Vlie (TEAM)\n\
        Timestamp=1 Jan 2026 at 00:00:00\n";
    check_details(details).unwrap();
    for (part, other) in [
        ("0x10000(runtime)", "0x0(none)"),
        ("Developer ID Application", "Apple Development"),
        ("Timestamp=", "Signed Time="),
    ] {
        assert!(
            check_details(&details.replace(part, other)).is_err(),
            "{part}"
        );
    }
}
