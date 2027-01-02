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

#[test]
fn release_numbers_cannot_be_reused_across_stages_or_invalid_release_tags() {
    use vlie_xtask_release::release::version::*;

    let versions = tagged("v0.1.0-alpha\n v1.2.3-unknown \nno-prefix\nvgarbage\nv2.0.0+build\n");
    assert_eq!(versions.len(), 3);
    for suffix in ["", "-alpha", "-beta", "-rc", "-pre-alpha"] {
        assert!(check_reuse(&parse(&format!("0.1.0{suffix}")).unwrap(), &versions).is_err());
    }
    assert!(check_reuse(&parse("1.2.3").unwrap(), &versions).is_err());
    assert!(check_reuse(&parse("2.0.0").unwrap(), &versions).is_err());
    assert!(check_reuse(&parse("0.1.1-alpha").unwrap(), &versions).is_ok());
    for invalid in [
        "v1.0.0",
        "1.0",
        "01.0.0",
        "1.0.0+build",
        "1.0.0-BETA",
        "1.0.0-nightly",
    ] {
        assert!(parse(invalid).is_err(), "{invalid}");
    }
}

#[test]
fn release_version_command_writes_the_requested_field_and_reports_sink_failure() {
    use clap::Parser;
    use vlie_xtask_release::release::version::{VersionArgs, write_field};
    #[derive(Parser)]
    struct Call {
        #[command(flatten)]
        args: VersionArgs,
    }
    for (version, field, expected) in [
        ("1.2.3-beta", "numeric", "1.2.3\n"),
        ("1.2.3-beta", "prerelease", "true\n"),
        ("1.2.3", "prerelease", "false\n"),
    ] {
        let args = Call::try_parse_from(["version", version, field]).unwrap();
        let mut bytes = Vec::new();
        write_field(&args.args, &mut bytes).unwrap();
        assert_eq!(bytes, expected.as_bytes());
    }
    let args = Call::try_parse_from(["version", "bad", "numeric"]).unwrap();
    assert!(write_field(&args.args, &mut Vec::new()).is_err());
    let args = Call::try_parse_from(["version", "1.2.3", "numeric"]).unwrap();
    assert!(write_field(&args.args, &mut FailingSink).is_err());
}

struct FailingSink;
impl std::io::Write for FailingSink {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        Err(std::io::Error::other("sink failed"))
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
