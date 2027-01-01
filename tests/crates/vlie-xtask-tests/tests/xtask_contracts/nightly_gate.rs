// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use serde_json::json;

    use serde_json::Value;
    use vlie_xtask::nightly::gate::*;

    fn night(id: u64, conclusion: &str, commit: &str) -> Value {
        json!({"id": id, "conclusion": conclusion, "head_sha": commit})
    }

    #[test]
    fn a_commit_that_passed_is_not_run_again() {
        let runs = [night(9, "success", "a"), night(8, "failure", "a")];
        assert!(passed_last(&runs, 10, "a"));
        assert!(!passed_last(&runs, 10, "b"));
    }

    #[test]
    fn a_failed_night_is_repeated() {
        let runs = [night(9, "failure", "a"), night(8, "success", "a")];
        assert!(!passed_last(&runs, 10, "a"));
        assert!(!passed_last(&[night(9, "timed_out", "a")], 10, "a"));
    }

    #[test]
    fn a_cancelled_night_and_the_current_run_do_not_count() {
        let runs = [
            night(10, "success", "a"),
            night(9, "cancelled", "a"),
            night(8, "success", "a"),
        ];
        assert!(passed_last(&runs, 10, "a"));
        assert!(!passed_last(&runs[..2], 10, "a"));
        assert!(!passed_last(&[], 10, "a"));
    }
}
