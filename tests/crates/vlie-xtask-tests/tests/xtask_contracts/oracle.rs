// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_xtask::ci::oracle::*;


    fn tags(suite: Suite, partial: bool) -> Vec<String> {
        shards(suite, partial)
            .into_iter()
            .map(|shard| shard.tag)
            .collect()
    }

    #[test]
    fn a_full_run_has_every_shard_of_every_suite() {
        let all = tags(Suite::All, false);
        assert_eq!(all.len(), 11);
        assert_eq!(all[0], "javac-1-of-1");
        assert_eq!(all[1], "kotlin-1-of-8");
        assert_eq!(all[8], "kotlin-8-of-8");
        assert_eq!(all[10], "mixed-2-of-2");
    }

    #[test]
    fn a_suite_runs_alone_and_a_part_of_it_in_one_job() {
        assert_eq!(tags(Suite::Kotlin, false).len(), 8);
        assert_eq!(tags(Suite::Kotlin, true), ["kotlin-1-of-1"]);
        assert_eq!(tags(Suite::All, true).len(), 3);
    }

    #[test]
    fn an_entry_has_the_keys_that_the_workflow_reads() {
        let entry = serde_json::to_string(&shards(Suite::Mixed, false)[1]).unwrap();
        assert_eq!(
            entry,
            r#"{"suite":"mixed","shard":"2/2","tag":"mixed-2-of-2"}"#
        );
    }
}
