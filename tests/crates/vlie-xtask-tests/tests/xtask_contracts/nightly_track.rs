// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use serde_json::json;
    use vlie_xtask::nightly::parts;
    use vlie_xtask::nightly::track::*;

    #[test]
    fn the_text_holds_only_names_of_jobs() {
        let text = |part: &str| {
            let needs = json!({ part: {"result": "@someone [x](y)"} }).to_string();
            failed_text(
                &parts::failures(&needs).unwrap(),
                "abc",
                "https://example.org/1",
            )
        };
        let guide = text("guide");
        assert!(guide.contains("| `guide` | failed |"), "{guide}");
        assert!(!guide.contains('@'), "{guide}");
        assert!(guide.contains("stops the nightly build"), "{guide}");
        for part in ["oracle", "fuzz"] {
            let text = text(part);
            assert!(text.contains("don't keep the commit"), "{text}");
        }
    }

    #[test]
    fn a_pull_request_with_the_label_is_not_the_issue() {
        let issues = [
            json!({"number": 9}),
            json!({"number": 3, "pull_request": {}}),
            json!({"number": 5}),
        ];
        assert_eq!(open_issues(&issues), [5, 9]);
    }
}
