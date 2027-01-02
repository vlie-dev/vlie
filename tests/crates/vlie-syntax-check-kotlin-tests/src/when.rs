// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::check_kotlin;

use vlie_diagnostics::DiagnosticKind;

#[test]
fn multiple_else_detected() {
    let diags = check_kotlin(
        "val x = when(y) { else -> 1; else -> 2 }",
        "KMultipleElseBranches",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KMultipleElseBranches);
}

#[test]
fn single_else_ok() {
    let diags = check_kotlin(
        "val x = when(y) { 1 -> 2; else -> 3 }",
        "KMultipleElseBranches",
    );
    assert!(diags.is_empty());
}

#[test]
fn else_not_last_detected() {
    let diags = check_kotlin(
        "val x = when(y) { else -> 1; 2 -> 3 }",
        "KElseBranchNotLast",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KElseBranchNotLast);
}

#[test]
fn a_guarded_else_is_no_else_branch() {
    let source = "val x = when(y) { else if a -> 1; else if b -> 2; 3 -> 3; else -> 4 }";
    assert!(check_kotlin(source, "KMultipleElseBranches").is_empty());
    assert!(check_kotlin(source, "KElseBranchNotLast").is_empty());
}

#[test]
fn comma_condition_without_subject_detected() {
    let diags = check_kotlin(
        "val r = when { 1, 2 -> \"low\"; else -> \"x\" }",
        "KWhenStructureError",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KWhenStructureError);
}

#[test]
fn guard_without_subject_detected() {
    let diags = check_kotlin(
        "val s = when { is String if x > 0 -> 1; else -> 0 }",
        "KWhenStructureError",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KWhenStructureError);
}

#[test]
fn comma_condition_with_guard_detected() {
    let diags = check_kotlin(
        "val t = when (v) { 1, 2 if flag -> \"a\"; else -> \"b\" }",
        "KWhenStructureError",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KWhenStructureError);
}

#[test]
fn comma_condition_with_subject_ok() {
    let diags = check_kotlin(
        "val u = when (v) { 1, 2 -> \"low\"; else -> \"other\" }",
        "KWhenStructureError",
    );
    assert!(diags.is_empty());
}

#[test]
fn guard_with_subject_ok() {
    let diags = check_kotlin(
        "val w = when (v) { 1 if flag -> \"a\"; else -> \"b\" }",
        "KWhenStructureError",
    );
    assert!(diags.is_empty());
}

#[test]
fn else_is_last_ok() {
    let diags = check_kotlin(
        "val x = when(y) { 1 -> 2; else -> 3 }",
        "KElseBranchNotLast",
    );
    assert!(diags.is_empty());
}

#[test]
fn a_subject_reports_the_part_it_cannot_have() {
    for (subject, part) in [
        ("val (first, second) = pair", "(first, second)"),
        ("var value = expression", "var"),
        ("var (first, second) = pair", "var"),
        ("val value by lazy { 1 }", "by lazy { 1 }"),
        ("val value: Int", "val"),
        ("@Marked val value", "val"),
    ] {
        let source = format!("fun f() {{ when ({subject}) {{ else -> 1 }} }}");
        let diags = check_kotlin(&source, "KIllegalDeclarationInWhenSubject");
        let found: Vec<_> = diags
            .iter()
            .map(|d| (d.kind, source[d.range].trim()))
            .collect();
        assert_eq!(
            found,
            [(DiagnosticKind::KIllegalDeclarationInWhenSubject, part)],
            "{source}"
        );
    }
}

#[test]
fn named_subject_is_allowed() {
    let diags = check_kotlin(
        "fun f() { when (val value = expression) { else -> value } }",
        "KIllegalDeclarationInWhenSubject",
    );
    assert!(diags.is_empty());
}

#[test]
fn empty_when_initializer_detected() {
    let diags = check_kotlin("val x = when {}", "KEmptyWhenExpression");
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KEmptyWhenExpression);
}

#[test]
fn empty_when_statement_ok() {
    let diags = check_kotlin("fun f() { when {}; println(1) }", "KEmptyWhenExpression");
    assert!(diags.is_empty());
}

#[test]
fn empty_when_block_tail_ok() {
    // Matches the existing HIR call-graph behavior: every direct block child
    // is reached through the statement dispatcher, tail position included.
    let diags = check_kotlin("fun f() { when {} }", "KEmptyWhenExpression");
    assert!(diags.is_empty());
}

#[test]
fn empty_when_expression_body_detected() {
    let diags = check_kotlin("fun f() = when {}", "KEmptyWhenExpression");
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KEmptyWhenExpression);
}

#[test]
fn empty_when_if_condition_detected() {
    let diags = check_kotlin("fun f() { if (when {}) 1 else 2 }", "KEmptyWhenExpression");
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KEmptyWhenExpression);
}

#[test]
fn empty_when_if_branch_ok() {
    let diags = check_kotlin("fun f() { if (true) when {} }", "KEmptyWhenExpression");
    assert!(diags.is_empty());
}

#[test]
fn empty_when_for_iterable_detected() {
    let diags = check_kotlin("fun f() { for (x in when {}) {} }", "KEmptyWhenExpression");
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KEmptyWhenExpression);
}

#[test]
fn empty_when_for_body_ok() {
    let diags = check_kotlin(
        "fun f() { for (x in list) when {} }",
        "KEmptyWhenExpression",
    );
    assert!(diags.is_empty());
}

#[test]
fn empty_when_with_else_ok() {
    let diags = check_kotlin("val x = when { else -> 1 }", "KEmptyWhenExpression");
    assert!(diags.is_empty());
}

#[test]
fn destructuring_subject_is_rejected_only_after_compiler_change() {
    for (compiler, expected) in [
        (vlie_core::KotlinCompilerVersion::new(2, 0, 19), &[][..]),
        (
            vlie_core::KotlinCompilerVersion::new(2, 0, 20),
            &["(a, b)"][..],
        ),
    ] {
        let target = vlie_core::TargetVersions {
            kotlin: vlie_core::KotlinVersion::V2_0,
            kotlin_compiler: Some(compiler),
            ..Default::default()
        };
        let source = "fun f() = when (val (a, b) = pair) { else -> a }";
        let diagnostics = super::check_kotlin_with_version(
            source,
            DiagnosticKind::KIllegalDeclarationInWhenSubject,
            target,
        );
        let actual: Vec<_> = diagnostics.iter().map(|d| source[d.range].trim()).collect();
        assert_eq!(actual, expected, "{source}: {compiler:?}");
        let source = "fun f() = when (val value = pair) { else -> value }";
        assert!(
            super::check_kotlin_with_version(
                source,
                DiagnosticKind::KIllegalDeclarationInWhenSubject,
                target,
            )
            .is_empty(),
            "{source}: {compiler:?}"
        );
    }
}

#[test]
fn detached_when_expression_and_entry_have_no_required_value() {
    use vlie_ast_kotlin::parse_kotlin;
    use vlie_core::{FileId, Language};
    use vlie_syntax::analysis::ParentMap;
    use vlie_syntax::parser::{AstNode, ParseMode};
    use vlie_syntax_kind::SyntaxKind;

    let source = "val x = when { else -> when {} }";
    super::assert_ranges(source, DiagnosticKind::KEmptyWhenExpression, &["when {}"]);
    let tree = parse_kotlin(source, ParseMode::Full);
    let entry = tree
        .tree()
        .syntax()
        .descendants()
        .find(|node| node.kind() == SyntaxKind::KT_WHEN_ENTRY)
        .unwrap()
        .clone_subtree();
    let nested = entry
        .descendants()
        .find(|node| node.kind() == SyntaxKind::KT_WHEN_EXPR)
        .unwrap();
    let check = vlie_syntax_check_kotlin::all_checks()
        .iter()
        .find(|check| check.name() == "KEmptyWhenExpression")
        .unwrap();
    let detached = nested.clone_subtree();
    for (node, root) in [(nested, entry), (detached.clone(), detached)] {
        let mut diagnostics = Vec::new();
        check.visit(
            &node,
            &ParentMap::build(&root),
            FileId::new(0),
            Language::Kotlin,
            &mut diagnostics,
        );
        assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
    }
}

#[test]
fn partial_when_without_keyword_anchors_the_whole_expression() {
    use rowan::{GreenNodeBuilder, SyntaxKind as RawKind};
    use vlie_core::{FileId, Language, TargetVersions};
    use vlie_syntax::analysis::{ParentMap, run_checks};
    use vlie_syntax::parser::SyntaxNode;
    use vlie_syntax_kind::SyntaxKind as K;

    // A real parse always includes the `when` keyword. The check also accepts
    // a partial CST whose source range starts at the entry block instead.
    let mut builder = GreenNodeBuilder::new();
    builder.start_node(RawKind(K::KT_PROPERTY_DECL as u16));
    builder.token(RawKind(K::EQ as u16), "=");
    builder.start_node(RawKind(K::KT_WHEN_EXPR as u16));
    builder.token(RawKind(K::L_BRACE as u16), "{");
    builder.start_node(RawKind(K::KT_WHEN_ENTRY as u16));
    builder.token(RawKind(K::IDENT as u16), "condition");
    builder.token(RawKind(K::ARROW as u16), "->");
    builder.token(RawKind(K::INT_LITERAL as u16), "1");
    builder.finish_node();
    builder.token(RawKind(K::R_BRACE as u16), "}");
    builder.finish_node();
    builder.finish_node();
    let root = SyntaxNode::new_root(builder.finish());
    let check = vlie_syntax_check_kotlin::all_checks()
        .iter()
        .find(|check| check.name() == "KNoElseInWhen")
        .unwrap();
    let diagnostics = run_checks(
        &root,
        &ParentMap::build(&root),
        FileId::new(0),
        Language::Kotlin,
        std::slice::from_ref(check),
        TargetVersions::default(),
    );
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(diagnostics[0].kind, DiagnosticKind::KNoElseInWhen);
    assert_eq!(
        &root.text().to_string()[diagnostics[0].range],
        "{condition->1}"
    );
    super::assert_ranges(
        "val x = when { condition -> 1 }",
        DiagnosticKind::KNoElseInWhen,
        &["when"],
    );
}

#[test]
fn all_short_when_entry_sequences_report_each_unconditional_else_in_source_order() {
    use vlie_diagnostics::DiagnosticKind as D;

    // Enumerate each sequence of four branch kinds. The oracle is positional:
    // only unconditional else is terminal and all except its first occurrence
    // are duplicates. Guarded else may precede an ordinary branch.
    for mut combination in 0..3usize.pow(4) {
        let mut entries = Vec::new();
        let mut unconditional = Vec::new();
        for index in 0..4 {
            let label = match combination % 3 {
                0 => format!("{index}"),
                1 => {
                    unconditional.push(index);
                    "else".to_owned()
                }
                _ => "else if flag".to_owned(),
            };
            combination /= 3;
            entries.push(format!("{label} -> {index}"));
        }
        let source = format!(
            "fun f(x: Int, flag: Boolean) = when(x) {{ {} }}",
            entries.join("; ")
        );
        let duplicates: Vec<_> = unconditional
            .iter()
            .skip(1)
            .map(|&index| entries[index].as_str())
            .collect();
        let misplaced: Vec<_> = unconditional
            .iter()
            .filter(|&&index| index < 3)
            .map(|&index| entries[index].as_str())
            .collect();
        super::assert_ranges(&source, D::KMultipleElseBranches, &duplicates);
        super::assert_ranges(&source, D::KElseBranchNotLast, &misplaced);
    }
}

#[test]
fn multiple_else_and_else_not_last_cover_three_elses_and_guarded_else() {
    use DiagnosticKind as D;

    // Three unguarded elses report the 2nd and 3rd as MultipleElseBranches,
    // and the 1st and 2nd as ElseBranchNotLast.
    super::assert_ranges(
        "val x = when (y) { else -> 1; else -> 2; else -> 3 }",
        D::KMultipleElseBranches,
        &["else -> 2", "else -> 3"],
    );
    super::assert_ranges(
        "val x = when (y) { else -> 1; else -> 2; else -> 3 }",
        D::KElseBranchNotLast,
        &["else -> 1", "else -> 2"],
    );

    // An unguarded else followed by a guarded else is still not last,
    // whereas a guarded else followed by an unguarded else is fine.
    super::assert_ranges(
        "val x = when (y) { else -> 1; else if flag -> 2 }",
        D::KElseBranchNotLast,
        &["else -> 1"],
    );
    super::assert_ranges(
        "val x = when (y) { else -> 1; else if flag -> 2 }",
        D::KMultipleElseBranches,
        &[],
    );
    super::assert_ranges(
        "val x = when (y) { else if flag -> 1; else -> 2 }",
        D::KElseBranchNotLast,
        &[],
    );
}

#[test]
fn no_else_in_when_rejects_guarded_else_only_and_covers_nested_value_positions() {
    use DiagnosticKind as D;

    for (source, expected) in [
        // A guarded `else if` does not make a subjectless `when` exhaustive.
        ("val x = when { else if flag -> 1 }", &["when"][..]),
        (
            "fun f() = try { when { a -> 1 } } catch (e: E) { 2 }",
            &["when"],
        ),
        (
            "fun f() = when (y) { 1 -> when { a -> 2 }; else -> 3 }",
            &["when"],
        ),
        ("fun f() { while (when { a -> true }); }", &["when"]),
        // Statement positions and subject-ful `when` stay silent.
        ("fun f() { when { a -> 1 } }", &[]),
        ("fun f() = when (y) { 1 -> 2 }", &[]),
        ("val x = when {}", &[]),
        ("val x = when { a -> 1; else -> 2 }", &[]),
    ] {
        super::assert_ranges(source, D::KNoElseInWhen, expected);
    }
}

#[test]
fn when_structure_error_covers_trailing_commas_guards_and_multiple_entries() {
    use DiagnosticKind as D;

    for (source, expected) in [
        // Trailing comma in subjectless when is also a comma condition without subject.
        (
            "val x = when { true, -> 1; else -> 2 }",
            &["true, -> 1"][..],
        ),
        // Multiple comma-separated conditions combined with a guard on subject-ful when.
        (
            "val x = when (y) { 1, 2, 3 if flag -> 2; else -> 3 }",
            &["1, 2, 3 if flag -> 2"],
        ),
        // Guarded else without a subject.
        (
            "val x = when { else if flag -> 1; else -> 2 }",
            &["else if flag -> 1"],
        ),
        // Multiple offending entries in one when report each entry.
        (
            "val x = when { 1, 2 -> 3; 4 if flag -> 5; else -> 6 }",
            &["1, 2 -> 3", "4 if flag -> 5"],
        ),
        // Valid forms with subject.
        ("val x = when (y) { 1, 2, -> 3; else -> 4 }", &[]),
        (
            "val x = when (y) { is String if y.isNotEmpty() -> 1; else -> 0 }",
            &[],
        ),
        ("val x = when (y) { else if flag -> 1; else -> 2 }", &[]),
    ] {
        super::assert_ranges(source, D::KWhenStructureError, expected);
    }
}

#[test]
fn illegal_declaration_in_when_subject_respects_compiler_version_for_var_destructuring() {
    use DiagnosticKind as D;
    use vlie_core::{KotlinCompilerVersion, KotlinVersion, TargetVersions};

    let before = TargetVersions {
        kotlin: KotlinVersion::V2_0,
        kotlin_compiler: Some(KotlinCompilerVersion::new(2, 0, 19)),
        ..Default::default()
    };
    let after = TargetVersions {
        kotlin: KotlinVersion::V2_0,
        kotlin_compiler: Some(KotlinCompilerVersion::new(2, 0, 20)),
        ..Default::default()
    };
    // Before 2.0.20, a compiler that accepted destructured subjects accepted `var` there too.
    let var_destruct = "fun f() = when (var (a, b) = pair) { else -> a }";
    super::assert_ranges_with_version(
        var_destruct,
        D::KIllegalDeclarationInWhenSubject,
        before,
        &[],
    );
    super::assert_ranges_with_version(
        var_destruct,
        D::KIllegalDeclarationInWhenSubject,
        after,
        &["var"],
    );

    // Non-declaration expression subjects and subjectless `when` never fire.
    super::assert_ranges(
        "fun f(x: Int) = when (x) { else -> 1 }",
        D::KIllegalDeclarationInWhenSubject,
        &[],
    );
    super::assert_ranges(
        "fun f() = when { else -> 1 }",
        D::KIllegalDeclarationInWhenSubject,
        &[],
    );
}

#[test]
fn when_checks_apply_in_kotlin_scripts() {
    use DiagnosticKind as D;

    // Top-level `when {}` in a script is a statement; assigned `val x = when {}` is an expression.
    super::assert_script_ranges("when {}", D::KEmptyWhenExpression, &[]);
    super::assert_script_ranges("val x = when {}", D::KEmptyWhenExpression, &["when {}"]);
    super::assert_script_ranges("val x = when { true -> 1 }", D::KNoElseInWhen, &["when"]);
    super::assert_script_ranges(
        "val x = when (y) { else -> 1; else -> 2 }",
        D::KMultipleElseBranches,
        &["else -> 2"],
    );
    super::assert_script_ranges(
        "val x = when (y) { else -> 1; 2 -> 3 }",
        D::KElseBranchNotLast,
        &["else -> 1"],
    );
    super::assert_script_ranges(
        "when (var x = 1) { else -> x }",
        D::KIllegalDeclarationInWhenSubject,
        &["var"],
    );
    super::assert_script_ranges(
        "val x = when { 1, 2 -> 3; else -> 4 }",
        D::KWhenStructureError,
        &["1, 2 -> 3"],
    );
}

#[test]
fn nested_when_and_subject_priority_and_expression_slots() {
    use DiagnosticKind as D;

    // Outer statement `when` holding an inner value `when {}` flags only the inner one,
    // and vice versa.
    super::assert_ranges(
        "fun f() { when (x) { else -> { val y = when {} } } }",
        D::KEmptyWhenExpression,
        &["when {}"],
    );
    super::assert_ranges(
        "fun f() = when (x) { else -> { when {}; 1 } }",
        D::KEmptyWhenExpression,
        &[],
    );
    // Empty `when` in call argument, return, elvis, binary operand, and getter.
    for source in [
        "fun f() { g(when {}) }",
        "fun f(): Any { return when {} }",
        "fun f(x: Any?) = x ?: when {}",
        "fun f() = 1 + when {}",
        "val p get() = when {}",
        "fun f(x: Int) = when (x) {}",
    ] {
        let diags = check_kotlin(source, D::KEmptyWhenExpression);
        assert_eq!(diags.len(), 1, "{source}: {diags:?}");
    }

    // Subject priority: `var x by d` reports `var` first; typed `val x: Int = 1` is legal.
    super::assert_ranges(
        "fun f() = when (var x by d) { else -> x }",
        D::KIllegalDeclarationInWhenSubject,
        &["var"],
    );
    super::assert_ranges(
        "fun f() = when (val x: Int = 1) { else -> x }",
        D::KIllegalDeclarationInWhenSubject,
        &[],
    );

    // Empty `when (x) {}` has no entries so WhenStructureError stays silent;
    // multi-condition `1, 2, 3 ->` without subject fires once for the entry.
    super::assert_ranges("val x = when (y) {}", D::KWhenStructureError, &[]);
    super::assert_ranges(
        "val x = when { 1, 2, 3 -> 4; else -> 5 }",
        D::KWhenStructureError,
        &["1, 2, 3 -> 4"],
    );
}
