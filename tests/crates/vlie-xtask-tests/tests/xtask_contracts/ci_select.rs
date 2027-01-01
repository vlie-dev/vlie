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
            "changes policies code-checks build-and-test"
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
        assert_eq!(
            selection.expected(),
            "changes policies code-checks binaries build-and-test determinism"
        );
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
                    "changes policies build-and-test"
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
        assert_eq!(vim.expected(), "changes binaries server-editors");
        let both = Selection {
            editors: vec![Editor::Vim, Editor::Emacs],
            ..Selection::default()
        };
        assert_eq!(both.expected(), "changes binaries editors server-editors");
    }

    #[test]
    fn a_push_never_selects_an_extra_build_to_fill_the_cache() {
        let root = workspace_root().expect("the workspace");
        let graph = WorkspaceGraph::load(&root).expect("the manifests");
        let push = |path: &str, verified| {
            let scope = ChangeScope::classify(&graph, vec![path.to_owned()], true);
            Selection::new(Event::Push, &scope, verified)
        };
        assert_eq!(push("src/main.rs", true), Selection::default());
        // A full verification fills caches only while building its own jobs.
        assert_eq!(push("src/main.rs", false), Selection::everything());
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
        let passed =
            |event: &str, commit: &str, repository: Value, job: &str, conclusion: Value| {
                let run = json!({
                    "id": 7, "event": event, "head_sha": commit, "html_url": "page",
                    "head_repository": repository,
                });
                passed_run(&[run], "a", 42, |id| {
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
            passed(
                "merge_group",
                "a",
                json!({"id": 42}),
                "CI",
                json!("success")
            )
            .as_deref(),
            Some("page")
        );
        for (event, commit, job, conclusion) in [
            ("merge_group", "a", "CI", json!("failure")),
            ("merge_group", "a", "CI", json!(null)),
            ("merge_group", "a", "Policies", json!("success")),
            ("pull_request", "a", "CI", json!("success")),
            ("merge_group", "b", "CI", json!("success")),
        ] {
            assert_eq!(
                passed(event, commit, json!({"id": 42}), job, conclusion),
                None
            );
        }
        for repository in [json!({"id": 7}), json!(null)] {
            assert_eq!(
                passed("merge_group", "a", repository, "CI", json!("success")),
                None
            );
        }
        let none = passed_run(&[], "a", 42, |_| panic!("no run to ask about"));
        assert_eq!(none.expect("an answer"), None);
    }

    #[test]
    fn a_queue_entry_compares_with_the_base_named_by_its_event() {
        use clap::Parser;
        use std::{
            fs,
            process::{Command, ExitCode},
        };
        use vlie_xtask::ci::{self, CiArgs};

        const CHILD: &str = "VLIE_QUEUE_SELECTION_CHILD";
        if std::env::var_os(CHILD).is_some() {
            #[derive(Parser)]
            struct Cli {
                #[command(flatten)]
                args: CiArgs,
            }
            let cli = Cli::parse_from(["xtask", "select"]);
            assert_eq!(ci::run(cli.args).expect("selection"), ExitCode::SUCCESS);
            return;
        }

        let scratch = tempfile::tempdir().expect("a scratch directory");
        let root = scratch.path().join("checkout");
        fs::create_dir(&root).expect("a checkout");
        let git = |args: &[&str]| {
            let output = Command::new("git")
                .args([
                    "-c",
                    "user.name=Fixture",
                    "-c",
                    "user.email=fixture@example.invalid",
                    "-c",
                    "commit.gpgsign=false",
                    "-c",
                    "core.hooksPath=.no-hooks",
                ])
                .args(args)
                .current_dir(&root)
                .output()
                .expect("git");
            assert!(output.status.success(), "{args:?}: {output:?}");
            String::from_utf8(output.stdout).unwrap().trim().to_owned()
        };
        git(&["init"]);
        fs::write(
            root.join("Cargo.toml"),
            "[package]\nname = \"vlie\"\n[workspace]\nmembers = []\n",
        )
        .expect("manifest");
        fs::create_dir(root.join("src")).expect("sources");
        fs::write(root.join("src/main.rs"), "fn main() {}\n").expect("source");
        git(&["add", "."]);
        git(&["commit", "-m", "main"]);
        git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);

        fs::write(root.join("src/main.rs"), "fn main() { let _x = 1; }\n").expect("source");
        git(&["add", "."]);
        git(&["commit", "-m", "first queue entry"]);
        let previous = git(&["rev-parse", "HEAD"]);

        fs::write(root.join("README.md"), "# Vlie\n").expect("prose");
        git(&["add", "."]);
        git(&["commit", "-m", "second queue entry"]);
        let commit = git(&["rev-parse", "HEAD"]);

        let select = |before: &str| {
            let results = scratch.path().join("outputs");
            fs::write(&results, "").expect("empty outputs");
            let thread = std::thread::current();
            let output = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", thread.name().unwrap(), "--nocapture"])
                .current_dir(&root)
                .env(CHILD, "1")
                .env("GITHUB_EVENT_NAME", "merge_group")
                .env("GITHUB_SHA", &commit)
                .env("BEFORE", before)
                .env("GITHUB_OUTPUT", &results)
                .output()
                .expect("selection child");
            assert!(output.status.success(), "{output:?}");
            fs::read_to_string(results).expect("selection outputs")
        };
        let selected = select(&previous);
        assert!(
            selected
                .lines()
                .any(|line| line == "expected=changes policies"),
            "{selected}"
        );
        for before in ["", "0000000000000000000000000000000000000000"] {
            let selected = select(before);
            assert!(
                selected.lines().any(|line| line == "full=true"),
                "{selected}"
            );
            assert!(
                selected
                    .lines()
                    .any(|line| line == format!("expected={}", Selection::everything().expected())),
                "{selected}"
            );
        }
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
