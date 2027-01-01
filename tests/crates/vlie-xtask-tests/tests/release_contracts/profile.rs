// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_xtask_release::pgo::profile::*;


    #[test]
    fn each_scenario_gets_the_weight_that_makes_it_count_the_same() {
        assert_eq!(weights(&[9000, 300, 2000]), [1, 30, 5]);
        assert_eq!(weights(&[7, 7, 7]), [1, 1, 1]);
        assert_eq!(weights(&[1, u64::MAX]), [u64::MAX, 1]);
    }

    #[test]
    fn the_total_count_is_a_line_of_the_summary() {
        let summary = "Instrumentation level: IR\nTotal functions: 3\nTotal count: 42\n";
        assert_eq!(total_count(summary), Some(42));
        assert_eq!(total_count("Total functions: 3\n"), None);
    }
}
