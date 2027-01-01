// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) mod cases {
    use serde_json::json;
    use std::collections::BTreeSet;
    use vlie_xtask_verify::verify::{
        graph::WorkspaceGraph,
        jobs::{TestList, subjects},
    };

    fn fixture() -> (tempfile::TempDir, WorkspaceGraph) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("Cargo.toml"),
            "[package]\nname = 'a'\n[workspace]\nmembers = []\n",
        )
        .unwrap();
        std::fs::create_dir(dir.path().join(".config")).unwrap();
        let graph = WorkspaceGraph::load(dir.path()).unwrap();
        (dir, graph)
    }

    #[test]
    fn crates_share_jobs_of_about_the_same_size() {
        let (dir, graph) = fixture();
        std::fs::write(
            dir.path().join(".config/test-jobs.toml"),
            "gold = []\n[[group]]\nname = 'Language'\npackages = ['a']\n",
        )
        .unwrap();
        let list: TestList = serde_json::from_value(json!({"rust-suites": {"a": {"package-name": "a", "testcases": {"works": {"filter-match": {"status": "matches"}}}}}})).unwrap();
        let jobs =
            subjects::jobs(dir.path(), &list, &graph, &BTreeSet::from(["a".to_owned()])).unwrap();
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].name, "Language");
    }

    #[test]
    fn a_split_crate_runs_each_test_in_one_job() {
        let (dir, graph) = fixture();
        let path = dir.path().join(".config/test-jobs.toml");
        let config = "gold = []\n[[group]]\nname = 'Parsing'\npackage = 'a'\nmodules = ['parse']\n[[group]]\nname = 'Resolution'\npackage = 'a'\nmodules = ['resolve']\n";
        std::fs::write(&path, config).unwrap();
        let list: TestList = serde_json::from_value(json!({"rust-suites": {"a::it": {"package-name": "a", "testcases": {"parse::works": {"filter-match": {"status": "matches"}}, "resolve::works": {"filter-match": {"status": "matches"}}}}}})).unwrap();
        let selected = BTreeSet::from(["a".to_owned()]);
        let jobs = subjects::jobs(dir.path(), &list, &graph, &selected).unwrap();
        assert_eq!(jobs.len(), 2);
        assert_eq!(
            jobs[0].test_ids["a"],
            BTreeSet::from(["a::it::parse::works".to_owned()])
        );
        assert_eq!(
            jobs[1].test_ids["a"],
            BTreeSet::from(["a::it::resolve::works".to_owned()])
        );
        std::fs::write(&path, config.replace("['resolve']", "['parse', 'resolve']")).unwrap();
        assert!(subjects::jobs(dir.path(), &list, &graph, &selected).is_err());
        std::fs::write(&path, config.replace("['resolve']", "['other']")).unwrap();
        assert!(subjects::jobs(dir.path(), &list, &graph, &selected).is_err());
    }
}
