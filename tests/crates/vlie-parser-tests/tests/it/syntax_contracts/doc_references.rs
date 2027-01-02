// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_diagnostics::DiagnosticKind::{
        self, DocRefAnnotationsNotAllowed, DocRefSyntaxError, DocRefUnexpectedInput,
    };
    use vlie_documentation_comment::parse;
    use vlie_documentation_comment::reference::{check_module, tokens};

    #[test]
    fn tokens_in_long_unicode_reference_keep_character_offsets() {
        let written = "é.".repeat(4096) + "名";
        let tokens = tokens(&written);
        assert_eq!(tokens.len(), 8193);
        for (index, (_, at)) in tokens.iter().enumerate() {
            assert_eq!(*at, index);
        }
        assert!(check_module(&written.chars().collect::<Vec<_>>(), 0, 8193).is_ok());
    }

    /// The only problem of `{@link <written>}` with `|` taken out, which must
    /// be at the `|`, the place javac 27 reports.
    fn assert_problem(written: &str, kind: DiagnosticKind) {
        let at = written.find('|').expect("the place of the problem");
        let comment = format!("/** {{@link {}}} */", written.replacen('|', "", 1));
        let doc = parse(&comment).expect("a documentation comment");
        let found: Vec<(DiagnosticKind, usize)> = doc
            .problems
            .iter()
            .map(|p| (p.kind, usize::from(p.range.start())))
            .collect();
        assert_eq!(found, [(kind, "/** {@link ".len() + at)], "{written}");
    }

    fn assert_no_problem(written: &str) {
        let doc = parse(&format!("/** {{@link {written}}} */")).expect("a documentation comment");
        assert_eq!(doc.problems, [], "{written}");
    }

    #[test]
    fn a_type_before_the_member_takes_no_annotation() {
        for written in [
            "|@Deprecated String",
            "|@Deprecated",
            "|@Deprecated @Override String",
            "|@Deprecated int",
            "|@Deprecated String#length()",
            "|@Deprecated#m",
            "|@Deprecated#m(int x y)",
            "java.base/|@Deprecated String",
            "|java.lang.@Deprecated String",
            "|java.lang.@Deprecated",
            "|@Deprecated O.P",
        ] {
            assert_problem(written, DocRefAnnotationsNotAllowed);
        }
        for written in ["String", "java.base/java.lang.String", "String#length()"] {
            assert_no_problem(written);
        }
    }

    #[test]
    fn the_last_annotated_part_of_a_type_is_reported() {
        for written in [
            "java.util.List<|@A String>",
            "Map<@A String,|@B String>",
            "Map<@A Map<|@B String,String>,String>",
            "Map<|u.@A Map<String,String>,String>",
            "Map<u.@A Map<@B String,|@C String>,String>",
            "Map<? extends |@A String,String>",
            "Map<|@A ? extends @B String,String>",
            "Map<|@A String[],int>",
            "Map<|u.v[]@A [],int>",
            "|List<@A X>[]@B[]",
            "|String@A[]",
            "#m(@A String,|@B String)",
            "#m(List<u.@A String>,|@B X)",
            "#m(|@A String @B [])",
            "#m(|List<@A String> @B [])",
            "#m(u.@A O<@B X>.@C I<|@D Y>)",
            "#m(|u.@A O.@B P)",
            "#m(|int @A ... )",
            "#m(é, |@A String)",
        ] {
            assert_problem(written, DocRefAnnotationsNotAllowed);
        }
        assert_no_problem("#m(List<? extends String>, String[], int...)");
    }

    #[test]
    fn text_past_an_annotated_type_is_reported_first() {
        assert_problem("List<@A String>|x", DocRefUnexpectedInput);
        assert_problem("List<@A String>|,", DocRefUnexpectedInput);
        assert_problem("@A|[]", DocRefUnexpectedInput);
        assert_problem("String[@A[|1]", DocRefUnexpectedInput);
        assert_problem("String[[|x", DocRefUnexpectedInput);
        // A parameter's place counts from the start of its list.
        assert_problem("#m(int, @A int| x y)", DocRefUnexpectedInput);
    }

    #[test]
    fn an_annotation_is_reported_before_a_syntax_error() {
        for written in [
            "|@Deprecated String[",
            "|@A String@A[",
            "|String[]@A[",
            "List<|@A String>@A[",
            "|String[@A[]",
            "|String@A[@B[]",
            "|String[[@B[]",
            "List<|@A String,>",
            "List<|@A>",
            "|@A#1",
            "#m(List<,>,|@A String)",
            "#m(|@A String, int@B)",
        ] {
            assert_problem(written, DocRefAnnotationsNotAllowed);
        }
        assert_problem("String[|", DocRefSyntaxError);
        assert_problem("#m(List<|,>)", DocRefSyntaxError);
    }

    #[test]
    fn an_annotation_after_a_type_lacks_its_dimension() {
        for written in [
            "String|@A",
            "String|@a.A#m",
            "List<String>|@A#m",
            "String[]|@A#m",
            "String@A[|",
            "String@A[|#m",
            "String[|@A",
            "String[|[",
            "String[|[]@B",
            "String[|@A[@B",
            "String@A[|[]",
            "#m(int|@A)",
            "#m(String|@A x)",
        ] {
            assert_problem(written, DocRefSyntaxError);
        }
    }
}
