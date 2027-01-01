// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_xtask::nightly::parts::*;


    #[test]
    fn every_result_but_success_is_a_failure() {
        let needs = r#"{"a": {"result": "success"}, "b": {"result": "failure"},
            "c": {"result": "cancelled"}, "d": {"result": "skipped"}, "e": {"result": "other"}}"#;
        assert_eq!(
            to_line(&failures(needs).unwrap()),
            "b=failed c=cancelled d=skipped e=failed"
        );
        for needs in ["{}", "", r#"{"a | @b": {"result": "success"}}"#] {
            assert!(failures(needs).is_err(), "{needs}");
        }
    }

    #[test]
    fn the_parts_that_the_report_names_stand_for_it() {
        let line = |result: &str, failed: &str| {
            let needs = serde_json::json!({
                "corpora": {"result": "cancelled", "outputs": {}},
                "memory": {"result": "success", "outputs": {}},
                "report": {"result": result, "outputs": {"failed": failed}},
            });
            failures(&needs.to_string()).map(|failures| to_line(&failures))
        };
        assert_eq!(
            line("failure", "corpora memory").unwrap(),
            "corpora=cancelled memory=failed"
        );
        for (result, failed, own) in [
            ("failure", "", "failed"),
            ("failure", "memory report", "failed"),
            ("cancelled", "memory", "cancelled"),
            ("skipped", "", "skipped"),
        ] {
            let expected = format!("corpora=cancelled report={own}");
            assert_eq!(line(result, failed).unwrap(), expected, "{result} {failed}");
        }
        assert!(line("failure", "a|b").is_err());
    }

    #[test]
    fn a_line_holds_only_what_may_fail() {
        for line in ["", "corpora=failed oracle=cancelled", "memory=skipped"] {
            assert_eq!(to_line(&from_line(line).unwrap()), line);
        }
        for line in [
            "build-and-test=failed",
            "report=failed",
            "corpora",
            "corpora=@someone",
            "corpora=",
        ] {
            assert!(from_line(line).is_err(), "{line}");
        }
    }
}
