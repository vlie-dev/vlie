// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_documentation_java::doc_comment::MissingDocumentationCheck;
use vlie_analysis_semantic_context::semantic::{SemanticCheck, SemanticContext};
use vlie_diagnostics::DiagnosticKind as K;
use vlie_salsa::Language;
use vlie_test_mocks::TestDb;

use super::{at, check, enable, findings, fixture, kinds, set_javac_flags};

#[test]
fn doclint_missing_is_opt_in_and_each_kind_is_independent() {
    let (mut db, file) = fixture("class Plain {}");
    assert!(check(&db, file, MissingDocumentationCheck).is_empty());
    enable(&mut db, &[K::DocMissingComment]);
    assert_eq!(
        kinds(&check(&db, file, MissingDocumentationCheck)),
        [K::DocMissingComment]
    );
    enable(&mut db, &[K::DocDefaultConstructor]);
    assert_eq!(
        kinds(&check(&db, file, MissingDocumentationCheck)),
        [K::DocDefaultConstructor]
    );
}

#[test]
fn undocumented_declarations_report_at_their_keyword_or_name() {
    let source = "interface A { int x = 1, y = 2; enum E { RED, /** Green. */ GREEN }\n\
                  /** Explicit docs. */ class C { C() {} static int f() {return 1;} } }";
    let found = findings(source, MissingDocumentationCheck);
    assert!(found.iter().all(|d| d.kind == K::DocMissingComment));
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["interface", "x", "y", "enum", "RED", "C", "f"]
    );
}

#[test]
fn package_comments_are_required_only_in_package_info() {
    let mut db = TestDb::new();
    let (package, _) = db.add_file_at("p/package-info.java", "package p;", Language::Java);
    let (normal, _) = db.add_file_at(
        "p/A.java",
        "package p; /** A. */ interface A {}",
        Language::Java,
    );
    db.seal_workspace();
    enable(&mut db, &[K::DocMissingComment]);
    let found = check(&db, package, MissingDocumentationCheck);
    assert_eq!(kinds(&found), [K::DocMissingComment]);
    assert_eq!(at("package p;", &found[0]), "package");
    assert!(check(&db, normal, MissingDocumentationCheck).is_empty());
    db.set_file_text(package, "/** Package. */ package p;");
    assert!(check(&db, package, MissingDocumentationCheck).is_empty());
}

#[test]
fn local_classes_and_record_fields_are_not_documented_declarations() {
    let source = "/** R. */ record R() { static int field; /** M. */ static void m() { class Local { int x; } } }";
    assert!(findings(source, MissingDocumentationCheck).is_empty());
}

#[test]
fn empty_main_description_depends_on_actual_content_and_tags() {
    for (doc, expected) in [
        ("/** @since 1 */", true),
        ("/**\n * @author Ada\n */", true),
        ("/** This is a description.\n * @since 1\n */", false),
        ("/** @deprecated use another type */", false),
        ("/** */", false),
        ("/** {@inheritDoc} */", false),
        ("/// @since 1", true),
        ("/// Main description.\n/// @since 1", false),
    ] {
        let source = format!("{doc}\ninterface A {{}}");
        let found = findings(&source, MissingDocumentationCheck);
        assert_eq!(
            kinds(&found),
            if expected {
                vec![K::DocEmptyMainDescription]
            } else {
                vec![]
            },
            "{doc}"
        );
        if expected {
            assert_eq!(at(&source, &found[0]), "@");
        }
    }
}

#[test]
fn multiple_fields_share_one_comment() {
    let source = "/** A. */ interface A { /** @since 1 */ int x = 0, y = 1, z = 2; }";
    let found = findings(source, MissingDocumentationCheck);
    assert_eq!(kinds(&found), [K::DocEmptyMainDescription]);
    assert_eq!(at(source, &found[0]), "@");
}

#[test]
fn module_documentation_uses_the_first_module_keyword() {
    for (source, keyword) in [("module m {}", "module"), ("open module m {}", "open")] {
        let mut db = TestDb::new();
        let (file, _) = db.add_file_at("module-info.java", source, Language::Java);
        db.seal_workspace();
        enable(&mut db, &[K::DocMissingComment]);
        let found = check(&db, file, MissingDocumentationCheck);
        assert_eq!(kinds(&found), [K::DocMissingComment]);
        assert_eq!(at(source, &found[0]), keyword);
        db.set_file_text(file, &format!("/** Module. */ {source}"));
        assert!(check(&db, file, MissingDocumentationCheck).is_empty());
    }
}

#[test]
fn last_attached_documentation_comment_wins_and_markdown_runs_are_separate() {
    for (docs, expected) in [
        ("/** @since 1 */\n/** Description. */", false),
        ("/** Description. */\n/** @since 1 */", true),
        ("/// Description.\n/// @since 1", false),
        ("/// Description.\n\n/// @since 1", true),
    ] {
        let source = format!("{docs}\ninterface A {{}}");
        let found = findings(&source, MissingDocumentationCheck);
        assert_eq!(
            kinds(&found),
            if expected {
                vec![K::DocEmptyMainDescription]
            } else {
                vec![]
            },
            "{source}"
        );
    }
}

#[test]
fn doclint_missing_comment_checks_enum_constants_and_annotation_members_independently() {
    let source = "/** Enum. */ enum E { /** A. */ A, B; } /** Annotation. */ @interface Mark { /** Text. */ int value(); int option() default 0; }";
    let (mut db, file) = fixture(source);
    db.add_java("package java.lang; public class Object {}");
    db.seal_workspace();
    enable(&mut db, &[K::DocMissingComment]);
    let found = check(&db, file, MissingDocumentationCheck);
    assert_eq!(kinds(&found), [K::DocMissingComment; 2]);
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["B", "option"]
    );
}

#[test]
fn missing_doclint_group_obeys_javac_options_and_individual_diagnostic_disables() {
    let source = "/** Type. */ class A { /** Method. */ static void run(int x) {} }";
    let (mut db, file) = fixture(source);
    for (flag, expected) in [
        (
            "-Xdoclint:missing",
            &[K::DocDefaultConstructor, K::DocMissingParam][..],
        ),
        ("-Xdoclint:reference", &[]),
        ("-Xdoclint:none", &[]),
    ] {
        set_javac_flags(&mut db, &[flag]);
        assert_eq!(
            kinds(&check(&db, file, MissingDocumentationCheck)),
            expected,
            "{flag}"
        );
    }
    set_javac_flags(&mut db, &["-Xdoclint:missing"]);
    let config = vlie_salsa::DiagnosticsConfig::new(
        db.db(),
        [K::DocMissingParam.code().to_string()]
            .into_iter()
            .collect(),
        Default::default(),
        Default::default(),
        Default::default(),
        true,
        None,
        None,
    );
    db.db_mut().set_diagnostics_config(config);
    assert_eq!(
        kinds(&check(&db, file, MissingDocumentationCheck)),
        [K::DocDefaultConstructor]
    );
}

#[test]
fn missing_documentation_visitor_contract_and_disabled_noop() {
    let (mut db, file) = fixture("class Sample {}");
    assert_eq!(
        MissingDocumentationCheck.name(),
        "MissingDocumentationCheck"
    );
    assert_eq!(
        MissingDocumentationCheck.codes(),
        &[
            K::DocMissingComment,
            K::DocDefaultConstructor,
            K::DocEmptyMainDescription,
            K::DocMissingParam,
        ]
    );
    let mut visitor = MissingDocumentationCheck.visitor();
    assert_eq!(visitor.interested_kinds().len(), 1);
    let mut out = Vec::new();
    {
        let cx = SemanticContext::new(db.db(), file);
        visitor.visit(&cx.cst_root(), &cx, &mut out);
    }
    assert!(out.is_empty());

    enable(&mut db, &[K::DocMissingComment]);
    {
        let cx = SemanticContext::new(db.db(), file);
        visitor.visit(&cx.cst_root(), &cx, &mut out);
    }
    assert_eq!(kinds(&out), [K::DocMissingComment]);
}

#[test]
fn doclint_missing_access_modifiers_nowarn_and_suppression_names() {
    let source = "class Sample { /** @since 1 */ static void run(int count) {} }";
    let (mut db, file) = fixture(source);
    let all_four = [
        K::DocDefaultConstructor,
        K::DocMissingComment,
        K::DocEmptyMainDescription,
        K::DocMissingParam,
    ];
    for (flags, active) in [
        (&["-Xdoclint"][..], true),
        (&["-Xdoclint:all"][..], true),
        (&["-Xdoclint:missing/private"][..], true),
        (&["-Xdoclint:none", "-Xdoclint"][..], true),
        (&["-Xdoclint:all,-missing"][..], false),
        (&["-Xdoclint:all", "-Xdoclint:-missing"][..], false),
        (&["-Xdoclint:missing/package"][..], false),
        (&["-Xdoclint:missing/protected"][..], false),
        (&["-Xdoclint:missing/public"][..], false),
        (&["-Xdoclint", "-nowarn"][..], false),
    ] {
        set_javac_flags(&mut db, flags);
        assert_eq!(
            kinds(&check(&db, file, MissingDocumentationCheck)),
            if active { all_four.to_vec() } else { vec![] },
            "flags: {flags:?}"
        );
    }

    for kind in all_four {
        let sev = kind.default_severity();
        assert!(kind.suppressed_by_lint_or_code("doclint", sev));
        assert!(kind.suppressed_by_lint_or_code("doclint:missing", sev));
        assert!(kind.suppressed_by_lint_or_code("doclint:syntax,missing", sev));
        assert!(kind.suppressed_by_lint_or_code(kind.code(), sev));
        assert!(!kind.suppressed_by_lint_or_code("doclint:reference", sev));
        assert!(!kind.suppressed_by_lint_or_code("all", sev));
    }
}

#[test]
fn undocumented_record_and_annotation_interface_report_at_declaration_keywords() {
    let source = "record Sample(int value) {}\n\
                  @interface PlainMark {}\n\
                  @Deprecated public @interface AnnotatedMark { int count(); }";
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, MissingDocumentationCheck.codes());
    let found = check(&db, file, MissingDocumentationCheck);
    assert_eq!(kinds(&found), [K::DocMissingComment; 4]);
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["record", "interface", "interface", "count"]
    );
    assert_eq!(
        usize::from(found[1].range.start()),
        source.find("interface PlainMark").unwrap()
    );
    assert_eq!(
        usize::from(found[2].range.start()),
        source.find("interface AnnotatedMark").unwrap()
    );
}

#[test]
fn ordinary_block_comments_and_dangling_comments_do_not_satisfy_documentation() {
    let source = "/** Dangling before semicolon. */ ;\n\
                  /* Ordinary block comment. */ interface First {}\n\
                  /**/ interface EmptyTraditional {}\n\
                  // Regular line comment\n\
                  interface LineCommented {}\n\
                  @Deprecated /** Attached after annotation. */ interface AfterModifier {}\n\
                  /** Attached before annotation. */ @Deprecated interface BeforeModifier {}\n\
                  /** Trailing comment at EOF. */";
    let (mut db, file) = fixture(source);
    enable(&mut db, &[K::DocMissingComment]);
    let found = check(&db, file, MissingDocumentationCheck);
    assert_eq!(kinds(&found), [K::DocMissingComment; 3]);
    assert_eq!(
        found
            .iter()
            .map(|d| usize::from(d.range.start()))
            .collect::<Vec<_>>(),
        [
            source.find("interface First").unwrap(),
            source.find("interface LineCommented").unwrap(),
            source.find("interface AfterModifier").unwrap(),
        ]
    );
}

#[test]
fn mixed_traditional_and_markdown_comments_pick_the_final_attached_comment() {
    for (docs, expected) in [
        (
            "/** @since 1 */\n/// Summary.\n/// @param <T> Element.",
            vec![],
        ),
        (
            "/// Summary.\n/** @since 1 */",
            vec![K::DocEmptyMainDescription, K::DocMissingParam],
        ),
        (
            "/** Summary. */\n\n/// @since 1",
            vec![K::DocEmptyMainDescription, K::DocMissingParam],
        ),
        (
            "   ///   Indented summary.\n   ///\n   ///   @param <T> Element.",
            vec![],
        ),
    ] {
        let source = format!("{docs}\ninterface Box<T> {{}}");
        let found = findings(&source, MissingDocumentationCheck);
        assert_eq!(kinds(&found), expected, "{source}");
    }
}

#[test]
fn record_static_fields_skip_missing_comment_but_check_attached_main_description() {
    let source = "/** Record.\n * @param x Component.\n */ public record SampleRecord(int x) {\n\
                  public static int UNDOCUMENTED = 1;\n\
                  /** @since 1.0 */ public static int TAG_ONLY = 2;\n\
                  /** @deprecated Use another constant. */ public static int DEPRECATED = 3;\n\
                  /** Documented static field. */ public static int DOCUMENTED = 4;\n\
                  }";
    let found = findings(source, MissingDocumentationCheck);
    assert_eq!(kinds(&found), [K::DocEmptyMainDescription]);
    assert_eq!(at(source, &found[0]), "@");
    assert_eq!(
        usize::from(found[0].range.start()),
        source.find("@since 1.0").unwrap()
    );
}

#[test]
fn empty_comments_on_generic_types_and_records_skip_parameter_checks() {
    for source in [
        "/** */ class Box<T> { /** */ Box() {} }",
        "/** */ interface Mapper<A, B> {}",
        "/** */ record Pair<T>(T left, int right) {}",
        "/***/ interface Star<T> {}",
        "///\ninterface BlankMarkdown<T> {}",
    ] {
        assert!(
            findings(source, MissingDocumentationCheck).is_empty(),
            "{source}"
        );
    }
}

#[test]
fn inline_summary_and_return_count_as_main_description_while_block_return_does_not() {
    let source = "/** Holder. */ interface Holder {\n\
                  /** {@summary Computes.} */ static int summaryOnly(int x) { return x; }\n\
                  /** {@return Computed value.} */ static int inlineReturn(int y) { return y; }\n\
                  /** @return Computed value. */ static int blockReturn(int z) { return z; }\n\
                  /** @return {@inheritDoc} */ static int inheritedReturn(int w) { return w; }\n\
                  }";
    let found = findings(source, MissingDocumentationCheck);
    assert_eq!(
        kinds(&found),
        [
            K::DocMissingParam,
            K::DocMissingParam,
            K::DocEmptyMainDescription,
            K::DocMissingParam,
            K::DocEmptyMainDescription,
        ]
    );
    assert_eq!(
        found
            .iter()
            .filter(|d| d.kind == K::DocMissingParam)
            .map(|d| (at(source, d), d.args[0].as_str()))
            .collect::<Vec<_>>(),
        [
            ("summaryOnly", "x"),
            ("inlineReturn", "y"),
            ("blockReturn", "z"),
        ]
    );
}

#[test]
fn package_info_and_module_info_check_empty_main_description_and_deprecated_exemption() {
    let mut db = TestDb::new();
    let (pkg_info, _) = db.add_file_at(
        "p/package-info.java",
        "/** @since 1.0 */ package p;",
        Language::Java,
    );
    let (ordinary, _) = db.add_file_at(
        "p/Helper.java",
        "/** @since 1.0 */ package p; /** Helper. */ interface Helper {}",
        Language::Java,
    );
    let (mod_info, _) = db.add_file_at(
        "module-info.java",
        "/** @since 1.0 */ open module sample.mod {}",
        Language::Java,
    );
    db.seal_workspace();
    enable(&mut db, &[K::DocMissingComment, K::DocEmptyMainDescription]);

    assert_eq!(
        kinds(&check(&db, pkg_info, MissingDocumentationCheck)),
        [K::DocEmptyMainDescription]
    );
    assert!(check(&db, ordinary, MissingDocumentationCheck).is_empty());
    assert_eq!(
        kinds(&check(&db, mod_info, MissingDocumentationCheck)),
        [K::DocEmptyMainDescription]
    );

    db.set_file_text(pkg_info, "/** @deprecated Legacy package. */ package p;");
    db.set_file_text(
        mod_info,
        "/** @deprecated Legacy module. */ open module sample.mod {}",
    );
    assert!(check(&db, pkg_info, MissingDocumentationCheck).is_empty());
    assert!(check(&db, mod_info, MissingDocumentationCheck).is_empty());
}

#[test]
fn nameless_recovered_members_and_classes_do_not_emit_spurious_missing_warnings() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    let source = "/** Valid. */ class Valid { /** Ctor. */ Valid() {} void (int x) {} }\n\
                  /** Nameless class. */ class { void orphan() {} }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, MissingDocumentationCheck.codes());
    let found = check(&db, file, MissingDocumentationCheck);
    assert_eq!(kinds(&found), [K::DocDefaultConstructor]);
    assert_eq!(
        usize::from(found[0].range.start()),
        source.rfind("class {").unwrap()
    );
}
