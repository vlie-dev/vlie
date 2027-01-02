// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::GreenNodeBuilder;
use vlie_diagnostics::{Diagnostic, DiagnosticKind, JavacStage};
use vlie_syntax::parser::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use crate::modules::{
    at_release, end_of, forced_preview_at, offset_of, preview_at, raw, run_check, run_check_all,
    run_on_root, slice,
};

const TEXT_BLOCK: &str = "JTextBlockCheck";
const RECORD: &str = "JRecordVersionCheck";
const SEALED: &str = "JSealedClassVersionCheck";
const SWITCH_EXPR: &str = "JSwitchExpressionVersionCheck";
const PATTERN: &str = "JPatternMatchingVersionCheck";
const MODULE_IMPORT: &str = "JModuleImportVersionCheck";
const COMPACT: &str = "JCompactSourceFileVersionCheck";

fn arg_strs(diagnostic: &Diagnostic) -> Vec<&str> {
    diagnostic.args.iter().map(AsRef::as_ref).collect()
}

fn assert_preview_window(
    source: &str,
    check: &str,
    below_code: DiagnosticKind,
    feature_name: &str,
    previews: &[u8],
    final_release: u8,
) {
    let before = previews[0] - 1;
    let below = run_check(source, check, below_code, at_release(before));
    assert_eq!(below.len(), 1, "{check} @ {before}: {below:?}");
    assert_eq!(arg_strs(&below[0]), [feature_name], "{check}");

    for &preview in previews {
        let stale = run_check(source, check, below_code, at_release(preview));
        assert_eq!(stale.len(), 1, "{check} stale @ {preview}: {stale:?}");
        assert_eq!(arg_strs(&stale[0]), [feature_name], "{check}");

        let disabled = run_check(
            source,
            check,
            DiagnosticKind::JPreviewFeatureDisabled,
            preview_at(preview, false),
        );
        assert_eq!(
            disabled.len(),
            1,
            "{check} preview off @ {preview}: {disabled:?}"
        );
        assert_eq!(arg_strs(&disabled[0]), [feature_name], "{check}");

        let enabled = run_check_all(source, check, below_code, preview_at(preview, true));
        assert!(
            enabled.is_empty(),
            "{check} preview on @ {preview}: {enabled:?}"
        );
    }

    let final_ok = run_check_all(source, check, below_code, at_release(final_release));
    assert!(
        final_ok.is_empty(),
        "{check} final @ {final_release}: {final_ok:?}"
    );

    let forced_off = run_check(
        source,
        check,
        DiagnosticKind::JPreviewFeatureDisabled,
        forced_preview_at(final_release, false),
    );
    assert_eq!(forced_off.len(), 1, "{check} forced off: {forced_off:?}");

    let forced_on = run_check(
        source,
        check,
        DiagnosticKind::PreviewFeatureUse,
        forced_preview_at(final_release, true),
    );
    assert_eq!(forced_on.len(), 1, "{check} forced on: {forced_on:?}");
    assert_eq!(arg_strs(&forced_on[0]), [feature_name], "{check}");
}

#[test]
fn text_block_preview_window_and_forced_preview() {
    let source = "class A { String s = \"\"\"\nhi\n\"\"\"; }";
    assert_preview_window(
        source,
        TEXT_BLOCK,
        DiagnosticKind::JTextBlockBelowMinVersion,
        "a text block",
        &[13, 14],
        15,
    );

    let two = "class A { String a = \"\"\"\nx\n\"\"\"; String b = \"\"\"\ny\n\"\"\"; }";
    assert_eq!(
        run_check(
            two,
            TEXT_BLOCK,
            DiagnosticKind::JPreviewFeatureDisabled,
            forced_preview_at(15, false),
        )
        .len(),
        1
    );
    assert_eq!(
        run_check(
            two,
            TEXT_BLOCK,
            DiagnosticKind::PreviewFeatureUse,
            forced_preview_at(15, true),
        )
        .len(),
        2
    );
}

#[test]
fn text_block_space_escape_in_char_literal_and_backslash_parity() {
    let char_only = "class A { char c = '\\s'; }";
    let diagnostics = run_check(
        char_only,
        TEXT_BLOCK,
        DiagnosticKind::JTextBlockBelowMinVersion,
        at_release(12),
    );
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(slice(char_only, diagnostics[0].range).trim(), "'\\s'");
    assert_eq!(
        run_check(
            char_only,
            TEXT_BLOCK,
            DiagnosticKind::JPreviewFeatureDisabled,
            preview_at(14, false),
        )
        .len(),
        1
    );
    assert!(
        run_check_all(
            char_only,
            TEXT_BLOCK,
            DiagnosticKind::JTextBlockBelowMinVersion,
            preview_at(14, true),
        )
        .is_empty()
    );
    assert!(
        run_check_all(
            char_only,
            TEXT_BLOCK,
            DiagnosticKind::JTextBlockBelowMinVersion,
            at_release(15),
        )
        .is_empty()
    );

    for (source, triggers) in [
        ("class A { String s = \"a\\s\"; }", true),
        ("class A { String s = \"a\\\\s\"; }", false),
        ("class A { String s = \"a\\\\\\s\"; }", true),
        ("class A { String s = \"a\\\\\\\\s\"; }", false),
        ("class A { String s = \"plain\\n\"; char c = 's'; }", false),
    ] {
        let found = run_check(
            source,
            TEXT_BLOCK,
            DiagnosticKind::JTextBlockBelowMinVersion,
            at_release(12),
        );
        assert_eq!(found.len(), usize::from(triggers), "{source}: {found:?}");
    }
}

#[test]
fn record_and_switch_expression_preview_windows_and_forced_preview() {
    assert_preview_window(
        "record Point(int x, int y) {}",
        RECORD,
        DiagnosticKind::JRecordBelowMinVersion,
        "a record",
        &[14, 15],
        16,
    );
    assert_preview_window(
        "class A { int m(int x) { return switch (x) { default -> 0; }; } }",
        SWITCH_EXPR,
        DiagnosticKind::JSwitchExpressionBelowMinVersion,
        "a switch expression",
        &[12, 13],
        14,
    );
}

#[test]
fn sealed_class_preview_window_and_modifier_positions() {
    assert_preview_window(
        "public sealed class A {}",
        SEALED,
        DiagnosticKind::JSealedClassBelowMinVersion,
        "a sealed class",
        &[15, 16],
        17,
    );

    let source = "public sealed class A {}";
    let diagnostics = run_check(
        source,
        SEALED,
        DiagnosticKind::JSealedClassBelowMinVersion,
        at_release(14),
    );
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(slice(source, diagnostics[0].range), "sealed");

    let non_sealed = "public non-sealed class A {}";
    let diagnostics = run_check(
        non_sealed,
        SEALED,
        DiagnosticKind::JSealedClassBelowMinVersion,
        at_release(14),
    );
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(slice(non_sealed, diagnostics[0].range), "non-sealed");
}

#[test]
fn sealed_permits_clause_reports_expected_lbrace_when_unparsed_and_skips_preview_parse() {
    let class_permits = "sealed class A permits B {}";
    let at_14 = run_check_all(
        class_permits,
        SEALED,
        DiagnosticKind::JSealedClassBelowMinVersion,
        at_release(14),
    );
    assert_eq!(at_14.len(), 2, "{at_14:?}");
    assert_eq!(at_14[0].kind, DiagnosticKind::JSealedClassBelowMinVersion);
    assert_eq!(slice(class_permits, at_14[0].range), "sealed");
    assert_eq!(at_14[1].kind, DiagnosticKind::JExpectedLBrace);
    assert_eq!(slice(class_permits, at_14[1].range), "permits");
    assert_eq!(at_14[1].reported_at(), end_of(class_permits, "class A"));
    assert_eq!(at_14[1].javac_stage(), Some(JavacStage::Syntax));

    let preview_off = run_check_all(
        class_permits,
        SEALED,
        DiagnosticKind::JSealedClassBelowMinVersion,
        preview_at(15, false),
    );
    assert_eq!(preview_off.len(), 1, "{preview_off:?}");
    assert_eq!(preview_off[0].kind, DiagnosticKind::JPreviewFeatureDisabled);

    let preview_on = run_check_all(
        class_permits,
        SEALED,
        DiagnosticKind::JSealedClassBelowMinVersion,
        preview_at(16, true),
    );
    assert!(preview_on.is_empty(), "{preview_on:?}");

    let iface_permits = "sealed interface A permits B {}";
    let brace = run_check(
        iface_permits,
        SEALED,
        DiagnosticKind::JExpectedLBrace,
        at_release(14),
    );
    assert_eq!(brace.len(), 1, "{brace:?}");
    assert_eq!(slice(iface_permits, brace[0].range), "permits");
    assert_eq!(brace[0].reported_at(), end_of(iface_permits, "interface A"));

    let unsealed_permits = "class A permits B {}";
    let only_brace = run_check_all(
        unsealed_permits,
        SEALED,
        DiagnosticKind::JExpectedLBrace,
        at_release(14),
    );
    assert_eq!(only_brace.len(), 1, "{only_brace:?}");
    assert_eq!(only_brace[0].kind, DiagnosticKind::JExpectedLBrace);
    assert!(
        run_check_all(
            unsealed_permits,
            SEALED,
            DiagnosticKind::JExpectedLBrace,
            at_release(17),
        )
        .is_empty()
    );
}

#[test]
fn sealed_recovery_minus_sealed_and_detached_permits_list_emit_nothing() {
    let mut mod_builder = GreenNodeBuilder::new();
    mod_builder.start_node(raw(SyntaxKind::CLASS_DECL));
    mod_builder.start_node(raw(SyntaxKind::MODIFIER_LIST));
    mod_builder.token(raw(SyntaxKind::MINUS), "-");
    mod_builder.token(raw(SyntaxKind::IDENT), "sealed");
    mod_builder.finish_node();
    mod_builder.finish_node();
    let mod_root = SyntaxNode::new_root(mod_builder.finish());
    assert!(
        run_on_root(
            &mod_root,
            SEALED,
            DiagnosticKind::JSealedClassBelowMinVersion,
            at_release(14),
        )
        .is_empty()
    );

    let mut permits_builder = GreenNodeBuilder::new();
    permits_builder.start_node(raw(SyntaxKind::PERMITS_LIST));
    permits_builder.start_node(raw(SyntaxKind::CLASS_TYPE));
    permits_builder.start_node(raw(SyntaxKind::NAME_REF));
    permits_builder.token(raw(SyntaxKind::IDENT), "B");
    permits_builder.finish_node();
    permits_builder.finish_node();
    permits_builder.finish_node();
    let permits_root = SyntaxNode::new_root(permits_builder.finish());
    assert!(
        run_on_root(
            &permits_root,
            SEALED,
            DiagnosticKind::JExpectedLBrace,
            at_release(14),
        )
        .is_empty()
    );
}

#[test]
fn pattern_matching_instanceof_switch_and_record_preview_windows() {
    assert_preview_window(
        "class A { boolean m(Object x) { return x instanceof String s; } }",
        PATTERN,
        DiagnosticKind::JPatternMatchingInstanceofBelowMinVersion,
        "a pattern in instanceof",
        &[14, 15],
        16,
    );
    assert_preview_window(
        "class A { void m(Object x) { switch (x) { case String s -> {} default -> {} } } }",
        PATTERN,
        DiagnosticKind::JPatternMatchingSwitchBelowMinVersion,
        "a pattern in switch",
        &[17, 18, 19, 20],
        21,
    );
    assert_preview_window(
        "class A { boolean m(Object x) { return x instanceof R(int n); } }",
        PATTERN,
        DiagnosticKind::JRecordPatternsBelowMinVersion,
        "a record pattern",
        &[19, 20],
        21,
    );
}

#[test]
fn pattern_matching_switch_labels_guard_boundary_and_nested_record_dedup() {
    let type_before_default =
        "class A { void m(Object o) { switch (o) { case String s, default -> {} } } }";
    let diagnostics = run_check(
        type_before_default,
        PATTERN,
        DiagnosticKind::JPatternMatchingSwitchBelowMinVersion,
        at_release(16),
    );
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(
        slice(type_before_default, diagnostics[0].range).trim(),
        "String s"
    );

    let colon_null_default =
        "class A { void m(Object o) { switch (o) { case null, default: break; } } }";
    let diagnostics = run_check(
        colon_null_default,
        PATTERN,
        DiagnosticKind::JPatternMatchingSwitchBelowMinVersion,
        at_release(16),
    );
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(slice(colon_null_default, diagnostics[0].range), "default");

    let guarded = concat!(
        "class A { void m(Object o) { switch (o) {",
        " case Object x when o instanceof String s -> {} } } }"
    );
    let at_15 = run_check_all(
        guarded,
        PATTERN,
        DiagnosticKind::JPatternMatchingSwitchBelowMinVersion,
        at_release(15),
    );
    assert_eq!(at_15.len(), 2, "{at_15:?}");
    assert_eq!(
        at_15[0].kind,
        DiagnosticKind::JPatternMatchingSwitchBelowMinVersion
    );
    assert_eq!(
        at_15[1].kind,
        DiagnosticKind::JPatternMatchingInstanceofBelowMinVersion
    );
    assert_eq!(slice(guarded, at_15[1].range).trim(), "String s");

    let at_16 = run_check_all(
        guarded,
        PATTERN,
        DiagnosticKind::JPatternMatchingSwitchBelowMinVersion,
        at_release(16),
    );
    assert_eq!(at_16.len(), 1, "{at_16:?}");
    assert_eq!(
        at_16[0].kind,
        DiagnosticKind::JPatternMatchingSwitchBelowMinVersion
    );

    let nested = "class A { boolean m(Object o) { return o instanceof Outer(Inner(String s)); } }";
    let forced = run_check(
        nested,
        PATTERN,
        DiagnosticKind::PreviewFeatureUse,
        forced_preview_at(21, true),
    );
    assert_eq!(forced.len(), 1, "{forced:?}");
    assert_eq!(
        slice(nested, forced[0].range).trim(),
        "Outer(Inner(String s))"
    );
}

#[test]
fn primitive_patterns_preview_window_negatives_and_void_regression() {
    let bare = "class A { boolean m(Object x) { return x instanceof int; } }";
    let below = run_check(
        bare,
        PATTERN,
        DiagnosticKind::JPrimitivePatternsUnsupported,
        at_release(22),
    );
    assert_eq!(below.len(), 1, "{below:?}");
    assert_eq!(arg_strs(&below[0]), ["a primitive type in a pattern"]);

    for preview in [23, 27] {
        assert_eq!(
            run_check(
                bare,
                PATTERN,
                DiagnosticKind::JPreviewFeatureDisabled,
                preview_at(preview, false),
            )
            .len(),
            1,
            "preview off @ {preview}"
        );
        assert!(
            run_check_all(
                bare,
                PATTERN,
                DiagnosticKind::JPrimitivePatternsUnsupported,
                preview_at(preview, true),
            )
            .is_empty(),
            "preview on @ {preview}"
        );
    }

    let switch_prim = "class A { void m(int x) { switch (x) { case int n -> {} } } }";
    assert_eq!(
        run_check(
            switch_prim,
            PATTERN,
            DiagnosticKind::JPrimitivePatternsUnsupported,
            at_release(22),
        )
        .len(),
        1
    );

    for non_primitive_pattern in [
        "class A { boolean m(Object x) { return x instanceof int[] a; } }",
        "class A { boolean m(Object x) { return x instanceof R(int n); } }",
        "class A { boolean m(Object x) { return x instanceof void; } }",
    ] {
        assert!(
            run_check(
                non_primitive_pattern,
                PATTERN,
                DiagnosticKind::JPrimitivePatternsUnsupported,
                at_release(22),
            )
            .is_empty(),
            "{non_primitive_pattern} @ 22"
        );
        assert!(
            run_check(
                non_primitive_pattern,
                PATTERN,
                DiagnosticKind::JPreviewFeatureDisabled,
                preview_at(27, false),
            )
            .is_empty(),
            "{non_primitive_pattern} @ preview 27"
        );
    }
}

#[test]
fn module_import_preview_window_and_regular_import_negative() {
    assert_preview_window(
        "import module java.base; class A {}",
        MODULE_IMPORT,
        DiagnosticKind::JModuleImportsBelowMinVersion,
        "a module import",
        &[23, 24],
        25,
    );
    assert!(
        run_check_all(
            "import java.util.List; class A {}",
            MODULE_IMPORT,
            DiagnosticKind::JModuleImportsBelowMinVersion,
            at_release(8),
        )
        .is_empty()
    );
}

#[test]
fn compact_source_file_preview_window_target_ranges_and_nested_negative() {
    assert_preview_window(
        "void main() {}",
        COMPACT,
        DiagnosticKind::JCompactSourceFileBelowMinVersion,
        "a compact source file",
        &[21, 22, 23, 24],
        25,
    );

    for (source, expected) in [
        ("class Helper {} void main() {}", "void main() {}"),
        ("int x = 1; void main() {}", "int x = 1;"),
        ("A() {} void main() {}", "A() {}"),
        ("static {} void main() {}", "static {}"),
    ] {
        let diagnostics = run_check(
            source,
            COMPACT,
            DiagnosticKind::JCompactSourceFileBelowMinVersion,
            at_release(20),
        );
        assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
        assert_eq!(
            slice(source, diagnostics[0].range).trim(),
            expected,
            "{source}"
        );
        assert_eq!(
            diagnostics[0].range.end(),
            end_of(source, expected),
            "{source}"
        );
    }

    let mut fallback_builder = GreenNodeBuilder::new();
    fallback_builder.start_node(raw(SyntaxKind::SOURCE_FILE));
    fallback_builder.start_node(raw(SyntaxKind::CLASS_DECL));
    fallback_builder.start_node(raw(SyntaxKind::CLASS_BODY));
    fallback_builder.token(raw(SyntaxKind::L_BRACE), "{");
    fallback_builder.token(raw(SyntaxKind::R_BRACE), "}");
    fallback_builder.finish_node();
    fallback_builder.finish_node();
    fallback_builder.finish_node();
    let fallback_root = SyntaxNode::new_root(fallback_builder.finish());
    let fallback_text = fallback_root.text().to_string();
    let fallback = run_on_root(
        &fallback_root,
        COMPACT,
        DiagnosticKind::JCompactSourceFileBelowMinVersion,
        at_release(20),
    );
    assert_eq!(fallback.len(), 1, "{fallback:?}");
    assert_eq!(slice(&fallback_text, fallback[0].range), "{}");
    assert_eq!(fallback[0].reported_at(), offset_of(&fallback_text, "{"));

    let mut nested_builder = GreenNodeBuilder::new();
    nested_builder.start_node(raw(SyntaxKind::CLASS_BODY));
    nested_builder.start_node(raw(SyntaxKind::CLASS_DECL));
    nested_builder.start_node(raw(SyntaxKind::CLASS_BODY));
    nested_builder.token(raw(SyntaxKind::L_BRACE), "{");
    nested_builder.token(raw(SyntaxKind::R_BRACE), "}");
    nested_builder.finish_node();
    nested_builder.finish_node();
    nested_builder.finish_node();
    let nested_root = SyntaxNode::new_root(nested_builder.finish());
    assert!(
        run_on_root(
            &nested_root,
            COMPACT,
            DiagnosticKind::JCompactSourceFileBelowMinVersion,
            at_release(20),
        )
        .is_empty()
    );
}
