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
        assert_eq!(open_issues(&issues).unwrap(), [5, 9]);
    }

    fn response(value: &serde_json::Value) -> anyhow::Result<vlie_xtask_core::github::Response> {
        Ok(vlie_xtask_core::github::Response {
            success: true,
            stdout: value.to_string().into_bytes(),
            stderr: Vec::new(),
        })
    }

    #[test]
    fn tracking_a_passing_run_comments_then_closes_each_open_issue_once() {
        use vlie_test_mocks::xtask_github::ScriptedGitHub;
        use vlie_xtask_core::github::GitHub;
        let transport = ScriptedGitHub::new([
            response(
                &json!([[{"number":9}, {"number":5}, {"number":5}, {"number":3,"pull_request":{}}]]),
            ),
            response(&json!({})),
            response(&json!({})),
            response(&json!({})),
            response(&json!({})),
        ]);
        let github = GitHub::with_transport("o/r", &transport);
        assert!(
            track(
                &github,
                r#"{"gate":{"result":"success"},"corpora":{"result":"skipped"}}"#,
                "abc",
                "https://example.org/run",
                || panic!("existing issue")
            )
            .unwrap()
            .is_none()
        );
        let calls = transport.calls();
        for (comment, close, issue) in [(&calls[1], &calls[2], 5), (&calls[3], &calls[4], 9)] {
            assert_eq!(comment.path, format!("repos/o/r/issues/{issue}/comments"));
            assert!(comment.input.as_ref().unwrap().contains("passed."));
            assert_eq!(close.path, format!("repos/o/r/issues/{issue}"));
            assert!(close.input.as_ref().unwrap().contains("completed"));
        }
    }

    #[test]
    fn tracking_failures_updates_the_oldest_issue_or_creates_one_without_retry() {
        use vlie_test_mocks::xtask_github::ScriptedGitHub;
        use vlie_xtask_core::github::{GitHub, Response};
        let needs = r#"{"oracle":{"result":"failure"}}"#;
        let transport = ScriptedGitHub::new([
            response(&json!([[{"number":9},{"number":5}]])),
            response(&json!({})),
        ]);
        let github = GitHub::with_transport("o/r", &transport);
        assert!(
            track(&github, needs, "abc", "url", || panic!("existing issue"))
                .unwrap()
                .unwrap()
                .contains("Issue 5")
        );
        assert_eq!(transport.calls()[1].path, "repos/o/r/issues/5/comments");
        let transport =
            ScriptedGitHub::new([response(&json!([[]])), response(&json!({"number":10}))]);
        let mut label = false;
        assert!(
            track(
                &GitHub::with_transport("o/r", &transport),
                needs,
                "abc",
                "url",
                || {
                    label = true;
                    Ok(())
                }
            )
            .unwrap()
            .unwrap()
            .contains("Issue 10")
        );
        assert!(label);
        assert_eq!(transport.calls()[1].path, "repos/o/r/issues");
        let transport = ScriptedGitHub::new([
            response(&json!([[]])),
            Ok(Response {
                success: false,
                stdout: vec![],
                stderr: b"HTTP 503".to_vec(),
            }),
        ]);
        assert!(
            track(
                &GitHub::with_transport("o/r", &transport),
                needs,
                "abc",
                "url",
                || Ok(())
            )
            .is_err()
        );
        assert_eq!(transport.calls().len(), 2);
        assert!(transport.delays().is_empty());
    }

    #[test]
    fn tracking_does_not_create_an_issue_on_malformed_inventory_or_failed_label() {
        use vlie_test_mocks::xtask_github::ScriptedGitHub;
        use vlie_xtask_core::github::GitHub;
        let transport = ScriptedGitHub::new([response(&json!([[{"title":"broken"}]]))]);
        let github = GitHub::with_transport("o/r", &transport);
        assert!(
            track(
                &github,
                r#"{"oracle":{"result":"failure"}}"#,
                "abc",
                "url",
                || panic!("malformed")
            )
            .is_err()
        );
        assert_eq!(transport.calls().len(), 1);
        let transport = ScriptedGitHub::new([response(&json!([[]]))]);
        let github = GitHub::with_transport("o/r", &transport);
        assert!(
            track(
                &github,
                r#"{"oracle":{"result":"failure"}}"#,
                "abc",
                "url",
                || anyhow::bail!("label refused")
            )
            .is_err()
        );
        assert_eq!(transport.calls().len(), 1);
    }
}
