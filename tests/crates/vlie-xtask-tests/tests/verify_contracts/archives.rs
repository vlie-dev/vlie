// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) mod cases {
    use crate::jobs::cases::{listing, workspace};
    use std::collections::{BTreeMap, BTreeSet};
    use vlie_xtask_verify::verify::archives::{check, include_config};
    use vlie_xtask_verify::verify::jobs::tested_crates;
    use vlie_xtask_verify::verify::jobs::{CrateTests, TestList};

    /// What `nextest` puts in each archive for `package(=<crate>)`.
    fn filtered(list: &TestList, jobs: &[CrateTests]) -> BTreeMap<String, BTreeSet<String>> {
        jobs.iter()
            .map(|job| {
                let held = list.binaries(&job.krate).into_iter().map(str::to_owned);
                (job.krate.clone(), held.collect())
            })
            .collect()
    }

    #[test]
    fn the_archives_of_a_full_run_hold_every_test_binary_once() {
        let (_, graph) = workspace();
        let list = listing(&graph);
        let jobs = tested_crates(&list, &graph, None);
        let held = filtered(&list, &jobs);
        check(&list, &jobs, &held).expect("complete archives");
        let mut all: Vec<_> = held.values().flatten().map(String::as_str).collect();
        all.sort_unstable();
        let expected: Vec<_> = list.suites().collect();
        assert_eq!(all, expected);
    }

    #[test]
    fn only_a_crate_with_a_job_has_an_archive() {
        let (_, graph) = workspace();
        let list = listing(&graph);
        let selected = BTreeSet::from(["vlie-cfg-queries".to_owned(), "vlie-config".to_owned()]);
        let jobs = tested_crates(&list, &graph, Some(&selected));
        let mut held = filtered(&list, &jobs);
        assert_eq!(
            held.keys().collect::<Vec<_>>(),
            ["vlie-cfg-queries", "vlie-config"]
        );
        check(&list, &jobs, &held).expect("complete archives");
        held.insert(
            "vlie-ipc".to_owned(),
            BTreeSet::from(["vlie-ipc".to_owned()]),
        );
        assert!(check(&list, &jobs, &held).is_err());
    }

    #[test]
    fn a_missing_or_repeated_binary_fails() {
        let (_, graph) = workspace();
        let list = listing(&graph);
        let jobs = tested_crates(&list, &graph, None);
        let whole = filtered(&list, &jobs);
        let mut missing = whole.clone();
        missing
            .get_mut("vlie-cfg-queries")
            .expect("an archive")
            .pop_first();
        assert!(check(&list, &jobs, &missing).is_err());
        let mut repeated = whole.clone();
        let other = repeated["vlie-config"].first().expect("a binary").clone();
        repeated
            .get_mut("vlie-cfg-queries")
            .expect("an archive")
            .insert(other);
        assert!(check(&list, &jobs, &repeated).is_err());
        let mut absent = whole;
        absent.remove("vlie-cfg-queries");
        assert!(check(&list, &jobs, &absent).is_err());
    }

    /// The client starts the engine beside it, and the oracle starts both.
    #[test]
    fn an_archive_adds_the_programs_its_tests_start() {
        let (_, graph) = workspace();
        let target = std::env::temp_dir().join("vlie-target");
        let mut list: TestList = serde_json::from_value(serde_json::json!({
            "rust-suites": {}, "rust-build-meta": {"target-directory": target},
        }))
        .expect("a nextest list without normal binaries");
        let programs = [
            "vlie",
            "vlied",
            "vlie-corpus",
            "vlie-oracle",
            "xtask",
            "xtask-test-stub",
        ]
        .into_iter()
        .map(|name| (name.to_owned(), target.join("debug").join(name)))
        .collect();
        assert!(include_config(&list, &graph, "vlie-tests").is_err());
        list.record_programs(&programs)
            .expect("ordinary binaries built by Cargo");
        let paths = |krate: &str| -> Vec<String> {
            let config = include_config(&list, &graph, krate).expect("a configuration");
            let config: toml::Table = toml::from_str(&config).expect("valid TOML");
            let include = config["profile"]["default"]["archive"]["include"].as_array();
            let entries = include.expect("the included paths").iter();
            entries
                .map(|entry| {
                    assert_eq!(entry["relative-to"].as_str(), Some("target"));
                    assert_eq!(entry["on-missing"].as_str(), Some("error"));
                    entry["path"].as_str().expect("a path").replace('\\', "/")
                })
                .collect()
        };
        assert!(paths("vlie").is_empty());
        assert_eq!(paths("vlie-tests"), ["debug/vlie", "debug/vlied"]);
        assert_eq!(paths("vlied-tests"), ["debug/vlied"]);
        assert!(paths("vlie-oracle").is_empty());
        assert_eq!(
            paths("vlie-oracle-tests"),
            ["debug/vlie", "debug/vlied", "debug/vlie-oracle"]
        );
        assert_eq!(paths("vlie-corpus-tests"), ["debug/vlie-corpus"]);
        assert_eq!(
            paths("vlie-xtask-tests"),
            ["debug/xtask", "debug/xtask-test-stub"]
        );
        assert_eq!(paths("vlie-xtask-release"), ["debug/xtask-test-stub"]);
        assert!(paths("vlie-config").is_empty());

        let empty = serde_json::from_str(r#"{"rust-suites": {}}"#).expect("a test list");
        assert!(include_config(&empty, &graph, "vlie-tests").is_err());
    }
}
