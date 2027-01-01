// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_xtask::ci::gate::*;


    fn verdict(results: &[(&str, &str)], expected: &[&str]) -> Vec<String> {
        let jobs = results
            .iter()
            .map(|(name, result)| {
                let result = (*result).to_owned();
                ((*name).to_owned(), Job { result })
            })
            .collect();
        problems(&jobs, &expected.iter().copied().collect())
    }

    #[test]
    fn an_unselected_job_may_be_skipped_and_a_selected_one_may_not() {
        let results = [("changes", "success"), ("guide", "skipped")];
        assert!(verdict(&results, &["changes"]).is_empty());
        assert_eq!(
            verdict(&results, &["changes", "guide"]),
            ["guide was selected and didn't run"]
        );
    }

    #[test]
    fn a_failed_or_cancelled_job_fails_the_gate_selected_or_not() {
        for result in ["failure", "cancelled"] {
            for expected in [&["guide"][..], &[]] {
                assert_eq!(
                    verdict(&[("guide", result)], expected),
                    [format!("guide ended with {result}")]
                );
            }
        }
    }

    #[test]
    fn a_selected_job_that_is_not_needed_fails_the_gate() {
        assert_eq!(verdict(&[("changes", "success")], &["editors"]).len(), 1);
    }
}
