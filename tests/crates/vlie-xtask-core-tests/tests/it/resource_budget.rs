// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_xtask_core::slots::ResourceBudget;

#[test]
fn fair_share_reserves_host_headroom_and_two_jobs() {
    for (cpus, agents, expected) in [
        (0, 0, 2),
        (1, 1, 2),
        (2, 1, 2),
        (4, 1, 2),
        (8, 1, 6),
        (16, 1, 14),
        (16, 2, 7),
        (16, 4, 3),
        (16, 8, 2),
        (16, 16, 2),
    ] {
        assert_eq!(
            ResourceBudget::for_host(cpus, agents, None, None).jobs,
            expected,
            "{cpus}/{agents}"
        );
    }
}

#[test]
fn heavy_build_slots_are_bounded_by_host_capacity() {
    for (cpus, expected) in [(0, 1), (3, 1), (7, 1), (8, 2), (12, 3), (16, 4), (32, 4)] {
        assert_eq!(
            ResourceBudget::for_host(cpus, 1, None, None).build_slots,
            expected
        );
    }
}

#[test]
fn explicit_resource_overrides_apply_independently() {
    let budget = ResourceBudget::for_host(16, 4, Some(1), None);
    assert_eq!((budget.jobs, budget.build_slots), (1, 4));
    let budget = ResourceBudget::for_host(16, 4, None, Some(7));
    assert_eq!((budget.jobs, budget.build_slots), (3, 7));
    let budget = ResourceBudget::for_host(16, 4, Some(0), Some(0));
    assert_eq!((budget.jobs, budget.build_slots), (1, 1));
}

#[test]
fn a_count_that_is_no_positive_number_is_an_error() {
    use std::path::Path;
    use vlie_xtask_core::slots::AgentConfig;

    for variable in ["VLIE_VERIFY_JOBS", "VLIE_MAX_CONCURRENT_BUILDS"] {
        let parse = |value: &str| {
            AgentConfig::from_environment(16, None, Path::new("tmp"), |name| {
                (name == variable).then(|| value.into())
            })
        };
        let good = parse(" 6 ").unwrap();
        assert_eq!(
            if variable == "VLIE_VERIFY_JOBS" {
                good.jobs_override
            } else {
                good.max_builds_override
            },
            Some(6)
        );
        for value in [
            "",
            "0",
            "-1",
            "four",
            "4 jobs",
            "999999999999999999999999999999999",
        ] {
            let error = parse(value).err().unwrap().to_string();
            assert!(error.contains(variable), "{error}");
        }
    }
}

#[test]
fn explicit_agent_configuration_precedes_environment_and_defaults() {
    use std::path::Path;
    use vlie_xtask_core::slots::AgentConfig;

    let empty = AgentConfig::from_environment(8, None, Path::new("tmp"), |_| None).unwrap();
    assert_eq!(empty.directory, Path::new("tmp/vlie-agent-slots"));
    assert_eq!(empty.total_cpus, 8);
    assert_eq!(empty.jobs_override, None);
    assert_eq!(empty.max_builds_override, None);
    let configured =
        AgentConfig::from_environment(16, Some(3), Path::new("tmp"), |name| match name {
            "VLIE_AGENT_SLOTS_DIR" => Some("shared".into()),
            "VLIE_VERIFY_JOBS" => Some("9".into()),
            "VLIE_MAX_CONCURRENT_BUILDS" => Some("2".into()),
            _ => None,
        })
        .unwrap();
    assert_eq!(configured.directory, Path::new("shared"));
    assert_eq!(configured.jobs_override, Some(3));
    assert_eq!(configured.max_builds_override, Some(2));
}
