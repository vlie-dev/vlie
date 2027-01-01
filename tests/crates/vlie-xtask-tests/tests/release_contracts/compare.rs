// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_xtask_release::pgo::compare::*;
    use vlie_xtask_release::release::passes::Passes;

    #[test]
    fn the_best_runs_are_compared() {
        let both = Passes {
            pgo: true,
            bolt: true,
        };
        let comparison = compare(
            "linux-x64-glibc".to_owned(),
            both,
            vec![1200, 1000],
            vec![900, 800],
        )
        .unwrap();
        assert_eq!(comparison.baseline_ms, 1000);
        assert_eq!(comparison.optimized_ms, 800);
        let json = serde_json::to_value(&comparison).unwrap();
        assert_eq!(json["ratio"], 0.8);
        assert_eq!(json["schema_version"], 1);
        // The report of the release reads these.
        assert_eq!(json["platform"], "linux-x64-glibc");
        assert_eq!(json["passes"], serde_json::json!(["PGO", "BOLT"]));
        assert_eq!(json["runs"], 2);
        assert_eq!(json["baseline_ms"], 1000);
        assert_eq!(json["optimized_ms"], 800);
        assert_eq!(json["optimized_runs_ms"], serde_json::json!([900, 800]));
        let text = markdown(&comparison, both);
        assert!(text.starts_with("### PGO and BOLT against plain dist (linux-x64-glibc)\n"));
        assert!(text.contains("| binary | best of 2 (ms) |\n| --- | --- |\n"));
        assert!(text.contains("| baseline `dist` | 1000 |\n| PGO and BOLT | 800 |\n"));
        assert!(text.ends_with("Optimized / baseline wall time: 0.800\n"));
        // A build with one pass doesn't claim the other.
        let bolt = Passes {
            pgo: false,
            bolt: true,
        };
        let text = markdown(&comparison, bolt);
        assert!(text.starts_with("### BOLT against plain dist"));
        assert!(text.contains("| BOLT | 800 |\n") && !text.contains("PGO"));
        assert!(compare(String::new(), both, Vec::new(), Vec::new()).is_err());
        assert!(compare(String::new(), both, vec![0], vec![1]).is_err());
    }
}
