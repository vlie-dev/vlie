// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_oracle::oracle::parse::*;


    #[test]
    fn javac_error_line_gives_file_position_key_and_fragment() {
        let line = "A.java:2:22: compiler.err.prob.found.req: (compiler.misc.inconvertible.types: java.lang.String, int)";
        assert_eq!(
            parse_javac_line(line),
            Some(ToolDiagnostic {
                file: "A.java".to_string(),
                line: 2,
                column: 22,
                key: "compiler.err.prob.found.req".to_string(),
                level: Level::Error,
                fragment: Some("compiler.misc.inconvertible.types".to_string()),
                kind: None,
                span: None,
                related: Vec::new(),
                module: None,
            })
        );
    }

    #[test]
    fn javac_error_line_gives_symbol_kind() {
        let line = "A.java:4:14: compiler.err.cant.resolve.location: kindname.variable, undefinedVar, , , (compiler.misc.location: kindname.class, A, null)";
        let diagnostic = parse_javac_line(line).unwrap();
        assert_eq!(diagnostic.key, "compiler.err.cant.resolve.location");
        assert_eq!(diagnostic.kind.as_deref(), Some("variable"));
        assert_eq!(
            diagnostic.fragment.as_deref(),
            Some("compiler.misc.location")
        );
    }

    #[test]
    fn javac_warning_line_is_kept_at_warning_level() {
        let line = "A.java:3:14: compiler.warn.raw.class.use: java.util.List, java.util.List<E>";
        assert_eq!(
            parse_javac_line(line),
            Some(ToolDiagnostic {
                file: "A.java".to_string(),
                line: 3,
                column: 14,
                key: "compiler.warn.raw.class.use".to_string(),
                level: Level::Warning,
                fragment: None,
                kind: None,
                span: None,
                related: Vec::new(),
                module: None,
            })
        );
    }

    /// REQ-9949: a full path, one holding a `:` included, is the file.
    #[test]
    fn javac_line_with_a_full_path_gives_the_path() {
        let line =
            "C:\\p\\x\\A.java:3:14: compiler.warn.raw.class.use: java.util.List, java.util.List<E>";
        let diagnostic = parse_javac_line(line).unwrap();
        assert_eq!(diagnostic.file, "C:\\p\\x\\A.java");
        assert_eq!((diagnostic.line, diagnostic.column), (3, 14));
        assert_eq!(diagnostic.key, "compiler.warn.raw.class.use");
    }

    #[test]
    fn javac_warning_without_arguments_is_kept() {
        let diagnostic =
            parse_javac_line("P.java:1:65: compiler.warn.finally.cannot.complete").unwrap();
        assert_eq!(diagnostic.key, "compiler.warn.finally.cannot.complete");
        assert_eq!(diagnostic.level, Level::Warning);
        assert_eq!(diagnostic.fragment, None);
    }

    #[test]
    fn javac_note_and_summary_lines_are_ignored() {
        assert_eq!(
            parse_javac_line("- compiler.note.unchecked.filename: A.java"),
            None
        );
        assert_eq!(parse_javac_line("4 errors"), None);
        assert_eq!(parse_javac_line("7 warnings"), None);
    }

    #[test]
    fn kotlinc_error_line_gives_file_position_and_factory() {
        let line = "src/C.kt:2:14: error: [INITIALIZER_TYPE_MISMATCH] Initializer type mismatch: expected 'Int', actual 'String'.";
        assert_eq!(
            parse_kotlinc_line(line),
            Some(ToolDiagnostic::new(
                "src/C.kt".to_string(),
                2,
                14,
                "INITIALIZER_TYPE_MISMATCH".to_string(),
                Level::Error,
            ))
        );
    }

    #[test]
    fn kotlinc_warning_line_is_kept_at_warning_level() {
        let line = "W.kt:4:4: warning: [UNNECESSARY_NOT_NULL_ASSERTION] Unnecessary non-null assertion (!!) on a non-null receiver of type 'String'.";
        assert_eq!(
            parse_kotlinc_line(line),
            Some(ToolDiagnostic::new(
                "W.kt".to_string(),
                4,
                4,
                "UNNECESSARY_NOT_NULL_ASSERTION".to_string(),
                Level::Warning,
            ))
        );
    }

    /// The level is the one before the diagnostic's name, not one the
    /// message quotes.
    #[test]
    fn a_kotlinc_message_quoting_a_level_keeps_its_own() {
        let line = "W.kt:4:4: warning: [DEPRECATION] 'f' is deprecated. Prints: error: [X] y";
        let parsed = parse_kotlinc_line(line).unwrap();
        assert_eq!(
            (parsed.file.as_str(), parsed.key.as_str(), parsed.level),
            ("W.kt", "DEPRECATION", Level::Warning)
        );
    }

    #[test]
    fn kotlinc_source_and_caret_lines_are_ignored() {
        assert_eq!(parse_kotlinc_line("  z!!.length"), None);
        assert_eq!(parse_kotlinc_line("             ^"), None);
    }

    #[test]
    fn vlie_error_line_moves_to_one_based_position() {
        let line = r#"{"code":"J08001","file":"A.java","codeActions":[],"message":"m","range":{"end":{"character":24,"line":1},"start":{"character":20,"line":1}},"rule":null,"severity":"error"}"#;
        let mut expected = ToolDiagnostic::new(
            "A.java".to_string(),
            2,
            21,
            "J08001".to_string(),
            Level::Error,
        );
        expected.span = Some(Span {
            end: (2, 25),
            reported: None,
        });
        assert_eq!(parse_vlie_line(line).unwrap(), Some(expected));
    }

    #[test]
    fn vlie_related_locations_are_kept_one_based() {
        let line = r#"{"code":"J24011","file":"A.java","codeActions":[],"message":"m","range":{"end":{"character":19,"line":7},"start":{"character":8,"line":7}},"relatedInformation":[{"file":"A.java","message":"via","range":{"end":{"character":23,"line":11},"start":{"character":8,"line":11}}}],"rule":null,"severity":"warning"}"#;
        let parsed = parse_vlie_line(line).unwrap().unwrap();
        assert_eq!(
            parsed.related,
            [Related {
                file: "A.java".to_string(),
                start: (12, 9),
                end: (12, 24),
            }]
        );
        assert!(parsed.related[0].marks("A.java", (12, 22)));
        assert!(!parsed.related[0].marks("A.java", (12, 24)));
        assert!(!parsed.related[0].marks("B.java", (12, 22)));
    }

    #[test]
    fn vlie_range_marks_what_it_holds_and_what_it_records() {
        let line = r#"{"code":"J02009","file":"A.java","codeActions":[],"message":"m","range":{"end":{"character":24,"line":1},"start":{"character":20,"line":1}},"reportedAt":{"character":31,"line":1},"rule":null,"severity":"error"}"#;
        let parsed = parse_vlie_line(line).unwrap().unwrap();
        assert!(parsed.marks((2, 21)));
        assert!(parsed.marks((2, 24)));
        assert!(!parsed.marks((2, 25)), "the end is exclusive");
        assert!(parsed.marks((2, 32)), "the recorded position counts");
        assert!(!parsed.marks((2, 20)));
    }

    #[test]
    fn vlie_warning_is_kept_at_warning_level() {
        let line = r#"{"code":"K46001","file":"A.kt","codeActions":[],"message":"m","range":{"end":{"character":2,"line":0},"start":{"character":1,"line":0}},"rule":null,"severity":"warning"}"#;
        let parsed = parse_vlie_line(line).unwrap();
        assert_eq!(parsed.map(|d| d.level), Some(Level::Warning));
    }

    #[test]
    fn vlie_hint_is_ignored() {
        let line = r#"{"code":"K46001","file":"A.kt","codeActions":[],"message":"m","range":{"end":{"character":2,"line":0},"start":{"character":1,"line":0}},"rule":null,"severity":"hint"}"#;
        assert_eq!(parse_vlie_line(line).unwrap(), None);
    }

    /// A line that is neither a diagnostic nor a record the report knows is
    /// one the comparison would lose.
    #[test]
    fn a_vlie_line_that_is_no_diagnostic_is_an_error_unless_a_known_record() {
        for record in [
            r#"{"file":"A.java","text_source":"class file"}"#,
            r#"{"skipped_extensions":[".vlie/extensions/own"],"message":"not trusted"}"#,
        ] {
            assert_eq!(parse_vlie_line(record).unwrap(), None, "{record}");
        }
        let unknown = r#"{"file":"A.java","severity":"fatal","code":"J05014","range":{"start":{"line":0,"character":0},"end":{"line":0,"character":1}}}"#;
        for line in [r#"{"file":"A.java","seve"#, "{}", "panicked", unknown] {
            assert!(parse_vlie_line(line).is_err(), "{line}");
        }
    }

    #[test]
    fn a_kotlinc_message_at_no_position_is_counted_by_its_name_or_level() {
        for (line, key) in [
            (
                "warning: language version 2.1 is deprecated",
                Some("warning"),
            ),
            ("error: [NO_MAIN] no main", Some("NO_MAIN")),
            ("A.kt:1:2: warning: unnamed", Some("warning")),
            ("    println(\"x: error: y\")", None),
            ("exception: java.lang.Error", None),
        ] {
            assert_eq!(unplaced_kotlinc_key(line).as_deref(), key, "{line}");
        }
    }
}
