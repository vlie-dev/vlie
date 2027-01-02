// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::{GreenNodeBuilder, TextSize};
use vlie_core::{FileId, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_syntax::analysis::{ParentMap, SyntaxContext};
use vlie_syntax::parser::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use crate::modules::{
    at_release, direct_visit, find_check, offset_of, parse_root, raw, run_check, run_on_root, slice,
};

const RESTRICTED_CHECK: &str = "JRestrictedNameBelowRelease";
const YIELD_REF_CHECK: &str = "JYieldTypeReference";
const UNDERSCORE_BELOW_9_CHECK: &str = "JUnderscoreIdentifierBelowRelease9";
const FUTURE_YIELD_CHECK: &str = "JFutureYieldStatement";

fn arg_strs(diagnostic: &Diagnostic) -> Vec<&str> {
    diagnostic.args.iter().map(AsRef::as_ref).collect()
}

fn assert_single_restricted(
    source: &str,
    code: DiagnosticKind,
    release: u8,
    expected_range: &str,
    expected_arg: &str,
    expected_reported_at: TextSize,
) {
    let diagnostics = run_check(source, RESTRICTED_CHECK, code, at_release(release));
    assert_eq!(
        diagnostics.len(),
        1,
        "{source} @ {release}: {diagnostics:?}"
    );
    let diagnostic = &diagnostics[0];
    assert_eq!(slice(source, diagnostic.range), expected_range, "{source}");
    assert_eq!(arg_strs(diagnostic), [expected_arg], "{source}");
    assert_eq!(diagnostic.reported_at(), expected_reported_at, "{source}");
}

#[test]
fn var_type_uses_warn_below_java_ten_and_anchor_local_names() {
    let code = DiagnosticKind::RestrictedTypeNameBelowRelease;
    for (source, anchor) in [
        ("class A { var x; }", "var"),
        ("class A { var[] xs; }", "var"),
        ("class A { void m() { var x = 1; } }", "x"),
        ("class A { void m() { var[] xs = null; } }", "xs"),
        (
            "class A { void m(Iterable<String> xs) { for (var x : xs) {} } }",
            "x :",
        ),
        ("class A { Object f = (var x) -> x; }", "var"),
    ] {
        let reported = offset_of(source, anchor);
        assert_single_restricted(source, code, 8, "var", "var", reported);
        assert_single_restricted(source, code, 9, "var", "var", reported);
        assert!(run_check(source, RESTRICTED_CHECK, code, at_release(10)).is_empty());
    }
    for unchecked in [
        "class A { Object o = new var(); }",
        "class A { Object o = var.class; }",
    ] {
        assert!(
            run_check(unchecked, RESTRICTED_CHECK, code, at_release(9)).is_empty(),
            "{unchecked}"
        );
    }
}

#[test]
fn parameterized_var_type_reports_only_var_identifier_range() {
    let code = DiagnosticKind::RestrictedTypeNameBelowRelease;
    let field = "class A { var<String> x; }";
    let diagnostics = run_check(field, RESTRICTED_CHECK, code, at_release(9));
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(slice(field, diagnostics[0].range), "var");
    assert_eq!(diagnostics[0].reported_at(), offset_of(field, "var"));
    assert_eq!(arg_strs(&diagnostics[0]), ["var"]);
    assert!(run_check(field, RESTRICTED_CHECK, code, at_release(10)).is_empty());

    let local = "class A { void m() { var<String> x = null; } }";
    let diagnostics = run_check(local, RESTRICTED_CHECK, code, at_release(9));
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(slice(local, diagnostics[0].range), "var");
    assert_eq!(diagnostics[0].reported_at(), offset_of(local, "x"));
    assert_eq!(arg_strs(&diagnostics[0]), ["var"]);
    assert!(run_check(local, RESTRICTED_CHECK, code, at_release(10)).is_empty());
}

#[test]
fn var_type_recovery_without_single_ident_falls_back_to_node_range() {
    let code = DiagnosticKind::RestrictedTypeNameBelowRelease;
    let mut builder = GreenNodeBuilder::new();
    builder.start_node(raw(SyntaxKind::VAR_TYPE));
    builder.token(raw(SyntaxKind::IDENT), "var");
    builder.token(raw(SyntaxKind::WHITESPACE), " ");
    builder.token(raw(SyntaxKind::IDENT), "extra");
    builder.finish_node();
    let root = SyntaxNode::new_root(builder.finish());
    let text = root.text().to_string();
    let diagnostics = run_on_root(&root, RESTRICTED_CHECK, code, at_release(9));
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(slice(&text, diagnostics[0].range), "var extra");
    assert_eq!(arg_strs(&diagnostics[0]), ["var"]);
    assert_eq!(diagnostics[0].reported_at(), TextSize::from(0));
    assert!(run_on_root(&root, RESTRICTED_CHECK, code, at_release(10)).is_empty());
}

#[test]
fn all_five_declaration_kinds_respect_release_boundaries_for_every_restricted_name() {
    let cases = [
        (
            "var",
            9u8,
            10u8,
            DiagnosticKind::RestrictedTypeNameBelowRelease,
        ),
        (
            "yield",
            13,
            14,
            DiagnosticKind::RestrictedTypeNameBelowRelease,
        ),
        ("record", 15, 16, DiagnosticKind::FutureRestrictedTypeName),
        ("sealed", 16, 17, DiagnosticKind::FutureRestrictedTypeName),
        ("permits", 16, 17, DiagnosticKind::FutureRestrictedTypeName),
    ];
    for (name, below, restricted_at, code) in cases {
        let forms = [
            format!("class {name} {{}}"),
            format!("interface {name} {{}}"),
            format!("enum {name} {{}}"),
            format!("record {name}() {{}}"),
            format!("@interface {name} {{}}"),
        ];
        for source in &forms {
            let name_offset = source
                .rfind(name)
                .map(|i| TextSize::try_from(i).expect("index fits"))
                .expect("name present");
            assert_single_restricted(source, code, below, name, name, name_offset);
            let at_boundary = run_check(source, RESTRICTED_CHECK, code, at_release(restricted_at));
            assert!(
                at_boundary.is_empty(),
                "{source} @ {restricted_at}: {at_boundary:?}"
            );
            let other = if code == DiagnosticKind::RestrictedTypeNameBelowRelease {
                DiagnosticKind::FutureRestrictedTypeName
            } else {
                DiagnosticKind::RestrictedTypeNameBelowRelease
            };
            assert!(
                run_check(source, RESTRICTED_CHECK, other, at_release(below)).is_empty(),
                "{source} must not trigger {other:?}"
            );
        }
    }
}

#[test]
fn unchecked_type_positions_skip_array_and_name_expr_wrappers() {
    let future = DiagnosticKind::FutureRestrictedTypeName;
    let below = DiagnosticKind::RestrictedTypeNameBelowRelease;
    for source in [
        "class A { Object o = record[].class; }",
        "class A { Object o = record[]::new; }",
        "class A { Object o = new record[1][]; }",
        "class A { void m() throws record {} }",
        "class A { Object o = new record(); }",
        "class A { Object o = record.class; }",
        "class A { Object o = record::new; }",
    ] {
        assert!(
            run_check(source, RESTRICTED_CHECK, future, at_release(15)).is_empty(),
            "{source}"
        );
    }
    for source in [
        "class A { Object o = new var(); }",
        "class A { Object o = var.class; }",
        "class A { Object o = yield.class; }",
        "class A { Object o = yield[].class; }",
        "class A { Object o = yield[]::new; }",
        "class A { Object o = new yield[1][]; }",
        "class A { void m() throws yield {} }",
    ] {
        assert!(
            run_check(source, RESTRICTED_CHECK, below, at_release(9)).is_empty(),
            "{source}"
        );
    }
    let arg_in_new = "class A { Object o = new Box<record>(); }";
    assert_single_restricted(
        arg_in_new,
        future,
        15,
        "record",
        "record",
        offset_of(arg_in_new, "record"),
    );
    let arg_in_yield = "class A { Object o = new Box<yield>(); }";
    assert_single_restricted(
        arg_in_yield,
        below,
        13,
        "yield",
        "yield",
        offset_of(arg_in_yield, "yield"),
    );
}

#[test]
fn local_variable_name_anchors_multidim_arrays_and_enhanced_for() {
    let future = DiagnosticKind::FutureRestrictedTypeName;
    let below = DiagnosticKind::RestrictedTypeNameBelowRelease;

    let multidim = "class A { void m() { record[][] x; } }";
    assert_single_restricted(
        multidim,
        future,
        15,
        "record",
        "record",
        offset_of(multidim, "x;"),
    );

    let multi_decl = "class A { void m() { record first, second; } }";
    assert_single_restricted(
        multi_decl,
        future,
        15,
        "record",
        "record",
        offset_of(multi_decl, "first"),
    );

    let foreach_var = "class A { void m(Iterable<Object> xs) { for (var x : xs) {} } }";
    assert_single_restricted(
        foreach_var,
        below,
        9,
        "var",
        "var",
        offset_of(foreach_var, "x :"),
    );

    let foreach_array = "class A { void m(Iterable<Object> xs) { for (record[] item : xs) {} } }";
    assert_single_restricted(
        foreach_array,
        future,
        15,
        "record",
        "record",
        offset_of(foreach_array, "item"),
    );

    let field_array = "class A { record[][] x; }";
    assert_single_restricted(
        field_array,
        future,
        15,
        "record",
        "record",
        offset_of(field_array, "record"),
    );
}

#[test]
fn local_variable_name_missing_declarator_or_name_falls_back_to_type_start() {
    let code = DiagnosticKind::FutureRestrictedTypeName;
    for (parent_kind, include_declarator, include_name) in [
        (SyntaxKind::LOCAL_VAR_DECL, false, false),
        (SyntaxKind::LOCAL_VAR_DECL, true, false),
        (SyntaxKind::LOCAL_VAR_DECL, true, true),
        (SyntaxKind::FOR_EACH_STMT, false, false),
    ] {
        let mut builder = GreenNodeBuilder::new();
        builder.start_node(raw(parent_kind));
        builder.start_node(raw(SyntaxKind::CLASS_TYPE));
        builder.start_node(raw(SyntaxKind::NAME_REF));
        builder.token(raw(SyntaxKind::IDENT), "record");
        builder.finish_node();
        builder.finish_node();
        if include_declarator {
            builder.start_node(raw(SyntaxKind::DECLARATOR));
            if include_name {
                builder.start_node(raw(SyntaxKind::NAME));
                builder.finish_node();
            }
            builder.finish_node();
        }
        builder.finish_node();
        let root = SyntaxNode::new_root(builder.finish());
        let diagnostics = run_on_root(&root, RESTRICTED_CHECK, code, at_release(15));
        assert_eq!(diagnostics.len(), 1, "{parent_kind:?}: {diagnostics:?}");
        assert_eq!(diagnostics[0].reported_at(), diagnostics[0].range.start());
        assert_eq!(arg_strs(&diagnostics[0]), ["record"]);
    }
}

#[test]
fn yield_type_reference_skips_unchecked_and_qualified_positions() {
    let code = DiagnosticKind::RestrictedTypeReference;
    for unchecked in [
        "class A { Object o = new yield(); }",
        "class A { Object o = yield.class; }",
        "class A { Object o = yield::new; }",
        "class A { void m() throws yield {} }",
        "class A { Object o = new yield[1]; }",
        "class A { Object o = yield[].class; }",
        "class A { Object o = yield[]::new; }",
        "class A { pkg.yield x; }",
        "class yield {}",
        "interface yield {}",
        "@interface yield {}",
    ] {
        assert!(
            run_check(unchecked, YIELD_REF_CHECK, code, at_release(8)).is_empty(),
            "{unchecked} @ 8"
        );
        assert!(
            run_check(unchecked, YIELD_REF_CHECK, code, at_release(13)).is_empty(),
            "{unchecked} @ 13"
        );
    }
}

#[test]
fn yield_type_reference_warns_for_arrays_and_type_arguments_below_fourteen() {
    let code = DiagnosticKind::RestrictedTypeReference;
    for source in [
        "class A { yield[] x; }",
        "class A { Box<yield> x; }",
        "class A { Object o = new Box<yield>(); }",
        "class A { void m(yield y) {} }",
    ] {
        for release in [8, 13] {
            let diagnostics = run_check(source, YIELD_REF_CHECK, code, at_release(release));
            assert_eq!(
                diagnostics.len(),
                1,
                "{source} @ {release}: {diagnostics:?}"
            );
            assert_eq!(slice(source, diagnostics[0].range), "yield", "{source}");
            assert_eq!(arg_strs(&diagnostics[0]), ["yield"], "{source}");
            assert_eq!(
                diagnostics[0].reported_at(),
                diagnostics[0].range.start(),
                "{source}"
            );
        }
        assert!(
            run_check(source, YIELD_REF_CHECK, code, at_release(14)).is_empty(),
            "{source} @ 14"
        );
    }
}

#[test]
fn underscore_identifier_below_nine_covers_names_and_refs() {
    let code = DiagnosticKind::UnderscoreIdentifierBelowRelease9;
    let var_ref = "class A { void m() { int x = _; } }";
    let diagnostics = run_check(var_ref, UNDERSCORE_BELOW_9_CHECK, code, at_release(8));
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(slice(var_ref, diagnostics[0].range), "_");
    assert!(diagnostics[0].args.is_empty());
    assert!(run_check(var_ref, UNDERSCORE_BELOW_9_CHECK, code, at_release(9)).is_empty());

    let break_label = "class A { void m() { _: for (;;) { break _; } } }";
    let diagnostics = run_check(break_label, UNDERSCORE_BELOW_9_CHECK, code, at_release(8));
    assert!(!diagnostics.is_empty(), "{diagnostics:?}");
    for diagnostic in &diagnostics {
        assert_eq!(slice(break_label, diagnostic.range), "_");
        assert!(diagnostic.args.is_empty());
    }
    assert!(run_check(break_label, UNDERSCORE_BELOW_9_CHECK, code, at_release(9)).is_empty());

    let decl = "class _ { int _ = 1; }";
    let diagnostics = run_check(decl, UNDERSCORE_BELOW_9_CHECK, code, at_release(8));
    assert_eq!(diagnostics.len(), 2, "{diagnostics:?}");
    assert!(run_check(decl, UNDERSCORE_BELOW_9_CHECK, code, at_release(9)).is_empty());
}

#[test]
fn underscore_identifier_below_nine_ignores_empty_multi_ident_and_unrelated_kinds() {
    let code = DiagnosticKind::UnderscoreIdentifierBelowRelease9;
    for kind in [SyntaxKind::NAME, SyntaxKind::NAME_REF] {
        for count in [0, 2] {
            let mut builder = GreenNodeBuilder::new();
            builder.start_node(raw(kind));
            for i in 0..count {
                if i > 0 {
                    builder.token(raw(SyntaxKind::WHITESPACE), " ");
                }
                builder.token(raw(SyntaxKind::IDENT), "_");
            }
            builder.finish_node();
            let root = SyntaxNode::new_root(builder.finish());
            assert!(
                run_on_root(&root, UNDERSCORE_BELOW_9_CHECK, code, at_release(8)).is_empty(),
                "{kind:?} count={count}"
            );
        }
    }

    let root = parse_root("class A { int x = 1; }");
    let class_node = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::CLASS_DECL)
        .expect("class decl");
    assert!(direct_visit(&class_node, &root, UNDERSCORE_BELOW_9_CHECK, code).is_empty());

    let check = find_check(UNDERSCORE_BELOW_9_CHECK, code);
    let mut out = Vec::new();
    check.visit_with_context(
        &class_node,
        &ParentMap::build(&root),
        &SyntaxContext::new(at_release(8)),
        FileId::new(0),
        Language::Java,
        &mut out,
    );
    assert!(out.is_empty(), "{out:?}");
}

#[test]
fn future_yield_statement_reports_unqualified_calls_and_skips_non_call_yield() {
    let code = DiagnosticKind::FutureYieldStatement;
    for source in [
        "class A { Object x = yield(1); }",
        "class A { void m() { yield(); } }",
        "class A { void m() { yield(1, 2); } }",
        "class A { void m() { yield(1); } }",
    ] {
        let diagnostics = run_check(source, FUTURE_YIELD_CHECK, code, at_release(13));
        assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
        assert_eq!(slice(source, diagnostics[0].range), "yield", "{source}");
        assert!(diagnostics[0].args.is_empty(), "{source}");
        assert_eq!(
            diagnostics[0].reported_at(),
            offset_of(source, "yield"),
            "{source}"
        );
        assert!(
            run_check(source, FUTURE_YIELD_CHECK, code, at_release(14)).is_empty(),
            "{source} @ 14"
        );
    }

    for unaffected in [
        "class A { int m(int x) { return switch (x) { default -> { yield 1; } }; } }",
        "class A { Object x = this.yield(1); }",
        "class A { Object x = A.yield(1); }",
    ] {
        assert!(
            run_check(unaffected, FUTURE_YIELD_CHECK, code, at_release(13)).is_empty(),
            "{unaffected}"
        );
    }
}

#[test]
fn future_yield_statement_ignores_direct_visit_on_unrelated_kind() {
    let code = DiagnosticKind::FutureYieldStatement;
    let root = parse_root("class A { int x = 1; }");
    let class_node = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::CLASS_DECL)
        .expect("class decl");
    assert!(direct_visit(&class_node, &root, FUTURE_YIELD_CHECK, code).is_empty());

    let check = find_check(FUTURE_YIELD_CHECK, code);
    let mut out = Vec::new();
    check.visit_with_context(
        &class_node,
        &ParentMap::build(&root),
        &SyntaxContext::new(at_release(13)),
        FileId::new(0),
        Language::Java,
        &mut out,
    );
    assert!(out.is_empty(), "{out:?}");
}
