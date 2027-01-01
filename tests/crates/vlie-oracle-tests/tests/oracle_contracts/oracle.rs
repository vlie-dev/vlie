// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::{fs, path::Path};
    use vlie_oracle::oracle::*;

    /// The lock sits beside the whole name of the directory it guards, so two
    /// directories whose names differ after a dot don't share one.
    #[test]
    fn a_staging_directory_is_locked_beside_its_whole_name() {
        let root = tempfile::tempdir().unwrap();
        let work = root.path().join("oracle.v1");
        fs::create_dir(&work).unwrap();
        fs::write(work.join("old"), "").unwrap();

        let _lock = clear_work(&work).unwrap();

        assert!(root.path().join("oracle.v1.lock").is_file());
        assert_eq!(fs::read_dir(&work).unwrap().count(), 0);
    }

    /// REQ-9704: the report names every kotlinc that gave a verdict.
    #[test]
    fn the_report_names_every_kotlinc_that_ran() {
        assert_eq!(kotlinc_versions([]), "not run");
        assert_eq!(kotlinc_versions(["2.4.20"]), "kotlinc-jvm 2.4.20");
        assert_eq!(
            kotlinc_versions(["2.1.0", "2.4.20"]),
            "kotlinc-jvm 2.1.0, 2.4.20"
        );
    }

    #[derive(clap::Parser)]
    struct Cli {
        #[command(flatten)]
        args: OracleArgs,
    }

    /// An example's `-Xlint:-classfile` turns off what the pinned javac has in
    /// that category: the notes on a missing enum constant from 27 on.
    #[test]
    fn a_disabled_lint_turns_off_what_its_javac_has_in_the_category() {
        use vlie_core::JavaVersion;
        use vlie_diagnostics::DiagnosticKind;
        let missing_constant = DiagnosticKind::UnknownEnumConstantReason.code();
        let future_attribute = DiagnosticKind::ClassFileFutureAttribute.code();
        for (compiler, disabled, level) in [
            (JavaVersion::V25, &["classfile".to_owned()][..], "warning"),
            (JavaVersion::V27, &["classfile".to_owned()], "off"),
            (JavaVersion::V27, &[], "warning"),
        ] {
            let toml = lints_toml(disabled, &[], compiler);
            let line = format!("{missing_constant} = \"{level}\"\n");
            assert!(toml.contains(&line), "{compiler:?} {disabled:?}");
            let off = toml.contains(&format!("{future_attribute} = \"off\"\n"));
            assert_eq!(off, !disabled.is_empty(), "{compiler:?} {disabled:?}");
        }
    }

    /// Without `--out` each mode has its own default; a given path is read
    /// against the workspace root, and an absolute one stands.
    #[test]
    fn the_report_path_is_out_or_the_modes_default() {
        let path = |args: &[&str]| {
            let line = ["oracle", "input"].iter().chain(args);
            <Cli as clap::Parser>::try_parse_from(line)
                .unwrap()
                .args
                .report_path(Path::new("/root"))
        };
        for (args, expected) in [
            (&[][..], "/root/target/oracle/report.json"),
            (&["--kotlin-testdata"], "/root/target/oracle/report.json"),
            (&["--project"], "/root/target/oracle/project"),
            (
                &["--javac-examples"],
                "/root/target/oracle/examples/report.json",
            ),
            (&["--out", "r.json"], "/root/r.json"),
            (&["--project", "--out", "reports"], "/root/reports"),
            (&["--javac-examples", "--out", "/tmp/r.json"], "/tmp/r.json"),
        ] {
            assert_eq!(path(args), Path::new(expected), "{args:?}");
        }
    }
}
