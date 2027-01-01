// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_xtask::ci::oracle::*;

    fn inventory() -> Vec<Shard> {
        [("kotlin", 8), ("mixed", 2)]
            .into_iter()
            .flat_map(|(suite, count)| {
                (1..=count).map(move |index| {
                    let tag = format!("{suite}-{index}-of-{count}");
                    Shard {
                        suite: suite.to_owned(),
                        shard: "1/1".to_owned(),
                        name: format!("{suite}: tests/{index}/resolve"),
                        only: format!("{tag}.json"),
                        tag,
                    }
                })
            })
            .collect()
    }

    fn tags(suite: Suite, subpath: &str) -> Vec<String> {
        matrix(suite, subpath, &inventory())
            .unwrap()
            .into_iter()
            .map(|shard| shard.tag)
            .collect()
    }

    #[test]
    fn a_full_run_has_every_shard_of_every_suite() {
        let all = tags(Suite::All, "");
        assert_eq!(all.len(), 11);
        assert_eq!(all[0], "javac-1-of-1");
        assert_eq!(all[1], "kotlin-1-of-8");
        assert_eq!(all[8], "kotlin-8-of-8");
        assert_eq!(all[10], "mixed-2-of-2");
        assert!(matrix(Suite::All, "", &[]).is_err());
        let mut incomplete = inventory();
        incomplete.remove(0);
        assert!(matrix(Suite::All, "", &incomplete).is_err());
    }

    #[test]
    fn a_suite_runs_alone_and_a_part_of_it_in_one_job() {
        assert_eq!(tags(Suite::Kotlin, "").len(), 8);
        assert_eq!(tags(Suite::Kotlin, "tests/resolve"), ["kotlin-1-of-1"]);
        assert_eq!(tags(Suite::All, "tests/resolve").len(), 3);
        let part = matrix(Suite::Kotlin, "tests/resolve", &[]).unwrap();
        assert_eq!(part[0].name, "Kotlin diagnostics: tests/resolve");
        assert!(part[0].only.is_empty());
    }

    #[test]
    fn an_entry_has_the_keys_that_the_workflow_reads() {
        let entry =
            serde_json::to_string(&matrix(Suite::Mixed, "", &inventory()).unwrap()[1]).unwrap();
        assert_eq!(
            entry,
            r#"{"suite":"mixed","shard":"1/1","tag":"mixed-2-of-2","name":"mixed: tests/2/resolve","only":"mixed-2-of-2.json"}"#
        );
    }
}
