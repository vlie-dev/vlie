// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use vlie_analysis_documentation_java::doc_comment::DocReferenceCheck;
use vlie_analysis_semantic_context::semantic::{SemanticCheck, SemanticContext};
use vlie_diagnostics::{DiagnosticKind as K, Severity};
use vlie_salsa::{ClasspathCompleteness, Language};
use vlie_test_mocks::TestDb;

use super::{at, check, enable, findings, fixture, kinds, set_javac_flags};

#[test]
fn doclint_references_are_opt_in_and_respect_per_code_settings() {
    let (mut db, file) =
        fixture("/** @param x no parameter\n * @return nothing\n */ interface A {}");
    assert!(check(&db, file, DocReferenceCheck).is_empty());
    enable(&mut db, &[K::DocParamInvalid]);
    assert_eq!(
        kinds(&check(&db, file, DocReferenceCheck)),
        [K::DocParamInvalid]
    );
    enable(&mut db, &[K::DocReturnInvalid]);
    assert_eq!(
        kinds(&check(&db, file, DocReferenceCheck)),
        [K::DocReturnInvalid]
    );
}

#[test]
fn failed_import_silences_reference_errors_but_not_other_tag_errors() {
    let source =
        "import missing.Type; /** {@link Unknown}\n * @param x Invalid\n */ interface A {}";
    assert_eq!(
        kinds(&findings(source, DocReferenceCheck)),
        [K::DocParamInvalid]
    );
}

#[test]
fn references_in_one_shared_field_comment_are_emitted_once() {
    let source = "interface A { /** {@link int} */ int x = 1, y = 2; }";
    let found = findings(source, DocReferenceCheck);
    assert_eq!(kinds(&found), [K::UnresolvedDocReference]);
    assert_eq!(at(source, &found[0]), "int");
}

#[test]
fn service_tags_are_only_valid_in_module_comments() {
    for (tag, kind) in [
        ("provides", K::DocProvidesInvalid),
        ("uses", K::DocUsesInvalid),
    ] {
        let source = format!("/** A.\n * @{tag} A Service\n */ interface A {{}}");
        let found = findings(&source, DocReferenceCheck);
        assert_eq!(kinds(&found), [kind], "{source}");
        assert_eq!(at(&source, &found[0]), "@");
    }
    let source = "/** @uses Service Why */ module sample { uses Service; }";
    let mut db = TestDb::new();
    db.add_java("public interface Service {}");
    let (file, _) = db.add_file_at("module-info.java", source, Language::Java);
    db.seal_workspace();
    enable(&mut db, &[K::DocUsesInvalid, K::DocProvidesInvalid]);
    assert!(check(&db, file, DocReferenceCheck).is_empty());
}

#[test]
fn missing_service_reports_placement_and_reference_errors() {
    let source = "/** A.\n * @uses missing.Service Why\n */ interface A {}";
    let found = findings(source, DocReferenceCheck);
    assert_eq!(
        kinds(&found),
        [
            K::DocUsesInvalid,
            K::DocServiceNotFound,
            K::UnresolvedDocReference
        ]
    );
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["@", "@", "missing.Service"]
    );
}

#[test]
fn missing_module_has_own_warning_and_incomplete_classpath_silences_it() {
    let source = "/** {@link missing.module/p.Type} */ interface A {}";
    let (mut db, file) = fixture(source);
    enable(
        &mut db,
        &[K::DocRefInMissingModule, K::UnresolvedDocReference],
    );
    let found = check(&db, file, DocReferenceCheck);
    assert_eq!(kinds(&found), [K::DocRefInMissingModule]);
    assert_eq!(found[0].args[0], "missing.module");
    let incomplete = ClasspathCompleteness::new(db.db(), BTreeSet::from([file.file_id(db.db())]));
    db.db_mut().set_classpath_completeness(incomplete);
    assert!(check(&db, file, DocReferenceCheck).is_empty());
}

#[test]
fn doc_reference_ignores_absent_members_when_a_supertype_cannot_resolve() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    let (parent, _) = db.add_java("class Base extends Missing {}");
    let source = "/** {@link #lost()} */ class A extends Base {}";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::UnresolvedDocReference]);
    assert!(check(&db, file, DocReferenceCheck).is_empty());
    db.set_file_text(parent, "class Base {}");
    let found = check(&db, file, DocReferenceCheck);
    assert_eq!(kinds(&found), [K::UnresolvedDocReference]);
    assert_eq!(at(source, &found[0]), "#lost()");
    db.set_file_text(parent, "class Base { void lost() {} }");
    assert!(check(&db, file, DocReferenceCheck).is_empty());
}

#[test]
fn reference_errors_do_not_read_unattached_comments_or_local_declarations() {
    let source = "/** {@link int} */ import java.lang.Object; /** A. */ class A { /** M. */ void m() { /** {@link int} */ class Local {} } /** {@link int} */ static int field; }";
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::UnresolvedDocReference]);
    let found = check(&db, file, DocReferenceCheck);
    assert_eq!(kinds(&found), [K::UnresolvedDocReference]);
    assert_eq!(
        usize::from(found[0].range.start()),
        source.rfind("int}").unwrap()
    );
}

#[test]
fn doc_reference_array_rules_follow_compiler_version_instead_of_source_release() {
    let source = "/** {@link A[]} {@link A} {@link A[]#x} */ class A { int x; }";
    let (mut db, file) = fixture(source);
    enable(&mut db, &[K::UnresolvedDocReference]);
    for (compiler, count) in [(26, 0), (27, 2)] {
        let versions = vlie_core::TargetVersions {
            java: vlie_core::JavaVersion(25),
            java_compiler: vlie_core::JavaVersion(compiler),
            ..Default::default()
        };
        let input = vlie_salsa::LanguageVersions::new(db.db(), Default::default(), versions);
        db.db_mut().set_language_versions(input);
        let mut found = check(&db, file, DocReferenceCheck);
        found.sort_by_key(|d| d.range.start());
        assert_eq!(kinds(&found), vec![K::UnresolvedDocReference; count]);
        if count > 0 {
            assert_eq!(
                found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
                ["A[]", "A[]#x"]
            );
        }
    }
}

#[test]
fn failed_import_recovery_resolves_reference_and_retains_independent_tag_diagnostics() {
    let source = "import p.Type; /** {@link Type#present()} {@link Type#missing()}\n * @return Not a method\n */ class A {}";
    let (mut db, file) = fixture(source);
    enable(&mut db, &[K::UnresolvedDocReference, K::DocReturnInvalid]);
    assert_eq!(
        kinds(&check(&db, file, DocReferenceCheck)),
        [K::DocReturnInvalid]
    );
    let (imported, _) = db.add_java("package p; public class Type { public void present() {} }");
    db.seal_workspace();
    let mut found = check(&db, file, DocReferenceCheck);
    found.sort_by_key(|d| d.range.start());
    assert_eq!(
        kinds(&found),
        [K::UnresolvedDocReference, K::DocReturnInvalid]
    );
    assert_eq!(at(source, &found[0]), "Type#missing()");
    db.set_file_text(
        imported,
        "package p; public class Type { public void present() {} public void missing() {} }",
    );
    assert_eq!(
        kinds(&check(&db, file, DocReferenceCheck)),
        [K::DocReturnInvalid]
    );
}

#[test]
fn module_service_tags_report_each_missing_type_but_accept_resolved_services() {
    let source = "/** Module.\n * @uses api.Service Why\n * @provides api.Missing Why\n */ module sample { }";
    let mut db = TestDb::new();
    db.add_java("package api; public interface Service {}");
    let (file, _) = db.add_file_at("module-info.java", source, Language::Java);
    db.seal_workspace();
    enable(
        &mut db,
        &[
            K::DocServiceNotFound,
            K::UnresolvedDocReference,
            K::DocUsesInvalid,
            K::DocProvidesInvalid,
        ],
    );
    let found = check(&db, file, DocReferenceCheck);
    assert_eq!(
        kinds(&found),
        [K::DocServiceNotFound, K::UnresolvedDocReference]
    );
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["@", "api.Missing"]
    );
    db.add_java("package api; public interface Missing {}");
    db.seal_workspace();
    assert!(check(&db, file, DocReferenceCheck).is_empty());
}

#[test]
fn doc_reference_visitor_contract_and_disabled_noop() {
    let (mut db, file) = fixture("/** {@link int} */ interface Sample {}");
    assert_eq!(DocReferenceCheck.name(), "DocReferenceCheck");
    assert_eq!(DocReferenceCheck.codes().len(), 11);
    let mut visitor = DocReferenceCheck.visitor();
    assert_eq!(visitor.interested_kinds().len(), 1);
    let mut out = Vec::new();
    {
        let cx = SemanticContext::new(db.db(), file);
        visitor.visit(&cx.cst_root(), &cx, &mut out);
    }
    assert!(out.is_empty());

    enable(&mut db, &[K::UnresolvedDocReference]);
    {
        let cx = SemanticContext::new(db.db(), file);
        visitor.visit(&cx.cst_root(), &cx, &mut out);
    }
    assert_eq!(kinds(&out), [K::UnresolvedDocReference]);
}

#[test]
fn doclint_reference_options_access_levels_nowarn_and_suppression_rules() {
    let source = "/** {@link int} {@link absent.mod/p.Item} */ interface Sample {}";
    let (mut db, file) = fixture(source);
    for (flags, expected) in [
        (
            &["-Xdoclint"][..],
            vec![K::UnresolvedDocReference, K::DocRefInMissingModule],
        ),
        (
            &["-Xdoclint:all"][..],
            vec![K::UnresolvedDocReference, K::DocRefInMissingModule],
        ),
        (
            &["-Xdoclint:reference"][..],
            vec![K::UnresolvedDocReference, K::DocRefInMissingModule],
        ),
        (
            &["-Xdoclint:reference/private"][..],
            vec![K::UnresolvedDocReference, K::DocRefInMissingModule],
        ),
        (
            &["-Xdoclint:reference", "-nowarn"][..],
            vec![K::UnresolvedDocReference],
        ),
        (&["-Xdoclint:all,-reference"][..], vec![]),
        (&["-Xdoclint:reference/package"][..], vec![]),
        (&["-Xdoclint:reference/protected"][..], vec![]),
        (&["-Xdoclint:reference/public"][..], vec![]),
        (&["-Xdoclint:missing"][..], vec![]),
    ] {
        set_javac_flags(&mut db, flags);
        let mut found = check(&db, file, DocReferenceCheck);
        found.sort_by_key(|d| d.range.start());
        assert_eq!(kinds(&found), expected, "flags: {flags:?}");
    }

    for &kind in DocReferenceCheck.codes() {
        let sev = kind.default_severity();
        let is_warning = sev == Severity::Warning;
        assert_eq!(kind.suppressed_by_lint_or_code("doclint", sev), is_warning);
        assert_eq!(
            kind.suppressed_by_lint_or_code("doclint:reference", sev),
            is_warning
        );
        assert!(!kind.suppressed_by_lint_or_code("doclint:missing", sev));
        assert!(!kind.suppressed_by_lint_or_code("all", sev));
    }
}

#[test]
fn each_import_failure_kind_silences_reference_resolution_until_fixed() {
    let mut db = TestDb::new();
    db.add_java("package p; public class Present { public static int VALUE = 1; }");
    let body = "/** {@link Unknown} {@value #missing}\n * @param x misplaced\n */ interface A {}";
    for bad_import in [
        "import p.MissingClass;",
        "import missing.pkg.*;",
        "import static p.*;",
    ] {
        let (file, _) = db.add_java(&format!("{bad_import}\n{body}"));
        db.seal_workspace();
        enable(&mut db, DocReferenceCheck.codes());
        assert_eq!(
            kinds(&check(&db, file, DocReferenceCheck)),
            [K::DocParamInvalid],
            "{bad_import}"
        );
        db.set_file_text(file, &format!("import p.Present;\n{body}"));
        let mut found = check(&db, file, DocReferenceCheck);
        found.sort_by_key(|d| d.range.start());
        assert_eq!(
            kinds(&found),
            [
                K::UnresolvedDocReference,
                K::DocValueTagInvalid,
                K::UnresolvedDocReference,
                K::DocParamInvalid,
            ],
            "recovered from {bad_import}"
        );
    }

    let duplicate = format!("import p.Present;\nimport p.Present;\n{body}");
    let (dup_file, _) = db.add_java(&duplicate);
    db.seal_workspace();
    enable(&mut db, &[K::UnresolvedDocReference, K::DocParamInvalid]);
    assert_eq!(
        kinds(&check(&db, dup_file, DocReferenceCheck)).len(),
        3,
        "duplicate valid import must not silence reference errors"
    );
}

#[test]
fn incomplete_classpath_silences_unscoped_names_and_missing_modules_but_keeps_missing_class_members()
 {
    let source = "/** {@link UnscopedType} {@link absent.mod/p.Type} {@link Sample#missing()} {@link int} */ class Sample {}";
    let (mut db, file) = fixture(source);
    enable(&mut db, DocReferenceCheck.codes());
    let incomplete = ClasspathCompleteness::new(db.db(), BTreeSet::from([file.file_id(db.db())]));
    db.db_mut().set_classpath_completeness(incomplete);

    let mut found = check(&db, file, DocReferenceCheck);
    found.sort_by_key(|d| d.range.start());
    assert_eq!(kinds(&found), [K::UnresolvedDocReference; 2]);
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["Sample#missing()", "int"]
    );

    let complete = ClasspathCompleteness::new(db.db(), BTreeSet::new());
    db.db_mut().set_classpath_completeness(complete);
    let mut found = check(&db, file, DocReferenceCheck);
    found.sort_by_key(|d| d.range.start());
    assert_eq!(
        kinds(&found),
        [
            K::UnresolvedDocReference,
            K::DocRefInMissingModule,
            K::UnresolvedDocReference,
            K::UnresolvedDocReference,
        ]
    );
}

#[test]
fn compact_source_file_first_member_comment_resolves_against_its_own_declaration() {
    let mut db = TestDb::new();
    for stub in [
        "package java.lang; public class Object {}",
        "package java.lang; public final class String {}",
        "package java.lang; public class Throwable {}",
        "package java.lang; public class Exception extends Throwable {}",
        "package java.io; public class IOException extends java.lang.Exception {}",
    ] {
        db.add_java(stub);
    }
    let method_first = "/**\n * Computes status.\n * @param label input\n * @param typo unknown\n * @return status\n * @throws java.io.IOException declared\n * @throws Exception undeclared\n * @see #helper()\n * @see #missingHelper()\n */\nint compute(String label) throws java.io.IOException { return 0; }\n/** Helper. */ void helper() {}\n/** Entry. */ void main() {}";
    let (f1, _) = db.add_file_at("ComputeApp.java", method_first, Language::Java);
    let const_first = "/** Limit is {@value}. */\nfinal int LIMIT = 10;\n/** Bad {@value}. */\nint mutable = 2;\n/** Links {@value #LIMIT} and {@link #main()}. */\nvoid main() {}";
    let (f2, _) = db.add_file_at("ConstApp.java", const_first, Language::Java);
    db.seal_workspace();
    enable(&mut db, DocReferenceCheck.codes());

    let mut found1 = check(&db, f1, DocReferenceCheck);
    found1.sort_by_key(|d| d.range.start());
    assert_eq!(
        kinds(&found1),
        [
            K::DocParamNamesNoParameter,
            K::ThrowsTagForUndeclaredException,
            K::UnresolvedDocReference,
        ]
    );
    assert_eq!(
        found1
            .iter()
            .map(|d| at(method_first, d))
            .collect::<Vec<_>>(),
        ["typo", "Exception", "#missingHelper()"]
    );

    let found2 = check(&db, f2, DocReferenceCheck);
    assert_eq!(kinds(&found2), [K::DocValueTagInvalid]);
    assert_eq!(
        usize::from(found2[0].range.start()),
        const_first.find("/** Bad ").unwrap() + "/** Bad ".len()
    );
}

#[test]
fn package_comment_in_ordinary_source_file_is_checked_for_references_and_misplaced_tags() {
    let source = "/** {@link Missing}\n * @param x invalid\n */ package p;\n/** Normal. */ public class Normal {}";
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("p/Normal.java", source, Language::Java);
    db.seal_workspace();
    enable(&mut db, DocReferenceCheck.codes());
    let mut found = check(&db, file, DocReferenceCheck);
    found.sort_by_key(|d| d.range.start());
    assert_eq!(
        kinds(&found),
        [K::UnresolvedDocReference, K::DocParamInvalid]
    );
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["Missing", "@"]
    );
}

#[test]
fn service_tags_reject_primitive_and_missing_module_targets_and_accept_type_variables_as_elements()
{
    let mod_source = "/** Module.\n * @uses int\n * @provides boolean\n * @uses absent.mod/p.Srv\n */ module sample.srv {}";
    let mut db = TestDb::new();
    let (mod_file, _) = db.add_file_at("module-info.java", mod_source, Language::Java);
    let cls_source =
        "/** Class.\n * @param <T> type\n * @uses T\n * @provides int\n */ class Typed<T> {}";
    let (cls_file, _) = db.add_java(cls_source);
    db.seal_workspace();
    enable(&mut db, DocReferenceCheck.codes());

    let mut mod_found = check(&db, mod_file, DocReferenceCheck);
    mod_found.sort_by_key(|d| (d.range.start(), d.kind.code()));
    assert_eq!(
        kinds(&mod_found),
        [
            K::DocServiceNotFound,
            K::DocServiceNotFound,
            K::DocServiceNotFound,
            K::DocRefInMissingModule,
        ]
    );
    assert_eq!(mod_found[3].args[0], "absent.mod");

    let mut cls_found = check(&db, cls_file, DocReferenceCheck);
    cls_found.sort_by_key(|d| (d.range.start(), d.kind.code()));
    assert_eq!(
        kinds(&cls_found),
        [
            K::DocUsesInvalid,
            K::DocProvidesInvalid,
            K::DocServiceNotFound,
        ]
    );
}
