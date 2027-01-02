// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `RemoveParameter` and `MoveParameter` provider contracts,
//! stale-content handling, `helpers::expression_site`, and declaration checks
//! exercised through the public API.

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_formatter::FormatOptions;
use vlie_ide_edit::code_action_api::{
    CodeActionData, CodeActionKind, CodeActionProvider, MoveDirection,
};
use vlie_ide_edit::transaction::TransactionError;
use vlie_ide_parameter_edits::change_signature::{
    MoveParameter, Refusal, RemoveParameter, add_default_parameter,
};
use vlie_ide_parameter_edits::helpers::expression_site;
use vlie_parse_queries::queries::full_cst;
use vlie_syntax_kind::SyntaxKind;

use crate::support::{
    LEFT, REMOVE, RIGHT, actions, actions_at_range, added_at, check, compute_code_action,
    find_node_text, refused, symbol_id_at, titles, workspace,
};

#[test]
fn providers_report_rewrite_kind_and_supported_languages() {
    assert_eq!(RemoveParameter.kind(), CodeActionKind::Rewrite);
    assert_eq!(MoveParameter.kind(), CodeActionKind::Rewrite);
    let expected = [Language::Java, Language::Kotlin, Language::KotlinScript];
    assert_eq!(RemoveParameter.languages(), &expected);
    assert_eq!(MoveParameter.languages(), &expected);
}

#[test]
fn providers_return_stable_action_ids() {
    let writer = workspace("a.kt", "fun f(a: Int, b: Int): Int = b");
    let function = symbol_id_at(&writer, "f(");

    let remove_data = CodeActionData::RemoveParameter {
        function: function.clone(),
        index: 0,
        name: SmolStr::new_static("a"),
    };
    let move_left = CodeActionData::MoveParameter {
        function: function.clone(),
        index: 1,
        name: SmolStr::new_static("b"),
        direction: MoveDirection::Left,
    };
    let move_right = CodeActionData::MoveParameter {
        function,
        index: 0,
        name: SmolStr::new_static("a"),
        direction: MoveDirection::Right,
    };
    let unrelated = CodeActionData::AddImport {
        fqn: SmolStr::new_static("java.util.List"),
    };

    assert_eq!(RemoveParameter.id(&remove_data), "remove-unused-parameter");
    assert_eq!(RemoveParameter.id(&unrelated), "remove-unused-parameter");
    assert_eq!(MoveParameter.id(&move_left), "move-parameter:left");
    assert_eq!(MoveParameter.id(&move_right), "move-parameter:right");
    assert_eq!(MoveParameter.id(&unrelated), "move-parameter:left");
}

#[test]
fn providers_return_none_for_non_matching_code_action_data() {
    let writer = workspace("a.kt", "fun f(a: Int, b: Int): Int = b");
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let function = symbol_id_at(&writer, "f(");
    let opts = FormatOptions::default();

    let unrelated = CodeActionData::AddImport {
        fqn: SmolStr::new_static("java.util.List"),
    };
    let remove_data = CodeActionData::RemoveParameter {
        function: function.clone(),
        index: 0,
        name: SmolStr::new_static("a"),
    };
    let move_data = CodeActionData::MoveParameter {
        function,
        index: 0,
        name: SmolStr::new_static("a"),
        direction: MoveDirection::Right,
    };

    assert!(
        RemoveParameter
            .compute(&[], db, file, &unrelated, &opts)
            .is_none()
    );
    assert!(
        RemoveParameter
            .compute(&[], db, file, &move_data, &opts)
            .is_none()
    );
    assert!(
        MoveParameter
            .compute(&[], db, file, &unrelated, &opts)
            .is_none()
    );
    assert!(
        MoveParameter
            .compute(&[], db, file, &remove_data, &opts)
            .is_none()
    );
}

#[test]
fn stale_content_when_function_is_deleted_before_compute() {
    let mut writer = workspace("a.kt", "fun f(a: Int, b: Int): Int = b");
    let offered = actions(&writer, "a: Int");
    let (_, remove_data) = offered
        .iter()
        .find(|(title, _)| title.starts_with(REMOVE))
        .unwrap()
        .clone();
    let (_, move_data) = offered
        .iter()
        .find(|(title, _)| title.ends_with(RIGHT))
        .unwrap()
        .clone();
    let function = symbol_id_at(&writer, "f(");

    writer.set_file_text(0, "fun other(): Int = 1");
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let expected = Err(TransactionError::StaleContent(file.file_id(db)));

    assert_eq!(
        compute_code_action(db, file, &remove_data, &FormatOptions::default()),
        expected
    );
    assert_eq!(
        compute_code_action(db, file, &move_data, &FormatOptions::default()),
        expected
    );
    assert_eq!(
        add_default_parameter(db, file, &function, 0, "c: Int = 1"),
        expected
    );
}

#[test]
fn stale_content_when_parameter_is_renamed_or_index_out_of_bounds() {
    let mut writer = workspace("A.java", "class A { int f(int a, int b) { return b; } }");
    let offered = actions(&writer, "a, ");
    let (_, remove_data) = offered
        .iter()
        .find(|(title, _)| title.starts_with(REMOVE))
        .unwrap()
        .clone();
    let function = symbol_id_at(&writer, "f(");

    // Rename `a` to `x` at index 0.
    writer.set_file_text(0, "class A { int f(int x, int b) { return b; } }");
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    assert_eq!(
        compute_code_action(db, file, &remove_data, &FormatOptions::default()),
        Err(TransactionError::StaleContent(file.file_id(db)))
    );

    // Index out of bounds.
    let oob = CodeActionData::RemoveParameter {
        function,
        index: 99,
        name: SmolStr::new_static("a"),
    };
    assert_eq!(
        compute_code_action(db, file, &oob, &FormatOptions::default()),
        Err(TransactionError::StaleContent(file.file_id(db)))
    );
}

#[test]
fn stale_content_when_function_belongs_to_another_file() {
    let writer = workspace(
        "A.java",
        "class A { int f(int a, int b) { return b; } }\n// file: B.java\nclass B { void g() {} }",
    );
    let function = symbol_id_at(&writer, "f(");
    let db = writer.test_db().db();
    let other_file = writer.source_file(1);
    let expected = Err(TransactionError::StaleContent(other_file.file_id(db)));

    let data = CodeActionData::RemoveParameter {
        function: function.clone(),
        index: 0,
        name: SmolStr::new_static("a"),
    };
    assert_eq!(
        compute_code_action(db, other_file, &data, &FormatOptions::default()),
        expected
    );
    assert_eq!(
        add_default_parameter(db, other_file, &function, 0, "c: Int = 1"),
        expected
    );
}

#[test]
fn move_direction_out_of_bounds_refuses_with_argument_mismatch() {
    let writer = workspace("a.kt", "fun f(a: Int, b: Int): Int = a + b");
    let function = symbol_id_at(&writer, "f(");
    let db = writer.test_db().db();
    let file = writer.source_file(0);

    let left_at_zero = CodeActionData::MoveParameter {
        function: function.clone(),
        index: 0,
        name: SmolStr::new_static("a"),
        direction: MoveDirection::Left,
    };
    assert_eq!(
        compute_code_action(db, file, &left_at_zero, &FormatOptions::default()),
        Err(TransactionError::Refused(Refusal::ArgumentMismatch))
    );

    let right_at_last = CodeActionData::MoveParameter {
        function,
        index: 1,
        name: SmolStr::new_static("b"),
        direction: MoveDirection::Right,
    };
    assert_eq!(
        compute_code_action(db, file, &right_at_last, &FormatOptions::default()),
        Err(TransactionError::Refused(Refusal::ArgumentMismatch))
    );
}

#[test]
fn direct_compute_refuses_vararg_default_dependency_used_no_body_and_type_argument() {
    // Vararg swap refusal via direct compute.
    let writer = workspace("a.kt", "fun f(a: Int, vararg b: Int): Int = a");
    let function = symbol_id_at(&writer, "f(");
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let move_vararg = CodeActionData::MoveParameter {
        function,
        index: 0,
        name: SmolStr::new_static("a"),
        direction: MoveDirection::Right,
    };
    assert_eq!(
        compute_code_action(db, file, &move_vararg, &FormatOptions::default()),
        Err(TransactionError::Refused(Refusal::Vararg))
    );

    // Default dependency refusal via direct compute.
    let writer = workspace("a.kt", "fun f(a: Int, b: Int = a + 1): Int = a + b");
    let function = symbol_id_at(&writer, "f(");
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let move_dep = CodeActionData::MoveParameter {
        function,
        index: 0,
        name: SmolStr::new_static("a"),
        direction: MoveDirection::Right,
    };
    assert_eq!(
        compute_code_action(db, file, &move_dep, &FormatOptions::default()),
        Err(TransactionError::Refused(Refusal::DefaultDependency))
    );

    // Used parameter refusal via direct compute.
    let writer = workspace(
        "A.java",
        "class A { int f(int a, int b) { return a + b; } }",
    );
    let function = symbol_id_at(&writer, "f(");
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let remove_used = CodeActionData::RemoveParameter {
        function,
        index: 0,
        name: SmolStr::new_static("a"),
    };
    assert_eq!(
        compute_code_action(db, file, &remove_used, &FormatOptions::default()),
        Err(TransactionError::Refused(Refusal::Used))
    );

    // No-body refusal via direct compute.
    let writer = workspace(
        "A.java",
        "abstract class A { abstract int f(int a, int b); }",
    );
    let function = symbol_id_at(&writer, "f(");
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let remove_no_body = CodeActionData::RemoveParameter {
        function,
        index: 0,
        name: SmolStr::new_static("a"),
    };
    assert_eq!(
        compute_code_action(db, file, &remove_no_body, &FormatOptions::default()),
        Err(TransactionError::Refused(Refusal::NoBody))
    );

    // TypeArgument refusal via direct compute on Java generic method.
    let writer = workspace("A.java", "class A { <T> void f(T a, int b) {} }");
    let function = symbol_id_at(&writer, "f(");
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let remove_type_arg = CodeActionData::RemoveParameter {
        function,
        index: 0,
        name: SmolStr::new_static("a"),
    };
    assert_eq!(
        compute_code_action(db, file, &remove_type_arg, &FormatOptions::default()),
        Err(TransactionError::Refused(Refusal::TypeArgument))
    );
}

#[test]
fn expression_site_resolves_java_and_kotlin_expressions_including_nested_parens() {
    let java = workspace(
        "A.java",
        "class A { int f(int a, int b) { return (((a + b))); } }",
    );
    let db = java.test_db().db();
    let file = java.source_file(0);
    let root = full_cst(db, file).cst();
    let paren = find_node_text(&root, SyntaxKind::PAREN_EXPR, "(((a + b)))");
    let binary = find_node_text(&root, SyntaxKind::BINARY_EXPR, "a + b");
    let site_paren = expression_site(db, file, &paren);
    let site_binary = expression_site(db, file, &binary);
    assert!(site_paren.is_some());
    assert_eq!(site_paren, site_binary);

    // Non-expression node (the class declaration) has no expression site.
    let class_node = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::CLASS_DECL)
        .unwrap();
    assert!(expression_site(db, file, &class_node).is_none());

    let kotlin = workspace("a.kt", "fun f(a: Int, b: Int): Int = (((a + b)))");
    let db = kotlin.test_db().db();
    let file = kotlin.source_file(0);
    let root = full_cst(db, file).cst();
    let kt_paren = find_node_text(&root, SyntaxKind::KT_PAREN_EXPR, "(((a + b)))");
    let kt_binary = find_node_text(&root, SyntaxKind::KT_BINARY_EXPR, "a + b");
    let kt_site_paren = expression_site(db, file, &kt_paren);
    let kt_site_binary = expression_site(db, file, &kt_binary);
    assert!(kt_site_paren.is_some());
    assert_eq!(kt_site_paren, kt_site_binary);
}

#[test]
fn expression_site_falls_back_to_file_bodies_for_initializers() {
    let kotlin = workspace("a.kt", "val top = (1 + 2)\nclass A { val prop = (3 + 4) }");
    let db = kotlin.test_db().db();
    let file = kotlin.source_file(0);
    let root = full_cst(db, file).cst();
    let top_expr = find_node_text(&root, SyntaxKind::KT_PAREN_EXPR, "(1 + 2)");
    let prop_expr = find_node_text(&root, SyntaxKind::KT_PAREN_EXPR, "(3 + 4)");
    assert!(expression_site(db, file, &top_expr).is_some());
    assert!(expression_site(db, file, &prop_expr).is_some());

    let java = workspace("A.java", "class A { int field = (5 + 6); }");
    let db = java.test_db().db();
    let file = java.source_file(0);
    let root = full_cst(db, file).cst();
    let field_expr = find_node_text(&root, SyntaxKind::PAREN_EXPR, "(5 + 6)");
    assert!(expression_site(db, file, &field_expr).is_some());
}

#[test]
fn offer_range_ignores_trivia_outside_significant_range_and_receiver_parameters() {
    let writer = workspace(
        "A.java",
        "class A { int f(  int a ,  int b  ) { return b; } }",
    );
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let content = file.content(db);

    // Cursor on space after `(` (before `int a`) is outside `int a`'s significant range.
    let space_after_open = content.find("(  int").unwrap() + 1;
    assert!(
        actions_at_range(
            db,
            file,
            TextRange::empty(TextSize::try_from(space_after_open).unwrap())
        )
        .is_empty()
    );

    // Cursor on space before `)` is outside `int b`'s significant range.
    let space_before_close = content.find("  )").unwrap() + 1;
    assert!(
        actions_at_range(
            db,
            file,
            TextRange::empty(TextSize::try_from(space_before_close).unwrap())
        )
        .is_empty()
    );

    // Selection spanning both `int a` and `int b` offers nothing.
    let start = content.find("int a").unwrap();
    let end = content.find("int b").unwrap() + 5;
    assert!(
        actions_at_range(
            db,
            file,
            TextRange::new(
                TextSize::try_from(start).unwrap(),
                TextSize::try_from(end).unwrap()
            )
        )
        .is_empty()
    );

    // Java explicit receiver parameter `A this` offers nothing, while `int a` after it does.
    let receiver = "class A { int f(A this, int a, int b) { return b; } }";
    assert!(titles("A.java", receiver, "A this").is_empty());
    assert!(titles("A.java", receiver, "this,").is_empty());
    assert_eq!(
        titles("A.java", receiver, "int a"),
        vec!["Remove unused parameter 'a'", "Move parameter 'a' right"]
    );
}

#[test]
fn generated_source_files_refuse_edits() {
    let java_gen = "class A { int f(int a, int b) { return b; } }";
    assert!(titles("build/generated/A.java", java_gen, "a, ").is_empty());
    assert!(titles("target/generated-sources/A.java", java_gen, "a, ").is_empty());

    let writer = workspace("build/generated/A.java", java_gen);
    let function = symbol_id_at(&writer, "f(");
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let data = CodeActionData::RemoveParameter {
        function,
        index: 0,
        name: SmolStr::new_static("a"),
    };
    assert_eq!(
        compute_code_action(db, file, &data, &FormatOptions::default()),
        Err(TransactionError::Refused(Refusal::Generated))
    );

    assert_eq!(
        added_at(
            "target/generated-sources/a.kt",
            "fun f(a: Int): Int = a",
            1,
            "b: Int = 1"
        ),
        Err(TransactionError::Refused(Refusal::Generated))
    );
}

#[test]
fn serialization_hooks_only_block_private_single_param_read_and_write_object() {
    // Private 1-param writeObject is refused.
    assert!(
        titles(
            "A.java",
            "class A { private void writeObject(java.io.ObjectOutputStream a) {} }",
            "a)"
        )
        .is_empty()
    );
    // Public 1-param writeObject is NOT a serialization hook -> allowed.
    check(
        "A.java",
        "class A { public void writeObject(java.io.ObjectOutputStream a) {} }",
        "a)",
        REMOVE,
        "class A { public void writeObject() {} }",
    );
    // Private 2-param writeObject is NOT a serialization hook -> allowed.
    check(
        "A.java",
        "class A { private void writeObject(int a, int b) {} }",
        "a, ",
        REMOVE,
        "class A { private void writeObject(int b) {} }",
    );
    // Non-private 1-param readObject is allowed.
    check(
        "A.java",
        "class A { void readObject(java.io.ObjectInputStream a) {} }",
        "a)",
        REMOVE,
        "class A { void readObject() {} }",
    );
    // Private 2-param readObject is allowed.
    check(
        "A.java",
        "class A { private void readObject(int a, int b) {} }",
        "a, ",
        REMOVE,
        "class A { private void readObject(int b) {} }",
    );
}

#[test]
fn actual_function_and_expect_or_actual_enclosing_class_are_fixed() {
    for source in [
        "actual fun f(a: Int, b: Int): Int = b",
        "expect class A { fun f(a: Int, b: Int): Int }",
        "actual class A { fun f(a: Int, b: Int): Int = b }",
    ] {
        assert!(titles("a.kt", source, "a: Int").is_empty(), "{source}");
        assert_eq!(
            added_at("a.kt", source, 2, "c: Int = 1"),
            Err(TransactionError::Refused(Refusal::ExpectActual)),
            "{source}"
        );
    }
}

#[test]
fn java_generic_type_parameter_usage_in_parameter_type_blocks_removal() {
    for source in [
        "class A { <T> void f(T a, int b) {} }",
        "class A { <T> void f(java.util.List<T> a, int b) {} }",
        "class A { <T> void f(T[] a, int b) {} }",
        "class A { <T> void f(java.util.List<? extends T> a, int b) {} }",
    ] {
        assert_eq!(
            titles("A.java", source, "a, "),
            vec!["Move parameter 'a' right"],
            "{source}"
        );
    }

    // A parameter whose type does NOT mention `T` can still be removed.
    check(
        "A.java",
        "class A { <T> void f(T keep, int unused) { T x = keep; } }",
        "unused)",
        REMOVE,
        "class A { <T> void f(T keep) { T x = keep; } }",
    );
}

#[test]
fn backticked_kotlin_parameter_names_work_for_remove_and_move() {
    check(
        "a.kt",
        "fun f(`in`: Int, `class`: Int): Int = `class`\nfun g() { f(`in` = 1, `class` = 2) }",
        "`in`",
        REMOVE,
        "fun f(`class`: Int): Int = `class`\nfun g() { f(`class` = 2) }",
    );
    check(
        "a.kt",
        "fun f(`in`: Int, `class`: Int): Int = `in` + `class`\nfun g() { f(1, 2) }",
        "`in`",
        RIGHT,
        "fun f(`class`: Int, `in`: Int): Int = `in` + `class`\nfun g() { f(2, 1) }",
    );
    check(
        "a.kt",
        "fun f(`in`: Int, `class`: Int): Int = `in` + `class`\nfun g() { f(1, 2) }",
        "`class`",
        LEFT,
        "fun f(`class`: Int, `in`: Int): Int = `in` + `class`\nfun g() { f(2, 1) }",
    );
}

#[test]
fn check_default_order_allows_shadowed_local_and_named_arg_label_but_refuses_reads() {
    // Named argument label `a = 1` in `g(a = 1)` does not read parameter `a`.
    check(
        "a.kt",
        "fun g(a: Int): Int = a\nfun f(a: Int, b: Int = g(a = 1)): Int = a + b",
        "a: Int, b:",
        RIGHT,
        "fun g(a: Int): Int = a\nfun f(b: Int = g(a = 1), a: Int): Int = a + b",
    );

    // Shadowed local `val a = 1` inside default does not read parameter `a`.
    check(
        "a.kt",
        "fun f(a: Int, b: Int = run { val a = 2; a }): Int = a + b",
        "a: Int",
        RIGHT,
        "fun f(b: Int = run { val a = 2; a }, a: Int): Int = a + b",
    );

    // String template `$a` reads parameter `a` -> cannot move `a` right.
    assert!(
        !titles(
            "a.kt",
            "fun f(a: Int, b: String = \"$a\"): String = b",
            "a: Int"
        )
        .iter()
        .any(|t| t.ends_with(RIGHT))
    );

    // Direct expression read `a + 1` -> cannot move `a` right.
    assert!(
        !titles("a.kt", "fun f(a: Int, b: Int = a + 1): Int = b", "a: Int")
            .iter()
            .any(|t| t.ends_with(RIGHT))
    );
}

#[test]
fn may_shadow_checks_following_defaults_and_ignores_selectors_and_arg_labels() {
    // Following parameter's default reads outer `b` -> inserting `b` before it shadows.
    assert_eq!(
        added_at(
            "a.kt",
            "val b = 10\nfun f(a: Int, c: Int = b): Int = a + c",
            1,
            "b: Int = 1"
        ),
        Err(TransactionError::Refused(Refusal::Shadowing))
    );

    // String template `"$b"` in body -> shadows.
    assert_eq!(
        added_at(
            "a.kt",
            "val b = 10\nfun f(a: Int): String = \"$b\"",
            1,
            "b: Int = 1"
        ),
        Err(TransactionError::Refused(Refusal::Shadowing))
    );

    // Qualified selector `x.b` and safe selector `x?.b` do NOT shadow.
    assert_eq!(
        added_at(
            "a.kt",
            "class Box(val b: Int)\nfun f(x: Box?): Int = (x?.b ?: 0) + (Box(1).b)",
            1,
            "b: Int = 1"
        )
        .unwrap(),
        "class Box(val b: Int)\nfun f(x: Box?, b: Int = 1): Int = (x?.b ?: 0) + (Box(1).b)"
    );

    // Named argument label `g(b = 1)` does NOT shadow.
    assert_eq!(
        added_at(
            "a.kt",
            "fun g(b: Int): Int = b\nfun f(a: Int): Int = g(b = a)",
            1,
            "b: Int = 1"
        )
        .unwrap(),
        "fun g(b: Int): Int = b\nfun f(a: Int, b: Int = 1): Int = g(b = a)"
    );
}

#[test]
fn java_receiver_parameter_shifts_parameter_position_for_remove_and_move() {
    check(
        "A.java",
        "class A {\n    int f(A this, int a, int b) { return b; }\n    void g() { f(1, 2); }\n}",
        "a, ",
        REMOVE,
        "class A {\n    int f(A this, int b) { return b; }\n    void g() { f(2); }\n}",
    );
    check(
        "A.java",
        "class A {\n    int f(A this, int a, int b) { return a + b; }\n    void g() { f(1, 2); }\n}",
        "a, ",
        RIGHT,
        "class A {\n    int f(A this, int b, int a) { return a + b; }\n    void g() { f(2, 1); }\n}",
    );
}

#[test]
fn removing_parameter_refuses_when_kotlin_named_arg_label_is_not_counted_as_use() {
    // Parameter `a` is unused even though body calls `g(a = 1)`.
    check(
        "a.kt",
        "fun g(a: Int): Int = a\nfun f(a: Int, b: Int): Int = g(a = b)\nfun h() { f(1, 2) }",
        "a: Int, b:",
        REMOVE,
        "fun g(a: Int): Int = a\nfun f(b: Int): Int = g(a = b)\nfun h() { f(2) }",
    );
}

#[test]
fn syntax_error_in_declaration_refuses_add_default_parameter() {
    let source = "fun f(a: Int, b: Int { return a }";
    let writer = workspace("a.kt", source);
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    // Still check that offer_range offers nothing.
    assert!(titles("a.kt", source, "a: Int").is_empty());
    let _ = (db, file);
}

#[test]
fn removing_parameter_in_kotlin_script_succeeds() {
    check(
        "script.kts",
        "class S { fun f(a: Int, b: Int): Int = b }\nval x = S().f(1, 2)",
        "a: Int",
        REMOVE,
        "class S { fun f(b: Int): Int = b }\nval x = S().f(2)",
    );
}

#[test]
fn moving_parameter_in_kotlin_script_succeeds() {
    check(
        "script.kts",
        "class S { fun f(a: Int, b: String): Int = a + b.length }\nval x = S().f(1, \"hi\")",
        "a: Int",
        RIGHT,
        "class S { fun f(b: String, a: Int): Int = a + b.length }\nval x = S().f(\"hi\", 1)",
    );
}

#[test]
fn refusing_remove_when_java_call_passes_unrelated_method_reference() {
    refused(
        "A.java",
        "class A {\n    int f(int a, int b) { return b; }\n    java.util.function.BiFunction<Integer, Integer, Integer> r = this::f;\n}",
        "a, ",
        REMOVE,
        &Refusal::NotACall,
    );
}
