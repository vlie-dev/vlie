// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use serde_json::json;

    use serde_json::Value;
    use vlie_xtask::ci::select::*;
    use vlie_xtask_core::workspace::workspace_root;
    use vlie_xtask_verify::verify::{
        graph::WorkspaceGraph,
        scope::{ChangeScope, Editor},
    };

    fn select(event: Event, paths: &[&str]) -> Selection {
        let root = workspace_root().expect("the workspace");
        let graph = WorkspaceGraph::load(&root).expect("the manifests");
        let files = paths.iter().map(|path| (*path).to_owned()).collect();
        Selection::new(event, &ChangeScope::classify(&graph, files, true), false)
    }

    #[test]
    fn a_pull_request_never_runs_the_full_gate() {
        let selection = select(
            Event::PullRequest,
            &["crates/ext/vlie-extension-abi/src/lib.rs"],
        );
        assert!(selection.policies && selection.rust && selection.tests);
        assert!(!selection.full && !selection.guide);
        assert_eq!(
            selection.expected(),
            "changes policies code-checks binaries build-and-test"
        );
    }

    #[test]
    fn the_queue_runs_the_full_gate_of_a_rust_change() {
        let selection = select(
            Event::MergeGroup,
            &["crates/ext/vlie-extension-abi/src/lib.rs"],
        );
        assert!(selection.full && !selection.guide);
        assert!(!selection.deny && !selection.grammars && selection.editors.is_empty());
    }

    #[test]
    fn prose_runs_the_policies_alone() {
        for event in [Event::PullRequest, Event::MergeGroup] {
            let selection = select(event, &["README.md"]);
            assert_eq!(selection.expected(), "changes policies", "{event:?}");
        }
    }

    /// The tests of `vlie-xtask` hold a script or a release workflow to its
    /// rules. The rest of the workspace can't notice the change.
    #[test]
    fn a_script_or_a_workflow_runs_the_tests_that_cover_it() {
        for event in [Event::PullRequest, Event::MergeGroup] {
            for path in [
                "tools/check-linux-package.sh",
                ".github/workflows/corpus.yml",
            ] {
                let selection = select(event, &[path]);
                assert!(selection.tests, "{path}");
                assert!(!selection.rust && !selection.full, "{path}");
                assert_eq!(
                    selection.expected(),
                    "changes policies binaries build-and-test"
                );
            }
            assert!(select(event, &[".github/workflows/build-and-test.yml"]).rust);
            // Only a Rust change measures the coverage of a pull request.
            for workflow in ["coverage", "test-environment"] {
                let path = format!(".github/workflows/{workflow}.yml");
                assert!(select(event, &[&path]).rust, "{path}");
            }
        }
    }

    #[test]
    fn a_client_builds_the_server_only_when_it_starts_one() {
        let zed = select(Event::PullRequest, &["editors/zed/src/lib.rs"]);
        assert_eq!(zed.editors, [Editor::Zed]);
        assert_eq!(zed.expected(), "changes policies editors guide");
        let sublime = Selection {
            editors: vec![Editor::Sublime],
            ..Selection::default()
        };
        assert!(!sublime.debug());
        let vim = Selection {
            editors: vec![Editor::Vim],
            ..Selection::default()
        };
        assert!(vim.debug());
    }

    #[test]
    fn a_push_fills_the_caches_after_a_rust_change() {
        let root = workspace_root().expect("the workspace");
        let graph = WorkspaceGraph::load(&root).expect("the manifests");
        let push = |path: &str, verified| {
            let scope = ChangeScope::classify(&graph, vec![path.to_owned()], true);
            Selection::new(Event::Push, &scope, verified)
        };
        assert_eq!(
            push("src/main.rs", true),
            Selection {
                warm: true,
                coverage_cache: true,
                ..Selection::default()
            }
        );
        // A full verification builds the debug cache in its own jobs, and the
        // coverage cache still has no other writer.
        assert_eq!(
            push("src/main.rs", false),
            Selection {
                coverage_cache: true,
                ..Selection::everything()
            }
        );
        for event in [Event::PullRequest, Event::MergeGroup] {
            assert!(!select(event, &["src/main.rs"]).coverage_cache, "{event:?}");
        }
        assert_eq!(push("guide/src/SUMMARY.md", true), Selection::default());
        assert_eq!(push("guide/src/SUMMARY.md", false), Selection::everything());
        assert_eq!(push("src/main.rs", true).expected(), "changes");
    }

    #[test]
    fn an_unknown_change_runs_everything() {
        let root = workspace_root().expect("the workspace");
        let graph = WorkspaceGraph::load(&root).expect("the manifests");
        let unknown = ChangeScope::classify(&graph, Vec::new(), false);
        assert_eq!(
            Selection::new(Event::MergeGroup, &unknown, false),
            Selection::everything()
        );
    }

    #[test]
    fn only_a_passed_run_of_the_queue_verifies_a_push() {
        let passed = |event: &str, commit: &str, job: &str, conclusion: Value| {
            let run = json!({"id": 7, "event": event, "head_sha": commit, "html_url": "page"});
            passed_run(&[run], "a", |id| {
                assert_eq!(id, 7);
                Ok(vec![
                    json!({"name": "Report", "conclusion": null}),
                    json!({"name": job, "conclusion": conclusion}),
                ])
            })
            .expect("a complete answer")
        };
        // The report of the run is still being written.
        assert_eq!(
            passed("merge_group", "a", "CI", json!("success")).as_deref(),
            Some("page")
        );
        for (event, commit, job, conclusion) in [
            ("merge_group", "a", "CI", json!("failure")),
            ("merge_group", "a", "CI", json!(null)),
            ("merge_group", "a", "Policies", json!("success")),
            ("pull_request", "a", "CI", json!("success")),
            ("merge_group", "b", "CI", json!("success")),
        ] {
            assert_eq!(passed(event, commit, job, conclusion), None);
        }
        let none = passed_run(&[], "a", |_| panic!("no run to ask about"));
        assert_eq!(none.expect("an answer"), None);
    }

    /// The queue's run is recognized by the name that `ci.yml` gives the job.
    #[test]
    fn the_required_job_is_named_as_in_the_workflow() {
        let root = workspace_root().expect("the workspace");
        let workflow = std::fs::read_to_string(root.join(".github/workflows/ci.yml"))
            .expect("the CI workflow");
        let workflow: Value = oneyaml::from_str(&workflow).expect("a workflow");
        // The run of a text edit has another name, and checks nothing.
        let name = workflow["jobs"]["ci"]["name"].as_str().expect("a name");
        assert!(
            name.ends_with(&format!("|| '{REQUIRED_JOB}' }}}}")),
            "{name}"
        );
    }
}
