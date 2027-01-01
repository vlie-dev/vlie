// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use serde_json::json;

    use jiff::Timestamp;
    use serde_json::Value;
    use std::{collections::BTreeMap, path::PathBuf};
    use vlie_xtask::ci::exact_build::*;
    use vlie_xtask_core::workspace::workspace_root;

    fn current(event: &str, reference: &str, branch: &str) -> Current {
        Current {
            run: 99,
            event: event.to_owned(),
            reference: reference.to_owned(),
            commit: "sha".to_owned(),
            branch: branch.to_owned(),
            repository: 42,
        }
    }

    fn earlier(event: &str, branch: &str) -> Value {
        json!({
            "event": event, "head_branch": branch, "head_sha": "sha",
            "head_repository": {"id": 42},
        })
    }

    #[test]
    fn main_takes_the_build_of_the_queue_and_never_one_of_a_pull_request() {
        let main = current("push", "refs/heads/main", "main");
        assert!(main.trusts(&earlier("merge_group", "gh-readonly-queue/main/pr-1")));
        for event in ["push", "schedule", "workflow_dispatch"] {
            assert!(!main.trusts(&earlier(event, "main")), "{event}");
            assert!(!main.trusts(&earlier(event, "topic")), "{event}");
        }
        // A fork can name its branch `main`.
        assert!(!main.trusts(&earlier("pull_request", "main")));
        let mut adjacent = earlier("merge_group", "gh-readonly-queue/main/pr-2");
        adjacent["head_sha"] = json!("next");
        assert!(!main.trusts(&adjacent));
        adjacent["head_sha"] = json!("sha");
        adjacent["head_repository"]["id"] = json!(7);
        assert!(!main.trusts(&adjacent));
        assert!(
            !main
                .accepts(main.run, || panic!("the push is not a merge group"))
                .unwrap()
        );

        for event in ["schedule", "workflow_dispatch"] {
            let main = current(event, "refs/heads/main", "main");
            assert!(main.trusts(&earlier("merge_group", "gh-readonly-queue/main/pr-1")));
            for previous in ["push", "schedule", "workflow_dispatch"] {
                assert!(
                    main.trusts(&earlier(previous, "main")),
                    "{event}: {previous}"
                );
            }
            assert!(
                main.accepts(main.run, || panic!("this is the current run"))
                    .unwrap()
            );
        }
    }

    #[test]
    fn a_pull_request_takes_only_its_own_builds() {
        let request = current("pull_request", "refs/pull/1/merge", "topic");
        assert!(request.trusts(&earlier("pull_request", "topic")));
        assert!(!request.trusts(&earlier("pull_request", "other")));
        assert!(!request.trusts(&earlier("push", "topic")));
        let mut fork = earlier("pull_request", "topic");
        fork["head_repository"]["id"] = json!(7);
        assert!(!request.trusts(&fork));
        let mut older = earlier("pull_request", "topic");
        older["head_sha"] = json!("old");
        assert!(!request.trusts(&older));
    }

    #[test]
    fn the_queue_and_a_branch_take_builds_of_their_own_event() {
        let branch = "gh-readonly-queue/main/pr-1";
        let queue = current("merge_group", &format!("refs/heads/{branch}"), branch);
        assert!(queue.trusts(&earlier("merge_group", branch)));
        assert!(!queue.trusts(&earlier("pull_request", branch)));
        let manual = current("workflow_dispatch", "refs/heads/topic", "topic");
        assert!(manual.trusts(&earlier("workflow_dispatch", "topic")));
        assert!(!manual.trusts(&earlier("pull_request", "topic")));
        assert!(!manual.trusts(&json!({})));
    }

    #[test]
    fn a_build_near_its_expiry_is_not_taken() {
        let time: Timestamp = "2026-12-30T20:00:00Z".parse().expect("a time");
        let artifact =
            |created: &str, expired: bool| json!({"created_at": created, "expired": expired});
        assert!(is_fresh(
            &artifact("2026-12-30T03:00:00Z", false),
            time,
            OLDEST
        ));
        assert!(!is_fresh(
            &artifact("2026-12-30T01:00:00Z", false),
            time,
            OLDEST
        ));
        assert!(!is_fresh(
            &artifact("2026-12-30T19:00:00Z", true),
            time,
            OLDEST
        ));
        assert!(!is_fresh(&json!({"expired": false}), time, OLDEST));
    }

    /// The queue and `main` agree on the name, so it can't hold the reference.
    #[test]
    fn the_name_holds_everything_but_the_reference() {
        let name = |commit: &str, tests, full, flags: &str| {
            build_name(commit, tests, full, |variable| match variable {
                "RUSTFLAGS" => flags.to_owned(),
                "GITHUB_REF" => panic!("the reference is in the name"),
                _ => String::new(),
            })
        };
        let build = name("a", true, true, "-D warnings");
        assert!(build.starts_with(PREFIX));
        assert_eq!(build, name("a", true, true, "-D warnings"));
        for other in [
            name("b", true, true, "-D warnings"),
            name("a", false, true, "-D warnings"),
            name("a", true, false, "-D warnings"),
            name("a", true, true, ""),
        ] {
            assert_ne!(build, other);
        }
    }

    #[test]
    fn a_build_that_is_incomplete_or_another_one_is_not_restored() {
        let directory = tempfile::tempdir().expect("a folder");
        let root = directory.path();
        let manifest = |files: &[&str]| {
            let manifest = Manifest {
                name: "name".to_owned(),
                run: 7,
                files: files.iter().map(|file| (*file).to_owned()).collect(),
            };
            let text = serde_json::to_string(&manifest).expect("JSON");
            std::fs::write(root.join(MANIFEST), text).expect("a manifest");
        };
        assert!(restore(root, "name").is_err(), "without a manifest");
        manifest(&["vlie", "test-jobs/outputs"]);
        std::fs::write(root.join("vlie"), "binary").expect("a program");
        assert!(restore(root, "name").is_err(), "without the jobs");
        std::fs::create_dir(root.join("test-jobs")).expect("a folder");
        std::fs::write(root.join("test-jobs/outputs"), "crates=[]").expect("the jobs");
        assert!(restore(root, "other").is_err(), "another build");
        assert_eq!(restore(root, "name").expect("a build"), 7);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(root.join("vlie")).expect("a file");
            assert_ne!(mode.permissions().mode() & 0o111, 0);
        }
        std::fs::write(root.join("vlie"), "").expect("an empty program");
        assert!(restore(root, "name").is_err(), "an empty program");
    }

    #[test]
    fn the_programs_are_the_binaries_and_the_named_tests() {
        let message = |name: &str, kind: &str, test: bool, fresh: bool| {
            json!({
                "reason": "compiler-artifact", "package_id": "path+file:///repo#1",
                "target": {"name": name, "kind": [kind]}, "profile": {"test": test},
                "fresh": fresh, "executable": format!("/target/{name}-{kind}-{test}"),
            })
        };
        let messages = [
            message("vlie", "bin", false, false),
            message("vlie", "bin", true, false),
            message("layers", "test", true, true),
            message("vlie", "test", true, false),
            message("xtask-test-stub", "bin", false, false),
            message("tool", "example", false, false),
            json!({"reason": "build-script-executed", "package_id": "registry+x#1"}),
            json!({
                "reason": "compiler-artifact", "package_id": "registry+x#1", "fresh": false,
                "target": {"name": "serde", "kind": ["lib"]}, "profile": {"test": false},
                "executable": null,
            }),
            json!({"reason": "build-finished", "success": true}),
        ];
        let text: String = messages.iter().map(|m| format!("{m}\n")).collect();
        let built = Built::parse(text.as_bytes()).expect("Cargo's messages");
        assert_eq!((built.compiled, built.fresh), (5, 1));
        assert_eq!(
            built.programs,
            BTreeMap::from([
                ("vlie".to_owned(), PathBuf::from("/target/vlie-bin-false")),
                (
                    "xtask-test-stub".to_owned(),
                    PathBuf::from("/target/xtask-test-stub-bin-false")
                ),
            ])
        );
        assert_eq!(
            built.runners["layers"],
            PathBuf::from("/target/layers-test-true")
        );
        assert_eq!(
            built.runners["vlie"],
            PathBuf::from("/target/vlie-test-true")
        );
        let root = workspace_root().expect("the workspace");
        assert_eq!(
            program_build_args(&root, false).expect("ordinary build"),
            [
                "build",
                "--locked",
                "--bins",
                "-p",
                "vlie",
                "-p",
                "vlie-xtask",
                "-p",
                "vlied"
            ]
        );
        assert_eq!(
            program_build_args(&root, true).expect("test build"),
            [
                "build",
                "--locked",
                "--bins",
                "-p",
                "vlie",
                "-p",
                "vlie-source-conformance-corpus",
                "-p",
                "vlie-xtask",
                "-p",
                "vlied"
            ]
        );
    }
}
