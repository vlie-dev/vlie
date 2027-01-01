// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use serde_json::json;

    use serde_json::Value;
    use std::fs;
    use vlie_xtask_core::workspace::workspace_root;
    use vlie_xtask_release::release::readiness::*;

    fn run(id: u64, event: &str, branch: &str, commit: &str, conclusion: &str) -> Value {
        json!({
            "id": id, "event": event, "head_branch": branch, "head_sha": commit,
            "conclusion": conclusion,
        })
    }

    #[test]
    fn ci_counts_from_the_queue_a_push_and_by_hand_on_the_same_commit() {
        let runs = json!({"workflow_runs": [
            run(1, "push", "main", "a", "success"),
            run(2, "merge_group", "gh-readonly-queue/main/pr-1", "a", "success"),
            run(3, "workflow_dispatch", "main", "a", "success"),
            run(4, "workflow_dispatch", "topic", "a", "success"),
            run(5, "pull_request", "topic", "a", "success"),
            run(6, "workflow_dispatch", "main", "b", "success"),
            run(7, "workflow_dispatch", "main", "a", "failure"),
        ]});
        assert_eq!(
            ci_candidates(&runs, "a"),
            [(3, true), (1, false), (2, false)]
        );
        assert!(ci_candidates(&json!({}), "a").is_empty());
    }

    #[test]
    fn a_run_that_skipped_the_rust_gate_is_not_full() {
        let job = |name: &str, conclusion: &str| json!({"name": name, "conclusion": conclusion});
        let full = [
            job("Code checks / Clippy", "success"),
            job("Tests / vlie-hir-queries", "success"),
            job("Parallel determinism / HikariCP", "success"),
            job("Grammars", "skipped"),
        ];
        assert!(ran_full_gate(&full));
        // What the queue reports for a change of a workflow alone.
        let partial = [
            job("Code checks", "skipped"),
            job("Tests", "skipped"),
            job("CI", "success"),
        ];
        assert!(!ran_full_gate(&partial));
        assert!(!ran_full_gate(&full[..1]));
        assert!(!ran_full_gate(&full[..2]));
        assert!(!ran_full_gate(&[
            job("Code checks and more", "success"),
            job("Tests / vlie-hir-queries", "success"),
            job("Parallel determinism / HikariCP", "success"),
        ]));
    }

    /// The gate is recognized by the names that `ci.yml` gives its jobs.
    #[test]
    fn ci_has_the_jobs_of_the_full_gate() {
        let root = workspace_root().unwrap();
        let text = fs::read_to_string(root.join(".github/workflows/ci.yml")).unwrap();
        let ci: Value = oneyaml::from_str(&text).unwrap();
        let names: Vec<_> = ci["jobs"]
            .as_object()
            .unwrap()
            .values()
            .filter_map(|job| job["name"].as_str())
            .collect();
        for gate in FULL_GATE {
            assert!(names.contains(&gate), "{gate}: {names:?}");
        }
    }

    #[test]
    fn a_verified_tag_object_counts_for_its_own_name_and_commit() {
        let signed = json!({
            "tag": "v1.0.0",
            "object": {"type": "commit", "sha": "a"},
            "verification": {"verified": true},
        });
        check_signed_tag(&signed, "v1.0.0", "a").unwrap();
        for (field, value, message) in [
            (
                "/verification/verified",
                json!(false),
                "no verified signature",
            ),
            (
                "/verification/verified",
                json!("true"),
                "no verified signature",
            ),
            ("/tag", json!("v0.9.0"), "signed as tag 'v0.9.0'"),
            ("/tag", Value::Null, "signed as tag ''"),
            // A tag of a tag, whose signature covers no commit.
            ("/object/type", json!("tag"), "of type 'tag'"),
            ("/object/type", json!("tree"), "of type 'tree'"),
            ("/object/type", Value::Null, "of type ''"),
            ("/object/sha", json!("b"), "the tag of commit 'b'"),
            ("/object/sha", Value::Null, "the tag of commit ''"),
        ] {
            let mut other = signed.clone();
            *other.pointer_mut(field).unwrap() = value;
            let error = check_signed_tag(&other, "v1.0.0", "a").unwrap_err();
            assert!(error.to_string().contains(message), "{field}: {error}");
        }
    }

    #[test]
    fn only_a_passed_preparation_of_the_commit_unlocks_a_tag() {
        let runs = |runs: Value| json!({"workflow_runs": runs});
        let prepared = run(9, "workflow_dispatch", "release/1", "a", "success");
        assert_eq!(passed_preparation(&runs(json!([prepared])), "a"), Some(9));
        for others in [
            json!([]),
            json!([run(9, "workflow_dispatch", "main", "b", "success")]),
            json!([run(9, "workflow_dispatch", "main", "a", "failure")]),
        ] {
            assert_eq!(passed_preparation(&runs(others), "a"), None);
        }
    }
}
