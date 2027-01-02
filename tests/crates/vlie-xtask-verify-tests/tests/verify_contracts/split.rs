// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) mod cases {
    use serde_json::json;
    use std::collections::BTreeSet;
    use vlie_xtask_verify::verify::{
        graph::WorkspaceGraph,
        jobs::{TestList, subjects},
    };

    use std::path::Path;
    use subjects::Subjects;
    use vlie_test_mocks::xtask_effects::MemoryFileSystem;

    fn fixture() -> (MemoryFileSystem, WorkspaceGraph) {
        let mut fs = MemoryFileSystem::default();
        fs.put_file(
            "repo/Cargo.toml",
            "[package]\nname = 'a'\n[workspace]\nmembers = []\n",
        );
        let graph = WorkspaceGraph::load_with(Path::new("repo"), &fs).unwrap();
        (fs, graph)
    }

    fn subjects(fs: &mut MemoryFileSystem, config: &str) -> Subjects {
        fs.put_file("repo/.config/test-jobs.toml", config);
        Subjects::read(Path::new("repo"), fs).unwrap()
    }

    #[test]
    fn crates_share_jobs_of_about_the_same_size() {
        let (mut fs, graph) = fixture();
        let subjects = subjects(
            &mut fs,
            "gold = []\n[[group]]\nname = 'Language'\npackages = ['a']\n",
        );
        let list: TestList = serde_json::from_value(json!({"rust-suites": {"a": {"package-name": "a", "testcases": {"works": {"filter-match": {"status": "matches"}}}}}})).unwrap();
        let jobs = subjects
            .jobs(&list, &graph, &BTreeSet::from(["a".to_owned()]))
            .unwrap();
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].name, "Language");
    }

    #[test]
    fn a_split_crate_runs_each_test_in_one_job() {
        let (mut fs, graph) = fixture();
        let config = "gold = []\n[[group]]\nname = 'Parsing'\npackage = 'a'\nmodules = ['parse']\n[[group]]\nname = 'Resolution'\npackage = 'a'\nmodules = ['resolve']\n";
        let config_subjects = subjects(&mut fs, config);
        let list: TestList = serde_json::from_value(json!({"rust-suites": {"a::it": {"package-name": "a", "testcases": {"parse::works": {"filter-match": {"status": "matches"}}, "resolve::works": {"filter-match": {"status": "matches"}}}}}})).unwrap();
        let selected = BTreeSet::from(["a".to_owned()]);
        let jobs = config_subjects.jobs(&list, &graph, &selected).unwrap();
        assert_eq!(jobs.len(), 2);
        assert_eq!(
            jobs[0].test_ids["a"],
            BTreeSet::from(["a::it::parse::works".to_owned()])
        );
        assert_eq!(
            jobs[1].test_ids["a"],
            BTreeSet::from(["a::it::resolve::works".to_owned()])
        );
        for modules in ["['parse', 'resolve']", "['other']"] {
            let modified = subjects(&mut fs, &config.replace("['resolve']", modules));
            assert!(modified.jobs(&list, &graph, &selected).is_err());
        }
    }

    #[test]
    fn split_filters_cover_root_pattern_and_binary_selectors() {
        let (mut fs, graph) = fixture();
        let config = "gold = []\n[[group]]\nname = 'Mixed'\npackage = 'a'\nmodules = ['parse_*', '@root']\ntargets = ['restored']\ntools = ['maven', 'jdk-11']\n[[group]]\nname = 'Other'\npackage = 'a'\nmodules = ['resolve']\n";
        let subjects = subjects(&mut fs, config);
        let selected = BTreeSet::from(["a".to_owned()]);
        let list: TestList = serde_json::from_value(json!({"rust-suites": {
            "a::it": {"package-name": "a", "testcases": {
                "parse_java::works": {"filter-match": {"status": "matches"}}, "root": {"filter-match": {"status": "matches"}}, "resolve::works": {"filter-match": {"status": "matches"}}}},
            "a::restored": {"package-name": "a", "testcases": {"works": {"filter-match": {"status": "matches"}}}}
        }})).unwrap();
        let jobs = subjects.jobs(&list, &graph, &selected).unwrap();
        assert_eq!(jobs[0].test_ids["a"].len(), 3);
        assert_eq!(jobs[1].test_ids["a"].len(), 1);
        assert_eq!(
            jobs[0].filter,
            "binary(=restored) or (binary(=it) and (test(/^parse_[^:]*::/) or test(/^[^:]+$/)))"
        );
        assert_eq!(jobs[0].mise, "maven");
        assert_eq!(jobs[0].sync, "java");
        let planned = subjects.planned_jobs(&graph, &selected).unwrap();
        assert_eq!(planned[0].filter, jobs[0].filter);
        assert!(
            subjects
                .jobs(&list, &graph, &BTreeSet::new())
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn malformed_or_ambiguous_subject_groups_fail_before_planning() {
        let (mut fs, graph) = fixture();
        let prefix = "gold = []\n[[group]]\nname = 'First'\n";
        for (contents, error) in [
            ("packages = ['missing']", "missing crate"),
            ("packages = []", "must name"),
            ("package = 'a'", "invalid split selectors"),
            (
                "packages = ['a']\nmodules = ['parse']",
                "invalid split selectors",
            ),
            (
                "packages = ['a']\n[[group]]\nname = 'First'\npackages = ['a']",
                "duplicate job name",
            ),
            (
                "packages = ['a']\n[[group]]\nname = 'Second'\npackages = ['a']",
                "several whole-package subjects",
            ),
            (
                "packages = ['a']\n[[group]]\nname = 'Second'\npackage = 'a'\nmodules = ['parse']",
                "both whole and split subjects",
            ),
        ] {
            let config = subjects(&mut fs, &format!("{prefix}{contents}\n"));
            assert!(
                config
                    .configured_packages(&graph)
                    .unwrap_err()
                    .to_string()
                    .contains(error),
                "{contents}"
            );
        }
        let config = subjects(
            &mut fs,
            "group = []\n[[gold]]\nname = 'First'\ndiagnostics = [1]\n[[gold]]\nname = 'Second'\ndiagnostics = [1]\n",
        );
        assert!(
            config
                .gold_topics()
                .unwrap_err()
                .to_string()
                .contains("several subjects")
        );
    }
}
