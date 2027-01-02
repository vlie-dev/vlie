// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextSize;
use vlie_analysis_suppression::suppression::{
    Suppression, SuppressionSource, silenced_at, suppressions,
};
use vlie_diagnostics::{DiagnosticKind, Severity, SuppressionTool};
use vlie_salsa::TestDb;

fn java_suppressions(source: &str) -> Vec<Suppression> {
    let (db, file) = TestDb::single_java(source);
    suppressions(db.db(), file).to_vec()
}

fn kotlin_suppressions(source: &str) -> Vec<Suppression> {
    let (db, file) = TestDb::single_kotlin(source);
    suppressions(db.db(), file).to_vec()
}

fn names_of(suppression: &Suppression) -> Vec<&str> {
    suppression.names.iter().map(|s| s.as_str()).collect()
}

fn slice_of<'a>(source: &'a str, suppression: &Suppression) -> &'a str {
    let start = usize::from(suppression.scope.start());
    let end = usize::from(suppression.scope.end());
    &source[start..end]
}

fn offset_of(source: &str, needle: &str) -> TextSize {
    let pos = source
        .find(needle)
        .unwrap_or_else(|| panic!("missing needle {needle:?} in:\n{source}"));
    TextSize::from(pos as u32)
}

#[test]
fn a_checkstyle_range_can_start_and_end_on_one_line() {
    let single_line_closed =
        "class C {\n    int a = 1; // CHECKSTYLE:OFF\n    // CHECKSTYLE:ON\n    int b = 2;\n}\n";
    let found = java_suppressions(single_line_closed);
    assert_eq!(found.len(), 1);
    assert_eq!(
        found[0].source,
        SuppressionSource::Marker(SuppressionTool::Checkstyle),
    );
    assert!(found[0].names.is_empty());
    assert_eq!(
        slice_of(single_line_closed, &found[0]),
        "    int a = 1; // CHECKSTYLE:OFF\n",
    );
    assert!(silenced_at(
        &found,
        DiagnosticKind::UnusedImport,
        offset_of(single_line_closed, "int a = 1;"),
        Severity::Information,
    ));
    assert!(!silenced_at(
        &found,
        DiagnosticKind::UnusedImport,
        offset_of(single_line_closed, "// CHECKSTYLE:ON"),
        Severity::Information,
    ));
    assert!(!silenced_at(
        &found,
        DiagnosticKind::UnusedImport,
        offset_of(single_line_closed, "int b = 2;"),
        Severity::Information,
    ));

    let single_line_eof = "int only = 1; // CHECKSTYLE:OFF";
    let eof_found = java_suppressions(single_line_eof);
    assert_eq!(eof_found.len(), 1);
    assert_eq!(
        eof_found[0].source,
        SuppressionSource::Marker(SuppressionTool::Checkstyle),
    );
    assert_eq!(slice_of(single_line_eof, &eof_found[0]), single_line_eof);
}

#[test]
fn a_comment_covers_its_line_after_any_terminator() {
    for sep in ["\n", "\r\n", "\r"] {
        let java_source = format!("class C {{{sep}    int x = 1; // NOPMD: Rule1{sep}}}{sep}");
        let java_found = java_suppressions(&java_source);
        assert_eq!(java_found.len(), 1, "Java with separator {sep:?}");
        assert_eq!(
            java_found[0].source,
            SuppressionSource::Marker(SuppressionTool::Pmd),
        );
        assert_eq!(names_of(&java_found[0]), vec!["Rule1"]);
        assert_eq!(
            slice_of(&java_source, &java_found[0]),
            "    int x = 1; // NOPMD: Rule1",
            "Java scope with separator {sep:?}",
        );

        let kt_source =
            format!("class C {{{sep}    val x = 1 // NOSONAR: kotlin:S1128{sep}}}{sep}");
        let kt_found = kotlin_suppressions(&kt_source);
        assert_eq!(kt_found.len(), 1, "Kotlin with separator {sep:?}");
        assert_eq!(
            kt_found[0].source,
            SuppressionSource::Marker(SuppressionTool::Sonar),
        );
        assert_eq!(names_of(&kt_found[0]), vec!["kotlin:S1128"]);
        assert_eq!(
            slice_of(&kt_source, &kt_found[0]),
            "    val x = 1 // NOSONAR: kotlin:S1128",
            "Kotlin scope with separator {sep:?}",
        );

        let noinsp_source =
            format!("class C {{{sep}    // noinspection J50001{sep}    int y = 2;{sep}}}{sep}");
        let noinsp_found = java_suppressions(&noinsp_source);
        assert_eq!(noinsp_found.len(), 1, "noinspection with separator {sep:?}");
        assert_eq!(noinsp_found[0].source, SuppressionSource::Comment);
        assert_eq!(names_of(&noinsp_found[0]), vec!["J50001"]);
        assert_eq!(
            slice_of(&noinsp_source, &noinsp_found[0]),
            "    int y = 2;",
            "noinspection next-line scope with separator {sep:?}",
        );
    }
}

#[test]
fn noinspection_java_and_kotlin_parsing_and_scope_boundaries() {
    let java_source = concat!(
        "class C {\n",
        "    // noinspection J50001, unused\n",
        "    int lineOne;\n",
        "    // noinspection   A   B\tC\n",
        "    int lineTwo;\n",
        "    //   noinspection , X , , Y , \n",
        "    int lineThree;\n",
        "    // noinspection\n",
        "    int emptyIgnored;\n",
        "    // noinspection   ,  , \n",
        "    int commasOnlyIgnored;\n",
        "    // noinspectionFoo\n",
        "    int missingSpaceIgnored;\n",
        "    // noinspection:J50001\n",
        "    int colonWithoutSpaceIgnored;\n",
        "}\n",
        "// noinspection LAST_LINE_NO_NEXT",
    );
    let found = java_suppressions(java_source);
    assert_eq!(found.len(), 3);

    assert_eq!(found[0].source, SuppressionSource::Comment);
    assert_eq!(names_of(&found[0]), vec!["J50001", "unused"]);
    assert_eq!(slice_of(java_source, &found[0]), "    int lineOne;");

    assert_eq!(found[1].source, SuppressionSource::Comment);
    assert_eq!(names_of(&found[1]), vec!["A", "B", "C"]);
    assert_eq!(slice_of(java_source, &found[1]), "    int lineTwo;");

    assert_eq!(found[2].source, SuppressionSource::Comment);
    assert_eq!(names_of(&found[2]), vec!["X", "Y"]);
    assert_eq!(slice_of(java_source, &found[2]), "    int lineThree;");

    // Comment line itself and lines after target are not covered.
    assert!(!silenced_at(
        &found,
        DiagnosticKind::UnusedImport,
        offset_of(java_source, "// noinspection J50001"),
        Severity::Information,
    ));
    assert!(silenced_at(
        &found,
        DiagnosticKind::UnusedImport,
        offset_of(java_source, "int lineOne;"),
        Severity::Information,
    ));
    assert!(!silenced_at(
        &found,
        DiagnosticKind::UnusedImport,
        offset_of(java_source, "int emptyIgnored;"),
        Severity::Information,
    ));

    // Trailing newline after noinspection yields an empty scope at EOF that covers nothing.
    let trailing_nl = "// noinspection J50001\n";
    let nl_found = java_suppressions(trailing_nl);
    assert_eq!(nl_found.len(), 1);
    assert!(nl_found[0].scope.is_empty());
    assert_eq!(usize::from(nl_found[0].scope.start()), trailing_nl.len());
    assert!(!silenced_at(
        &nl_found,
        DiagnosticKind::UnusedImport,
        TextSize::from(trailing_nl.len() as u32),
        Severity::Information,
    ));

    // Kotlin supports the exact same `// noinspection` rules.
    let kt_source = concat!(
        "class K {\n",
        "    // noinspection K50001, UnknownNullness\n",
        "    val item = 1\n",
        "    val next = 2\n",
        "}\n",
    );
    let kt_found = kotlin_suppressions(kt_source);
    assert_eq!(kt_found.len(), 1);
    assert_eq!(kt_found[0].source, SuppressionSource::Comment);
    assert_eq!(names_of(&kt_found[0]), vec!["K50001", "UnknownNullness"]);
    assert_eq!(slice_of(kt_source, &kt_found[0]), "    val item = 1");
}

#[test]
fn consecutive_noinspection_comments_each_cover_only_their_immediate_next_line() {
    let source = concat!(
        "class C {\n",
        "    // noinspection FirstRule\n",
        "    // noinspection SecondRule\n",
        "    int target;\n",
        "}\n",
    );
    let found = java_suppressions(source);
    assert_eq!(found.len(), 2);
    assert_eq!(names_of(&found[0]), vec!["FirstRule"]);
    assert_eq!(
        slice_of(source, &found[0]),
        "    // noinspection SecondRule"
    );
    assert_eq!(names_of(&found[1]), vec!["SecondRule"]);
    assert_eq!(slice_of(source, &found[1]), "    int target;");
}

#[test]
fn all_five_line_markers_colon_vs_remark_and_vlie_ignore_rules() {
    let java_source = concat!(
        "class Markers {\n",
        "    int a; // NOPMD\n",
        "    int b; // NOPMD remark without colon\n",
        "    int c; // NOPMD: UnusedLocalVariable, UnusedAssignment\n",
        "    int d; // NOPMD : SpacedColonRule\n",
        "    int e; // NOPMD:\n",
        "    int f; // NOSONAR\n",
        "    int g; // NOSONAR freeform justification\n",
        "    int h; // NOSONAR: java:S1481, squid:S1854\n",
        "    int i; // nosemgrep\n",
        "    int j; // nosemgrep explanation only\n",
        "    int k; // nosemgrep: java.lang.security.audit.rule1, rule2\n",
        "    int l; // skipcq\n",
        "    int m; // skipcq intentional code\n",
        "    int n; // skipcq: JAVA-W0001 JAVA-W0002\n",
        "    int o; // vlie:ignore\n",
        "    int p; // vlie:ignore: J50001, unused\n",
        "    int q; // vlie:ignore J50002 unused\n",
        "    int r; // vlie:ignore : J50003\n",
        "}\n",
    );
    let found = java_suppressions(java_source);
    let expected: [(SuppressionTool, &[&str], &str); 18] = [
        (SuppressionTool::Pmd, &[], "int a;"),
        (SuppressionTool::Pmd, &[], "int b;"),
        (
            SuppressionTool::Pmd,
            &["UnusedLocalVariable", "UnusedAssignment"],
            "int c;",
        ),
        (SuppressionTool::Pmd, &["SpacedColonRule"], "int d;"),
        (SuppressionTool::Pmd, &[], "int e;"),
        (SuppressionTool::Sonar, &[], "int f;"),
        (SuppressionTool::Sonar, &[], "int g;"),
        (
            SuppressionTool::Sonar,
            &["java:S1481", "squid:S1854"],
            "int h;",
        ),
        (SuppressionTool::Semgrep, &[], "int i;"),
        (SuppressionTool::Semgrep, &[], "int j;"),
        (
            SuppressionTool::Semgrep,
            &["java.lang.security.audit.rule1", "rule2"],
            "int k;",
        ),
        (SuppressionTool::DeepSource, &[], "int l;"),
        (SuppressionTool::DeepSource, &[], "int m;"),
        (
            SuppressionTool::DeepSource,
            &["JAVA-W0001", "JAVA-W0002"],
            "int n;",
        ),
        (SuppressionTool::Vlie, &[], "int o;"),
        (SuppressionTool::Vlie, &["J50001", "unused"], "int p;"),
        (SuppressionTool::Vlie, &["J50002", "unused"], "int q;"),
        (SuppressionTool::Vlie, &["J50003"], "int r;"),
    ];

    assert_eq!(found.len(), expected.len());
    for (suppression, (tool, expected_names, snippet)) in found.iter().zip(expected) {
        assert_eq!(suppression.source, SuppressionSource::Marker(tool));
        assert_eq!(names_of(suppression), expected_names);
        let scope = slice_of(java_source, suppression);
        assert!(scope.contains(snippet), "expected {snippet:?} in {scope:?}");
        assert!(
            !scope.ends_with('\n'),
            "line scope must not include newline: {scope:?}",
        );
    }

    // Verify all 5 line markers in Kotlin as well.
    let kt_source = concat!(
        "fun markers() {\n",
        "    val a = 1 // NOPMD: RuleA\n",
        "    val b = 2 // NOSONAR: kotlin:S1128\n",
        "    val c = 3 // nosemgrep: kt-rule\n",
        "    val d = 4 // skipcq: KT-001\n",
        "    val e = 5 // vlie:ignore K50001\n",
        "}\n",
    );
    let kt_found = kotlin_suppressions(kt_source);
    assert_eq!(kt_found.len(), 5);
    assert_eq!(
        kt_found[0].source,
        SuppressionSource::Marker(SuppressionTool::Pmd),
    );
    assert_eq!(names_of(&kt_found[0]), vec!["RuleA"]);
    assert_eq!(
        kt_found[1].source,
        SuppressionSource::Marker(SuppressionTool::Sonar),
    );
    assert_eq!(names_of(&kt_found[1]), vec!["kotlin:S1128"]);
    assert_eq!(
        kt_found[2].source,
        SuppressionSource::Marker(SuppressionTool::Semgrep),
    );
    assert_eq!(names_of(&kt_found[2]), vec!["kt-rule"]);
    assert_eq!(
        kt_found[3].source,
        SuppressionSource::Marker(SuppressionTool::DeepSource),
    );
    assert_eq!(names_of(&kt_found[3]), vec!["KT-001"]);
    assert_eq!(
        kt_found[4].source,
        SuppressionSource::Marker(SuppressionTool::Vlie),
    );
    assert_eq!(names_of(&kt_found[4]), vec!["K50001"]);
}

#[test]
fn marker_word_boundaries_case_sensitivity_and_prefix_position() {
    let rejected_java = concat!(
        "class Rejected {\n",
        "    int a; // NOPMDX\n",
        "    int b; // NOSONAR2\n",
        "    int c; // nosemgrep_extra\n",
        "    int d; // skipcq-1\n",
        "    int e; // vlie:ignore_extra\n",
        "    int f; // CHECKSTYLE:OFF2\n",
        "    int g; // CHECKSTYLE:ONX\n",
        "    int h; // nopmd\n",
        "    int i; // nosonar\n",
        "    int j; // NOSEMGREP\n",
        "    int k; // SKIPCQ\n",
        "    int l; // VLIE:IGNORE\n",
        "    int m; // checkstyle:off\n",
        "    int n; // NOINSPECTION J50001\n",
        "    int o; // note: NOPMD\n",
        "    int p; // see NOSONAR later\n",
        "}\n",
    );
    assert!(java_suppressions(rejected_java).is_empty());

    let rejected_kotlin = concat!(
        "fun rejected() {\n",
        "    val a = 1 // NOPMDX\n",
        "    val b = 2 // NOSONAR_EXTRA\n",
        "    val c = 3 // vlie:ignore2\n",
        "    val d = 4 // prefix vlie:ignore\n",
        "}\n",
    );
    assert!(kotlin_suppressions(rejected_kotlin).is_empty());

    let accepted_whitespace = concat!(
        "class Whitespace {\n",
        "    int a; //\t   NOPMD: Rule1\n",
        "    int b; //   vlie:ignore\tJ50001\n",
        "}\n",
    );
    let found = java_suppressions(accepted_whitespace);
    assert_eq!(found.len(), 2);
    assert_eq!(names_of(&found[0]), vec!["Rule1"]);
    assert_eq!(names_of(&found[1]), vec!["J50001"]);
}

#[test]
fn checkstyle_ranges_closed_nested_stray_unclosed_and_multiple() {
    let stray_only = "class Stray {\n    // CHECKSTYLE:ON\n    int x;\n}\n";
    assert!(java_suppressions(stray_only).is_empty());

    let nested_and_stray = concat!(
        "class Nested {\n",
        "    // CHECKSTYLE:ON\n",
        "    int before;\n",
        "    // CHECKSTYLE:OFF: MagicNumber\n",
        "    int insideFirst;\n",
        "    // CHECKSTYLE:OFF\n",
        "    int insideNested;\n",
        "    // CHECKSTYLE:ON: MagicNumber\n",
        "    int afterFirst;\n",
        "    // CHECKSTYLE:ON\n",
        "    int stillAfter;\n",
        "}\n",
    );
    let nested_found = java_suppressions(nested_and_stray);
    assert_eq!(nested_found.len(), 1);
    assert_eq!(
        nested_found[0].source,
        SuppressionSource::Marker(SuppressionTool::Checkstyle),
    );
    assert!(nested_found[0].names.is_empty());
    let scope = slice_of(nested_and_stray, &nested_found[0]);
    assert!(scope.starts_with("    // CHECKSTYLE:OFF: MagicNumber\n"));
    assert!(scope.contains("int insideFirst;"));
    assert!(scope.contains("int insideNested;"));
    assert!(!scope.contains("int before;"));
    assert!(!scope.contains("// CHECKSTYLE:ON: MagicNumber"));
    assert!(!scope.contains("int afterFirst;"));

    let multi_and_unclosed = concat!(
        "class Multi {\n",
        "    // CHECKSTYLE:OFF\n",
        "    int block1;\n",
        "    // CHECKSTYLE:ON\n",
        "    int gap1;\n",
        "    // CHECKSTYLE:OFF\n",
        "    int block2;\n",
        "    // CHECKSTYLE:ON\n",
        "    int gap2;\n",
        "    // CHECKSTYLE:OFF\n",
        "    int toEof;\n",
        "}\n",
    );
    let multi_found = java_suppressions(multi_and_unclosed);
    assert_eq!(multi_found.len(), 3);
    assert!(slice_of(multi_and_unclosed, &multi_found[0]).contains("int block1;"));
    assert!(!slice_of(multi_and_unclosed, &multi_found[0]).contains("int gap1;"));
    assert!(slice_of(multi_and_unclosed, &multi_found[1]).contains("int block2;"));
    assert!(!slice_of(multi_and_unclosed, &multi_found[1]).contains("int gap2;"));
    assert!(slice_of(multi_and_unclosed, &multi_found[2]).contains("int toEof;"));
    assert_eq!(
        usize::from(multi_found[2].scope.end()),
        multi_and_unclosed.len(),
    );

    let kt_checkstyle = concat!(
        "fun demo() {\n",
        "    // CHECKSTYLE:OFF\n",
        "    val x = 1\n",
        "    // CHECKSTYLE:ON\n",
        "    val y = 2\n",
        "}\n",
    );
    let kt_found = kotlin_suppressions(kt_checkstyle);
    assert_eq!(kt_found.len(), 1);
    assert_eq!(
        kt_found[0].source,
        SuppressionSource::Marker(SuppressionTool::Checkstyle),
    );
    assert!(slice_of(kt_checkstyle, &kt_found[0]).contains("val x = 1"));
    assert!(!slice_of(kt_checkstyle, &kt_found[0]).contains("val y = 2"));
}

#[test]
fn string_literals_block_comments_and_doc_comments_are_not_line_comments() {
    let java_source = r#"
/**
 * // noinspection J50001
 * // NOPMD
 * // CHECKSTYLE:OFF
 */
class NonLineComments {
    /* // NOPMD */
    /*
       // NOSONAR
       // nosemgrep
       // skipcq
       // vlie:ignore J50001
       // CHECKSTYLE:OFF
    */
    String s1 = "// NOPMD";
    String s2 = "// noinspection J50001";
    String s3 = "// NOSONAR: java:S1481";
    String block = """
            // NOPMD
            // NOSONAR
            // vlie:ignore J50001
            // CHECKSTYLE:OFF
            """;
}
"#;
    assert!(java_suppressions(java_source).is_empty());

    let kt_source = r#"
/**
 * // noinspection K50001
 * // NOPMD
 */
class KtNonLineComments {
    /* // NOPMD */
    /* outer /* // NOSONAR */ still block */
    val s1 = "// NOPMD"
    val s2 = "// noinspection K50001"
    val s3 = "// vlie:ignore K50001"
    val raw = """
        // NOPMD
        // NOSONAR
        // CHECKSTYLE:OFF
    """
}
"#;
    assert!(kotlin_suppressions(kt_source).is_empty());
}

#[test]
fn mixed_line_endings_unicode_and_eof_comment_without_newline() {
    let source = concat!(
        "class Mixed {\r\n",
        "    String greeting = \"日本語 café 🚀\"; // NOPMD: RuleUtf8\n",
        "    // noinspection J50001\r",
        "    int afterCr;\r\n",
        "    // CHECKSTYLE:OFF\r",
        "    int inCs;\n",
        "    // CHECKSTYLE:ON\r\n",
        "}\n",
        "// vlie:ignore J50002",
    );
    let found = java_suppressions(source);
    assert_eq!(found.len(), 4);

    assert_eq!(
        found[0].source,
        SuppressionSource::Marker(SuppressionTool::Pmd),
    );
    assert_eq!(names_of(&found[0]), vec!["RuleUtf8"]);
    assert_eq!(
        slice_of(source, &found[0]),
        "    String greeting = \"日本語 café 🚀\"; // NOPMD: RuleUtf8",
    );

    assert_eq!(found[1].source, SuppressionSource::Comment);
    assert_eq!(names_of(&found[1]), vec!["J50001"]);
    assert_eq!(slice_of(source, &found[1]), "    int afterCr;");

    assert_eq!(
        found[2].source,
        SuppressionSource::Marker(SuppressionTool::Checkstyle),
    );
    assert_eq!(
        slice_of(source, &found[2]),
        "    // CHECKSTYLE:OFF\r    int inCs;\n",
    );

    assert_eq!(
        found[3].source,
        SuppressionSource::Marker(SuppressionTool::Vlie),
    );
    assert_eq!(names_of(&found[3]), vec!["J50002"]);
    assert_eq!(slice_of(source, &found[3]), "// vlie:ignore J50002");
    assert_eq!(usize::from(found[3].scope.end()), source.len());
}
