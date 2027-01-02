// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `arguments.rs`: `Arguments::around` cursor boundaries,
//! nested unclosed calls, consecutive empty slots, direct `call_of` node
//! mapping, and `active_overload` ranking (including rejecting `chosen` when
//! `trailing_lambda` is present and `lambda == Lambda::Refused`).

use rowan::TextSize;
use vlie_core::Language::{Java, Kotlin};
use vlie_ide_signature::{call_of, signature_help};
use vlie_salsa::AvailabilityLevel::{FullSemantic, FullyParsed, OpenFilesParsed};
use vlie_salsa::TestDb;
use vlie_syntax_kind::SyntaxKind;

use crate::common::{active_summary, arg_list_at, semantic_file, single_help};

#[test]
fn cursor_boundaries_around_parentheses_in_java() {
    let decl = "class A { void f(int a, int b) {} void u() { ";
    assert_eq!(
        single_help(FullSemantic, Java, &format!("{decl}f|(1, 2); }} }}")),
        None,
        "cursor before `(` must return None"
    );
    assert_eq!(
        single_help(FullSemantic, Java, &format!("{decl}f(1, 2)|; }} }}")),
        None,
        "cursor after `)` must return None"
    );
    let after_open =
        single_help(FullSemantic, Java, &format!("{decl}f(|1, 2); }} }}")).expect("after `(`");
    assert_eq!(active_summary(&after_open), ("f(int a, int b)", Some(0)));

    let before_close =
        single_help(FullSemantic, Java, &format!("{decl}f(1, 2|); }} }}")).expect("before `)`");
    assert_eq!(active_summary(&before_close), ("f(int a, int b)", Some(1)));
}

#[test]
fn cursor_boundaries_around_parentheses_in_kotlin() {
    let decl = "fun f(a: Int, b: Int) {}\nfun u() { ";
    assert_eq!(
        single_help(FullSemantic, Kotlin, &format!("{decl}f|(1, 2) }}")),
        None,
        "cursor before `(` must return None"
    );
    assert_eq!(
        single_help(FullSemantic, Kotlin, &format!("{decl}f(1, 2)| }}")),
        None,
        "cursor after `)` must return None"
    );
    let after_open =
        single_help(FullSemantic, Kotlin, &format!("{decl}f(|1, 2) }}")).expect("after `(`");
    assert_eq!(active_summary(&after_open), ("f(a: Int, b: Int)", Some(0)));

    let before_close =
        single_help(FullSemantic, Kotlin, &format!("{decl}f(1, 2|) }}")).expect("before `)`");
    assert_eq!(
        active_summary(&before_close),
        ("f(a: Int, b: Int)", Some(1))
    );
}

#[test]
fn offset_zero_and_empty_file_return_none() {
    for language in [Java, Kotlin] {
        for level in [OpenFilesParsed, FullyParsed, FullSemantic] {
            let mut db = TestDb::at_availability(level);
            let empty = db.add_file_lang("", language).0;
            let non_empty = db
                .add_file_lang(
                    if language == Java {
                        "class A { void f(int x) { f(1); } }"
                    } else {
                        "fun f(x: Int) { f(1) }"
                    },
                    language,
                )
                .0;
            db.seal_workspace();
            assert_eq!(
                signature_help(db.db(), empty, TextSize::from(0)),
                None,
                "empty {language:?} {level:?}"
            );
            assert_eq!(
                signature_help(db.db(), non_empty, TextSize::from(0)),
                None,
                "offset 0 {language:?} {level:?}"
            );
        }
    }
}

#[test]
fn nested_unclosed_calls_select_innermost_open_call() {
    let java_decl = "\
class A {
    int inner(int x, int y) { return x; }
    void outer(int a, int b) {
        ";
    let java_cases = [
        ("outer(inner(1, |", "inner(int x, int y)", Some(1)),
        ("outer(inner(|", "inner(int x, int y)", Some(0)),
        ("outer(inner(1, 2), |", "outer(int a, int b)", Some(1)),
    ];
    for level in [FullyParsed, FullSemantic] {
        for (call, label, active) in java_cases {
            let text = format!("{java_decl}{call}");
            let help = single_help(level, Java, &text).expect("nested unclosed java");
            assert_eq!(active_summary(&help), (label, active), "{level:?} {call}");
        }
    }

    let kt_decl = "\
fun inner(x: Int, y: Int): Int = x
fun outer(a: Int, b: Int) {}
fun u() {
    ";
    let kt_cases = [
        ("outer(inner(1, |", "inner(x: Int, y: Int)", Some(1)),
        ("outer(inner(|", "inner(x: Int, y: Int)", Some(0)),
        ("outer(inner(1, 2), |", "outer(a: Int, b: Int)", Some(1)),
    ];
    for level in [FullyParsed, FullSemantic] {
        for (call, label, active) in kt_cases {
            let text = format!("{kt_decl}{call}");
            let help = single_help(level, Kotlin, &text).expect("nested unclosed kotlin");
            assert_eq!(active_summary(&help), (label, active), "{level:?} {call}");
        }
    }
}

#[test]
fn consecutive_empty_argument_slots_advance_active_parameter() {
    let java_decl = "class A { void f(int a, int b, int c) {} void u() { ";
    let java_cases = [
        ("f(|, , );", Some(0)),
        ("f(, |, );", Some(1)),
        ("f(, , |);", Some(2)),
    ];
    for level in [FullyParsed, FullSemantic] {
        for (call, expected) in java_cases {
            let text = format!("{java_decl}{call} }} }}");
            let help = single_help(level, Java, &text).expect("java empty slots");
            assert_eq!(
                active_summary(&help),
                ("f(int a, int b, int c)", expected),
                "{level:?} {call}"
            );
        }
    }

    let kt_decl = "fun f(a: Int, b: Int, c: Int) {}\nfun u() { ";
    let kt_cases = [
        ("f(|, , )", Some(0)),
        ("f(, |, )", Some(1)),
        ("f(, , |)", Some(2)),
    ];
    for level in [FullyParsed, FullSemantic] {
        for (call, expected) in kt_cases {
            let text = format!("{kt_decl}{call} }}");
            let help = single_help(level, Kotlin, &text).expect("kotlin empty slots");
            assert_eq!(
                active_summary(&help),
                ("f(a: Int, b: Int, c: Int)", expected),
                "{level:?} {call}"
            );
        }
    }
}

#[test]
fn call_of_maps_java_plain_constructor_and_enum_calls() {
    let plain_src = "class A { void f(int x) { f(|1); } }";
    let (db, file, offset) = semantic_file(Java, plain_src);
    let root = vlie_parse_queries::queries::full_cst(db.db(), file).cst();
    let list = arg_list_at(&root, offset).expect("java arg list");
    let call = call_of(&list).expect("java plain call_of");
    assert_eq!(call.kind(), SyntaxKind::CALL_EXPR);

    let ctor_src = "class Box { Box(int x) {} void f() { new Box(|1); } }";
    let (db, file, offset) = semantic_file(Java, ctor_src);
    let root = vlie_parse_queries::queries::full_cst(db.db(), file).cst();
    let list = arg_list_at(&root, offset).expect("java ctor arg list");
    let call = call_of(&list).expect("java ctor call_of");
    assert_eq!(call.kind(), SyntaxKind::NEW_EXPR);

    let enum_src = "enum E { A(|1); E(int x) {} }";
    let (db, file, offset) = semantic_file(Java, enum_src);
    let root = vlie_parse_queries::queries::full_cst(db.db(), file).cst();
    let list = arg_list_at(&root, offset).expect("java enum arg list");
    let call = call_of(&list).expect("java enum call_of");
    assert_eq!(call, list, "enum constant call_of returns the ARG_LIST");
}

#[test]
fn call_of_maps_kotlin_plain_enum_and_delegation_calls() {
    let plain_src = "fun f(x: Int) { f(|1) }";
    let (db, file, offset) = semantic_file(Kotlin, plain_src);
    let root = vlie_parse_queries::queries::full_cst(db.db(), file).cst();
    let list = arg_list_at(&root, offset).expect("kotlin arg list");
    let call = call_of(&list).expect("kotlin plain call_of");
    assert_eq!(call.kind(), SyntaxKind::KT_CALL_EXPR);

    let enum_src = "enum class E(x: Int) { A(|1) }";
    let (db, file, offset) = semantic_file(Kotlin, enum_src);
    let root = vlie_parse_queries::queries::full_cst(db.db(), file).cst();
    let list = arg_list_at(&root, offset).expect("kotlin enum arg list");
    let call = call_of(&list).expect("kotlin enum call_of");
    assert_eq!(
        call, list,
        "KT_ENUM_ENTRY call_of returns the KT_VALUE_ARG_LIST"
    );

    let obj_src = "open class B(x: Int)\nfun f() = object : B(|1) {}";
    let (db, file, offset) = semantic_file(Kotlin, obj_src);
    let root = vlie_parse_queries::queries::full_cst(db.db(), file).cst();
    let list = arg_list_at(&root, offset).expect("object delegation arg list");
    let call = call_of(&list).expect("object literal call_of");
    assert_eq!(call.kind(), SyntaxKind::KT_OBJECT_LITERAL);

    let super_src = "open class B(x: Int)\nclass C : B(|1)";
    let (db, file, offset) = semantic_file(Kotlin, super_src);
    let root = vlie_parse_queries::queries::full_cst(db.db(), file).cst();
    let list = arg_list_at(&root, offset).expect("super delegation arg list");
    let call = call_of(&list).expect("delegation specifier call_of");
    assert_eq!(call.kind(), SyntaxKind::KT_DELEGATION_SPECIFIER);
}

#[test]
fn call_of_absorbs_trailing_lambda_and_stacked_label_annotation() {
    let cases = [
        "fun f(x: Int, b: () -> Unit) {}\nfun u() { f(|1) {} }",
        "fun f(x: Int, b: () -> Unit) {}\nfun u() { f(|1) @Suppress(\"a\") x@{} }",
        "fun f(x: Int, b: () -> Unit) {}\nfun u() { f(|1) @Suppress(\"a\") @Suppress(\"b\") x@{} }",
    ];
    for source in cases {
        let (db, file, offset) = semantic_file(Kotlin, source);
        let root = vlie_parse_queries::queries::full_cst(db.db(), file).cst();
        let list = arg_list_at(&root, offset).expect("trailing lambda arg list");
        let inner_call = list.parent().expect("inner KT_CALL_EXPR");
        let outer = call_of(&list).expect("outer call_of");
        assert_eq!(outer.kind(), SyntaxKind::KT_CALL_EXPR, "{source}");
        assert_ne!(
            outer, inner_call,
            "trailing lambda must lift call_of to outer KT_CALL_EXPR: {source}"
        );
    }
}

#[test]
fn call_of_does_not_absorb_non_lambda_sibling_expression() {
    let source = "fun f(x: Int): Int = x\nfun u() { val y = f(|1) + 2 }";
    let (db, file, offset) = semantic_file(Kotlin, source);
    let root = vlie_parse_queries::queries::full_cst(db.db(), file).cst();
    let list = arg_list_at(&root, offset).expect("arg list before + 2");
    let inner_call = list.parent().expect("inner KT_CALL_EXPR");
    let call = call_of(&list).expect("call_of");
    assert_eq!(
        call, inner_call,
        "`f(1) + 2` must keep the inner KT_CALL_EXPR"
    );
}

#[test]
fn call_of_returns_none_for_root_syntax_node() {
    let (db, file, _) = semantic_file(Kotlin, "fun f(|) {}");
    let root = vlie_parse_queries::queries::full_cst(db.db(), file).cst();
    assert_eq!(call_of(&root), None);
}

#[test]
fn active_overload_rejects_chosen_when_trailing_lambda_is_refused() {
    // Inference may resolve the 1-arg `Int` overload even with a trailing
    // lambda error; `active_overload` must reject it when another overload
    // accepts the trailing lambda.
    let source = "\
fun run(a: Int) {}
fun run(a: Int, block: () -> Unit) {}
fun caller() {
    run(|1) {}
}
";
    let help = single_help(FullSemantic, Kotlin, source).expect("trailing lambda ranking");
    assert_eq!(
        active_summary(&help),
        ("run(a: Int, block: () -> Unit)", Some(0))
    );

    let two_arg_refused = "\
fun run(a: Int, b: Int) {}
fun run(a: Int, block: () -> Unit) {}
fun caller() {
    run(|1) {}
}
";
    let help2 =
        single_help(FullSemantic, Kotlin, two_arg_refused).expect("trailing lambda over 2-int");
    assert_eq!(
        active_summary(&help2),
        ("run(a: Int, block: () -> Unit)", Some(0))
    );
}

#[test]
fn active_overload_falls_back_from_trailing_comma_to_written_count() {
    let source = "\
fun f(a: Int) {}
fun f(a: Int, b: String) {}
fun u() {
    f(1, \"x\", |)
}
";
    for level in [FullyParsed, FullSemantic] {
        let help = single_help(level, Kotlin, source).expect("fallback to written");
        assert_eq!(
            active_summary(&help),
            ("f(a: Int, b: String)", None),
            "{level:?}"
        );
    }
}

#[test]
fn active_overload_falls_back_to_active_name_when_arguments_overflow() {
    let source = "\
fun f(a: Int) {}
fun f(target: String, extra: Int) {}
fun u() {
    f(1, 2, 3, target = |\"ok\")
}
";
    for level in [FullyParsed, FullSemantic] {
        let help = single_help(level, Kotlin, source).expect("fallback to active_name");
        assert_eq!(
            active_summary(&help),
            ("f(target: String, extra: Int)", None),
            "{level:?}"
        );
    }
}

#[test]
fn active_overload_ranks_all_filled_over_required_defaults_over_partly() {
    let source = "\
fun g(a: Int, b: Int, c: Int) {}
fun g(a: Int, b: Int = 0) {}
fun g(a: Int) {}
fun u() {
    g(|1)
}
";
    for level in [FullyParsed, FullSemantic] {
        let help = single_help(level, Kotlin, source).expect("filled ranking");
        assert_eq!(active_summary(&help), ("g(a: Int)", Some(0)), "{level:?}");
    }
}

#[test]
fn java_trailing_comma_counts_empty_slot_while_kotlin_trims_before_cursor() {
    let java = "\
class A {
    void f(int a) {}
    void f(int a, int b) {}
    void u() { f(1|, ); }
}
";
    for level in [FullyParsed, FullSemantic] {
        let help = single_help(level, Java, java).expect("Java trailing comma");
        assert_eq!(
            active_summary(&help),
            ("f(int a, int b)", Some(0)),
            "Java trailing comma creates a second slot: {level:?}"
        );
    }

    let kotlin = "\
fun f(a: Int) {}
fun f(a: Int, b: Int) {}
fun u() { f(1|, ) }
";
    for level in [FullyParsed, FullSemantic] {
        let help = single_help(level, Kotlin, kotlin).expect("Kotlin trailing comma");
        assert_eq!(
            active_summary(&help),
            ("f(a: Int)", Some(0)),
            "Kotlin trailing comma before cursor does not add an extra argument: {level:?}"
        );
    }
}

#[test]
fn mixed_positional_and_reordered_named_arguments_track_active_parameter() {
    let source = "\
fun send(host: String, port: Int, tls: Boolean, timeout: Long) {}
fun u() {
    send(\"example.com\", timeout = 5000L, tls = |true, port = 443)
}
";
    for level in [FullyParsed, FullSemantic] {
        let help = single_help(level, Kotlin, source).expect("reordered named args");
        assert_eq!(
            active_summary(&help),
            (
                "send(host: String, port: Int, tls: Boolean, timeout: Long)",
                Some(2)
            ),
            "{level:?}"
        );
    }
}

#[test]
fn vararg_with_zero_trailing_arguments_fills_all_parameters() {
    let source = "\
fun log(head: String, extra: Int) {}
fun log(head: String, vararg tags: String) {}
fun u() {
    log(|\"hello\")
}
";
    for level in [FullyParsed, FullSemantic] {
        let help = single_help(level, Kotlin, source).expect("zero-arg vararg");
        assert_eq!(
            active_summary(&help),
            ("log(head: String, vararg tags: String)", Some(0)),
            "{level:?}"
        );
    }
}
