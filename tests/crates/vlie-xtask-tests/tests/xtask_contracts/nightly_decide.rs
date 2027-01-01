// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use serde_json::json;

    use vlie_xtask::nightly::decide::*;
    use vlie_xtask::nightly::parts::{self, Failures, MAY_FAIL};

    fn failed(part: &str) -> Failures {
        parts::failures(&json!({ part: {"result": "failure"} }).to_string()).unwrap()
    }

    /// Emptying the list is all that the strict rule needs.
    #[test]
    fn without_a_list_every_failure_stops_the_publication() {
        for part in MAY_FAIL {
            assert_eq!(refusal(&failed(part), MAY_FAIL), None, "{part}");
            assert!(refusal(&failed(part), &[]).is_some(), "{part}");
        }
        assert_eq!(refusal(&Failures::new(), &[]), None);
    }

    #[test]
    fn a_commit_is_published_once() {
        let tag = |name: &str, commit: &str| json!({"ref": format!("refs/tags/{name}"), "object": {"sha": commit}});
        let release = |name: &str, draft: bool| json!({"tag_name": name, "draft": draft});
        let tags = [
            tag("nightly-20261230", "abc"),
            tag("nightly-20261231", "def"),
            tag("nightly-latest", "fed"),
        ];
        let releases = [
            release("nightly-20261230", false),
            release("nightly-20261231", true),
            release("nightly-latest", false),
        ];
        assert_eq!(published("abc", &tags, &releases), Some("nightly-20261230"));
        // A draft, another tag, and a commit without a tag.
        for commit in ["def", "fed", "123"] {
            assert_eq!(published(commit, &tags, &releases), None, "{commit}");
        }
        assert_eq!(published("abc", &tags, &[]), None);
    }
}
