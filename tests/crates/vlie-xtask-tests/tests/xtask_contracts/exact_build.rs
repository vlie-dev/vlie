// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use serde_json::json;

    use jiff::Timestamp;
    use serde_json::Value;
    use std::{collections::BTreeMap, path::PathBuf};
    use vlie_xtask::ci::exact_build::*;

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
        assert!(restore(root, "name", false).is_err(), "without a manifest");
        manifest(&["vlie", "vlied", "xtask", "test-jobs/outputs"]);
        for name in ["vlie", "vlied", "xtask"] {
            std::fs::write(root.join(name), "binary").expect("a program");
        }
        assert!(restore(root, "name", false).is_err(), "without the jobs");
        std::fs::create_dir(root.join("test-jobs")).expect("a folder");
        std::fs::write(root.join("test-jobs/outputs"), "crates=[]").expect("the jobs");
        assert!(restore(root, "other", false).is_err(), "another build");
        assert_eq!(restore(root, "name", false).expect("a build"), 7);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(root.join("vlie")).expect("a file");
            assert_ne!(mode.permissions().mode() & 0o111, 0);
        }
        std::fs::write(root.join("vlie"), "").expect("an empty program");
        assert!(restore(root, "name", false).is_err(), "an empty program");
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
        assert_eq!(
            program_build_args(false),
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
            program_build_args(true),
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

mod restore_contract {
    use anyhow::Result;
    use std::{
        collections::BTreeMap,
        path::{Path, PathBuf},
    };
    use vlie_xtask::ci::exact_build::{BuildFiles, Manifest, restore_manifest};

    #[derive(Default)]
    struct Files {
        sizes: BTreeMap<PathBuf, u64>,
        modes: Vec<PathBuf>,
    }

    impl Files {
        fn complete() -> Self {
            Self {
                sizes: ["vlie", "vlied", "xtask", "vlie-corpus", "test-jobs/outputs"]
                    .into_iter()
                    .map(|name| (PathBuf::from(name), 1))
                    .collect(),
                modes: Vec::new(),
            }
        }
    }

    impl BuildFiles for Files {
        fn size(&self, path: &Path) -> Result<Option<u64>> {
            Ok(self.sizes.get(path).copied())
        }

        fn executable(&mut self, path: &Path) -> Result<()> {
            self.modes.push(path.to_owned());
            Ok(())
        }
    }

    fn manifest(names: &[&str]) -> String {
        serde_json::to_string(&Manifest {
            name: "expected".to_owned(),
            run: 7,
            files: names.iter().map(|name| (*name).to_owned()).collect(),
        })
        .unwrap()
    }

    #[test]
    fn exact_build_requires_every_program_before_restoring_any_mode() {
        let mut files = Files::complete();
        let normal = manifest(&["vlie", "vlied", "xtask", "test-jobs/outputs"]);
        assert_eq!(
            restore_manifest(&normal, "expected", false, &mut files).unwrap(),
            7
        );
        assert_eq!(files.modes, ["vlie", "vlied", "xtask"].map(PathBuf::from));
        files.modes.clear();
        assert!(restore_manifest(&normal, "expected", true, &mut files).is_err());
        assert!(files.modes.is_empty());
        let tests = manifest(&["vlie", "vlied", "xtask", "vlie-corpus"]);
        assert_eq!(
            restore_manifest(&tests, "expected", true, &mut files).unwrap(),
            7
        );
        files.modes.clear();
        files.sizes.insert(PathBuf::from("vlied"), 0);
        assert!(restore_manifest(&normal, "expected", false, &mut files).is_err());
        assert!(files.modes.is_empty());
        assert!(
            restore_manifest(&manifest(&["vlie", "xtask"]), "expected", false, &mut files).is_err()
        );
        assert!(restore_manifest(&manifest(&[]), "expected", false, &mut files).is_err());
    }

    #[test]
    fn exact_build_rejects_malformed_and_unsafe_manifest_names_before_modes() {
        let mut files = Files::complete();
        for unsafe_path in [
            "../other",
            "/absolute",
            "C:drive",
            "a\\b",
            "a//b",
            "a/./b",
            "a/../b",
            "",
            "vlie",
        ] {
            let text = manifest(&["vlie", "vlied", "xtask", unsafe_path]);
            assert!(
                restore_manifest(&text, "expected", false, &mut files).is_err(),
                "{unsafe_path}"
            );
            assert!(files.modes.is_empty());
        }
        let text = manifest(&["vlie", "vlied", "xtask"]);
        assert!(restore_manifest(&text, "different", false, &mut files).is_err());
        assert!(restore_manifest("{", "expected", false, &mut files).is_err());
        assert!(files.modes.is_empty());
    }
}

mod lookup_contract {
    use jiff::Timestamp;
    use serde_json::{Value, json};
    use vlie_test_mocks::xtask_github::ScriptedGitHub;
    use vlie_xtask::ci::exact_build::{Current, OLDEST, is_fresh, newest, newest_of};
    use vlie_xtask_core::github::{GitHub, Response};

    fn artifact(id: u64, name: &str, created: &str) -> Value {
        json!({"name":name,"created_at":created,"expired":false,"workflow_run":{"id":id}})
    }

    #[test]
    fn exact_lookup_orders_fresh_matching_artifacts_and_skips_untrusted_runs() {
        let now: Timestamp = "2027-01-02T00:00:00Z".parse().unwrap();
        let mut invalid = artifact(10, "name", "2027-01-01T22:00:00Z");
        invalid["workflow_run"] = Value::Null;
        let artifacts = vec![
            artifact(4, "name", "2027-01-01T19:00:00Z"),
            artifact(1, "name", "2027-01-01T22:00:00+02:00"),
            artifact(2, "name", "2027-01-01T21:00:00Z"),
            artifact(8, "other", "2027-01-01T23:00:00Z"),
            artifact(9, "name", "2027-01-02T01:00:00Z"),
            invalid,
            artifact(7, "name", "2027-01-01T06:00:00Z"),
        ];
        let mut asked = Vec::new();
        let found = newest_of(artifacts, "name", now, OLDEST, |id| {
            asked.push(id);
            Ok(id == 1)
        })
        .unwrap();
        assert_eq!(found, Some(1));
        assert_eq!(asked, [2, 1]);
        assert!(!is_fresh(
            &artifact(9, "name", "2027-01-02T01:00:00Z"),
            now,
            OLDEST
        ));
        assert!(!is_fresh(
            &artifact(7, "name", "2027-01-01T06:00:00Z"),
            now,
            OLDEST
        ));
        assert!(is_fresh(
            &artifact(7, "name", "2027-01-02T00:00:00Z"),
            now,
            OLDEST
        ));
    }

    fn response(payload: &Value) -> anyhow::Result<Response> {
        Ok(Response {
            success: true,
            stdout: payload.to_string().into_bytes(),
            stderr: vec![],
        })
    }

    #[test]
    fn exact_lookup_reads_only_the_candidate_runs_until_one_is_trusted() {
        let current = Current {
            run: 99,
            event: "push".to_owned(),
            reference: "refs/heads/main".to_owned(),
            commit: "head".to_owned(),
            branch: "main".to_owned(),
            repository: 42,
        };
        let now: Timestamp = "2027-01-02T00:00:00Z".parse().unwrap();
        let listed = json!([{"artifacts":[artifact(2,"name","2027-01-01T23:00:00Z"),artifact(1,"name","2027-01-01T22:00:00Z")]}]);
        let run = |event| json!({"event":event,"head_branch":"main","head_sha":"head","head_repository":{"id":42}});
        let transport = ScriptedGitHub::new([
            response(&listed),
            response(&run("pull_request")),
            response(&run("merge_group")),
        ]);
        let github = GitHub::with_transport("owner/repo", &transport);
        assert_eq!(newest(&github, "name", &current, now).unwrap(), Some(1));
        let paths: Vec<_> = transport
            .calls()
            .iter()
            .map(|request| request.path.clone())
            .collect();
        assert_eq!(
            paths,
            [
                "repos/owner/repo/actions/artifacts?name=name&per_page=100",
                "repos/owner/repo/actions/runs/2",
                "repos/owner/repo/actions/runs/1"
            ]
        );
        let transport = ScriptedGitHub::new([
            response(&listed),
            Err(anyhow::anyhow!("could not describe run")),
        ]);
        let github = GitHub::with_transport("owner/repo", &transport);
        assert_eq!(
            newest(&github, "name", &current, now)
                .unwrap_err()
                .to_string(),
            "could not describe run"
        );
    }
}

#[test]
fn exact_build_publication_validates_sources_and_never_certifies_partial_copy() {
    use std::{
        collections::BTreeMap,
        path::{Path, PathBuf},
    };
    use vlie_test_mocks::xtask_effects::{FileOperation, MemoryFileSystem};
    use vlie_xtask::ci::exact_build::{Built, Manifest, publish_build};
    use vlie_xtask_core::filesystem::ReadFileSystem;
    let mut files = MemoryFileSystem::default();
    let directory = Path::new("out");
    files.put_directory(directory);
    let names = ["vlie", "vlied", "xtask", "vlie-corpus"];
    let built = Built {
        programs: names
            .into_iter()
            .map(|name| (name.to_owned(), PathBuf::from("target").join(name)))
            .collect::<BTreeMap<_, _>>(),
        ..Built::default()
    };
    for name in &names[..3] {
        files.put_file(Path::new("target").join(name), name);
    }
    assert!(publish_build(&mut files, directory, "build", 1, true, &built).is_err());
    assert!(files.children(directory).unwrap().is_empty());
    files.put_file("target/vlie-corpus", "corpus");
    files.put_file("out/build.json", "old manifest");
    files.fail_once(
        FileOperation::Copy,
        "out/vlied",
        std::io::ErrorKind::PermissionDenied,
    );
    assert!(publish_build(&mut files, directory, "build", 1, true, &built).is_err());
    assert!(files.read_text(Path::new("out/build.json")).is_err());
    publish_build(&mut files, directory, "build", 1, true, &built).unwrap();
    let manifest: Manifest =
        serde_json::from_str(&files.read_text(Path::new("out/build.json")).unwrap()).unwrap();
    assert_eq!(manifest.files, names);
    assert_eq!(manifest.run, 1);
    assert_eq!(
        files.read_text(Path::new("out/vlie-corpus")).unwrap(),
        "corpus"
    );
}
