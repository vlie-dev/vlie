// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_oracle::oracle::javac::*;
    use vlie_oracle::oracle::parse::Level;

    /// REQ-9809: a run that ended before it compiled, or as nothing javac
    /// does, holds no verdict.
    #[test]
    fn only_an_exit_with_its_verdict_is_no_failure() {
        let rejected = "/p/A.java:1:1: compiler.err.cant.resolve: x\n1 error\n";
        assert_eq!(failure(Some(0), ""), None);
        assert_eq!(failure(Some(1), rejected), None);
        assert_eq!(
            failure(Some(1), "- compiler.err.warnings.and.werror\n"),
            None
        );
        let missing = "Error: Could not find or load main class FullPathJavac\n";
        assert_eq!(
            failure(Some(1), missing),
            Some(vec![
                "javac exited with 1 and printed no error: Error: Could not find or load main \
                 class FullPathJavac"
                    .to_string()
            ])
        );
        let warned = "/p/A.java:1:1: compiler.warn.raw.class.use: x\n";
        assert!(failure(Some(1), warned).is_some());
    }

    /// REQ-9809: a run javac exits from before compiling reports its
    /// `error:` lines; one that compiled, with or without errors, reports none.
    #[test]
    fn a_run_javac_did_not_start_is_a_failure() {
        let usage = "error: release version 26 not supported\nUsage: javac <options> <source files>\nuse --help for a list of possible options\n";
        assert_eq!(
            failure(Some(2), usage),
            Some(vec!["error: release version 26 not supported".to_string()])
        );
        let removed = "- compiler.warn.source.no.bootclasspath: 7\n- compiler.err.option.removed.source: 7, 8\n";
        assert_eq!(
            failure(Some(2), removed),
            Some(vec![
                "- compiler.err.option.removed.source: 7, 8".to_string()
            ])
        );
        assert_eq!(
            failure(Some(4), ""),
            Some(vec!["javac exited with 4".to_string()])
        );
        assert_eq!(
            failure(
                Some(3),
                "\nAn exception has occurred in the compiler\n  at x\n"
            ),
            Some(vec![
                "javac exited with 3: An exception has occurred in the compiler".to_string()
            ])
        );
        assert_eq!(
            failure(None, "Terminated\n"),
            Some(vec!["javac was killed by a signal: Terminated".to_string()])
        );
        assert_eq!(
            failure(Some(1), "A.java:1:1: compiler.err.x\n1 error\n"),
            None
        );
        assert_eq!(failure(Some(0), ""), None);
    }

    /// REQ-9791: a diagnostic that names no line of a file is kept by its key.
    #[test]
    fn a_diagnostic_is_read_by_what_it_names() {
        let printed = Printed::read(
            "/p/A.java:1:2: compiler.err.cant.resolve: x\n\
             - compiler.warn.option.obsolete.source: 8\n\
             X.class:-:-: compiler.warn.annotation.method.not.found: a, b\n\
             - compiler.note.unchecked.filename: A.java\n\
             1 error\n",
        );
        assert_eq!(printed.placed.len(), 1);
        assert_eq!(
            printed.unattributed,
            ["compiler.warn.option.obsolete.source: 8"]
        );
        assert_eq!(
            printed.of_class_files,
            [(
                Level::Warning,
                "compiler.warn.annotation.method.not.found".to_string()
            )]
        );
    }
}
