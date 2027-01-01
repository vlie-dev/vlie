// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) mod cases {
    use std::num::NonZeroUsize;
    use vlie_xtask_verify::verify::jobs::{CrateTests, TestTool, split::*};

    #[test]
    fn crates_share_jobs_of_about_the_same_size() {
        let krate = |name: &str, tests| CrateTests {
            krate: name.to_owned(),
            tools: Vec::new(),
            tests,
            split: None,
        };
        let list = [
            krate("a", 900),
            krate("b", 500),
            krate("c", 400),
            krate("d", 300),
            krate("e", 200),
        ];
        let shares = |crates: &[CrateTests]| -> Vec<(String, String)> {
            let jobs = crate_jobs(crates.to_vec());
            jobs.into_iter().map(|job| (job.name, job.crates)).collect()
        };
        let expected = [
            ("Crates 1 of 3", "a"),
            ("Crates 2 of 3", "b e"),
            ("Crates 3 of 3", "c d"),
        ];
        let expected = expected.map(|(name, crates)| (name.to_owned(), crates.to_owned()));
        assert_eq!(shares(&list), expected);
        // A few tests start one machine, not three.
        let few = [krate("a", 20), krate("b", 30)];
        assert_eq!(
            shares(&few),
            [("Crates 1 of 1".to_owned(), "a b".to_owned())]
        );
        assert!(shares(&[]).is_empty());
    }

    #[test]
    fn a_split_crate_runs_each_test_in_one_job() {
        let split = TestSplit {
            jobs: NonZeroUsize::new(2).expect("two jobs"),
            tools: vec![TestTool::Gradle, TestTool::Jdk],
            group: Some(TestGroup {
                name: "Bazel".to_owned(),
                filter: "test(/bazel/)".to_owned(),
                test_tools: vec![TestTool::Bazel],
            }),
        };
        let krate = |split| CrateTests {
            krate: "a".to_owned(),
            tools: vec![TestTool::Bazel, TestTool::Gradle, TestTool::Jdk],
            tests: 10,
            split: Some(split),
        };
        let shown = |split| -> Vec<[String; 5]> {
            let jobs = crate_jobs(vec![krate(split)]);
            jobs.into_iter()
                .map(|job| [job.name, job.crates, job.mise, job.filter, job.partition])
                .collect()
        };
        assert_eq!(
            shown(split.clone()),
            [
                ["a Bazel", "a", "bazel", "test(/bazel/)", ""],
                [
                    "a 1 of 2",
                    "a",
                    "gradle",
                    "not (test(/bazel/))",
                    "slice:1/2"
                ],
                [
                    "a 2 of 2",
                    "a",
                    "gradle",
                    "not (test(/bazel/))",
                    "slice:2/2"
                ],
            ]
        );
        let ungrouped = TestSplit {
            group: None,
            ..split
        };
        assert_eq!(
            shown(ungrouped),
            [
                ["a 1 of 2", "a", "gradle", "", "slice:1/2"],
                ["a 2 of 2", "a", "gradle", "", "slice:2/2"],
            ]
        );
    }
}
