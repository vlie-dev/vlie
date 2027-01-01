// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_xtask_release::release::version::*;


    #[test]
    fn release_metadata() {
        for text in [
            "0.0.2-pre-alpha",
            "0.1.0-alpha",
            "0.1.1-alpha",
            "0.22.0-beta",
            "0.23.0-rc",
            "1.0.0",
        ] {
            let v = parse(text).unwrap();
            assert_eq!(v.to_string(), text);
            assert_eq!(numeric(&v), text.split('-').next().unwrap());
        }
        assert_eq!(package(&parse("1.0.0").unwrap()), "1.0.0");
        assert_eq!(
            package(&parse("0.0.2-pre-alpha").unwrap()),
            "0.0.2~pre.alpha"
        );
        assert!(parse("1.0.0-rc").unwrap() < parse("1.0.0").unwrap());
        assert!(parse("0.1.0-alpha.2").is_err());
    }

    #[test]
    fn only_the_matching_completed_milestone_is_accepted() {
        let milestone = |title: &str, state: &str, open_issues: u64| Milestone {
            title: title.to_owned(),
            state: state.to_owned(),
            open_issues,
        };
        let closed = || milestone("v1.0.0", "closed", 0);

        let other = milestone("v2.0.0", "open", 8);
        check_milestone("v1.0.0", &[vec![other], vec![closed()]]).unwrap();
        for (pages, message) in [
            (vec![vec![]], "Expected one milestone named v1.0.0, found 0"),
            (
                vec![vec![milestone("v2.0.0", "closed", 0)]],
                "Expected one milestone named v1.0.0, found 0",
            ),
            (
                vec![vec![milestone("v1.0.0", "open", 0)]],
                "Milestone v1.0.0 is not closed (state: open)",
            ),
            (
                vec![vec![milestone("v1.0.0", "closed", 1)]],
                "Milestone v1.0.0 has open issues",
            ),
            (
                vec![vec![closed()], vec![closed()]],
                "Expected one milestone named v1.0.0, found 2",
            ),
        ] {
            let error = check_milestone("v1.0.0", &pages).unwrap_err();
            assert_eq!(error.to_string(), message);
        }
    }
}
