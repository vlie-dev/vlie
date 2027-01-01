// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) mod cases {
    use vlie_xtask_verify::check_jobs::{Run, describe_difference};

    #[test]
    fn a_run_that_did_not_analyze_the_project_is_not_a_result() {
        assert!(Run::new(Some(0), b"").is_some());
        assert!(Run::new(Some(1), b"error").is_some());
        assert_eq!(Run::new(Some(2), b"same"), None);
        assert_eq!(Run::new(Some(101), b""), None);
        assert_eq!(Run::new(None, b""), None);
    }

    #[test]
    fn runs_differing_only_in_exit_status_differ() {
        let clean = Run::new(Some(0), b"same");
        let failed = Run::new(Some(1), b"same");
        assert_ne!(clean, failed);
        let report = clean
            .zip(failed)
            .map(|(a, b)| describe_difference("p", "1", &a, "2", &b));
        assert!(report.is_some_and(|r| r.contains("exit status: 0 and 1")));
    }
}
