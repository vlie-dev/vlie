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

#[test]
fn a_comparison_requires_one_result_from_each_engine_in_every_round() {
    use vlie_xtask_release::{pgo::compare::compare, release::passes::Passes};

    let comparison = |baseline, optimized| {
        compare(
            "linux-x64-glibc".to_owned(),
            Passes::default(),
            baseline,
            optimized,
        )
    };
    for (baseline, optimized) in [(vec![10, 11], vec![9]), (vec![10], vec![9, 8])] {
        assert!(comparison(baseline, optimized).is_err());
    }
}

#[test]
fn a_measurement_alternates_engines_and_writes_only_a_completed_comparison() {
    use std::path::Path;
    use vlie_test_mocks::{xtask_effects::MemoryFileSystem, xtask_external::ScriptedCalls};
    use vlie_xtask_core::filesystem::{ReadFileSystem, effects::FileSystem};
    use vlie_xtask_release::{
        pgo::compare::{MeasurePlan, measure},
        release::passes::Passes,
    };

    let baseline = Path::new("/baseline");
    let optimized = Path::new("/optimized");
    let report = Path::new("/report.json");
    let plan = || MeasurePlan {
        baseline,
        optimized,
        runs: 2,
        platform: "linux",
        passes: Passes {
            pgo: true,
            bolt: false,
        },
        json: Some(report),
    };
    let mut files = MemoryFileSystem::default();
    for binary in [baseline, optimized] {
        files.put_file(binary, "binary");
        files.set_executable(binary).unwrap();
    }
    let mut times = ScriptedCalls::new([Ok(1000), Ok(750), Ok(800), Ok(650)]);
    let comparison = measure(&mut files, &plan(), |binary| {
        times.call(binary.to_owned()).unwrap()
    })
    .unwrap();
    assert_eq!(times.calls(), [baseline, optimized, baseline, optimized]);
    assert_eq!(
        (comparison.baseline_ms, comparison.optimized_ms),
        (800, 650)
    );
    let text = files.read_text(report).unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&text).unwrap()["runs"],
        2
    );
    files.remove_file(report).unwrap();
    let mut times = ScriptedCalls::new([Ok(1000), Err(anyhow::anyhow!("failed"))]);
    assert!(
        measure(&mut files, &plan(), |binary| times
            .call(binary.to_owned())
            .unwrap())
        .is_err()
    );
    assert!(files.file_len(report).is_none());
    files.remove_file(optimized).unwrap();
    assert!(measure(&mut files, &plan(), |_| panic!("run")).is_err());
    let mut invalid = plan();
    invalid.runs = 0;
    assert!(measure(&mut files, &invalid, |_| panic!("run")).is_err());
}
