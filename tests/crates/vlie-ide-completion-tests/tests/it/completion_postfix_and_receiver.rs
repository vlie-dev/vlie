// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `postfix.rs` and `receiver.rs`: snippet escaping of
//! `$`/`\`/`}` in receiver expressions, receiver + newline + `.` rejection,
//! nullable `Boolean?`/`List?` rejecting `if`/`for` while accepting
//! `val`/`return`/`let`/`also`/`apply`, `super.` suppression, ERROR-node
//! recovery, cyclic type parameter `MAX_TYPE_DEPTH`, `IntegerLiteral`/`Unit`/
//! `Function`/`Flexible` receivers, error-containing type fallback preserving
//! nullability, and parenthesized / intersection receivers.

use rowan::TextSize;
use vlie_core::Language::{self, Java, Kotlin};
use vlie_ide_completion::completion::{CompletionItem, CompletionKind, Completions, completion};
use vlie_salsa::TestDb;

fn labels(found: &Completions) -> Vec<&str> {
    found.items.iter().map(|i| i.label.as_str()).collect()
}

fn at_cursor(language: Language, others: &[(Language, &str)], text: &str) -> Completions {
    let offset = TextSize::of(&text[..text.find('|').unwrap()]);
    let cleaned = text.replacen('|', "", 1);
    let mut db = TestDb::new();
    for &(lang, src) in others {
        db.add_file_lang(src, lang);
    }
    let file = db.add_file_lang(&cleaned, language).0;
    db.seal_workspace();
    completion(db.db(), file, offset)
}

fn snippet_items(found: &Completions) -> Vec<&CompletionItem> {
    found
        .items
        .iter()
        .filter(|i| i.kind == CompletionKind::Snippet)
        .collect()
}

fn snippet_labels(found: &Completions) -> Vec<&str> {
    snippet_items(found)
        .iter()
        .map(|i| i.label.as_str())
        .collect()
}

fn snippet_named<'a>(found: &'a Completions, label: &str) -> &'a CompletionItem {
    snippet_items(found)
        .into_iter()
        .find(|i| i.label == label)
        .unwrap_or_else(|| panic!("expected snippet {label:?} in {:?}", snippet_labels(found)))
}

#[test]
fn postfix_escapes_dollar_backslash_and_closing_brace_in_snippet_only() {
    let kotlin_string = "package kotlin\nclass String { fun length(): Int = 0 }";
    let text = "fun f(x: Int) {\n    \"$x\\\\}\".|\n}";
    let found = at_cursor(Kotlin, &[(Kotlin, kotlin_string)], text);
    let let_item = snippet_named(&found, "let");
    let snippet = let_item.snippet.as_deref().expect("let snippet");
    let plain = let_item.insert.as_deref().expect("let plain insert");

    // Plain text preserves the exact receiver characters unescaped.
    assert!(plain.contains("\"$x\\\\}\".let"), "plain={plain:?}");
    // Snippet escapes `$`, `\`, and `}` so LSP snippet parsing stays valid.
    assert!(
        snippet.contains("\\$x"),
        "snippet must escape `$`: {snippet:?}"
    );
    assert!(
        snippet.contains("\\}"),
        "snippet must escape `}}`: {snippet:?}"
    );
    assert!(
        snippet.contains("\\\\\\\\"),
        "snippet must escape `\\`: {snippet:?}"
    );
}

#[test]
fn postfix_is_rejected_when_newline_separates_receiver_and_dot() {
    let text = "class Box { fun open() {} }\n\
        fun f(box: Box) {\n\
            box\n\
            .|\n\
        }";
    let found = at_cursor(Kotlin, &[], text);
    assert!(
        snippet_items(&found).is_empty(),
        "receiver + newline + `.` must not offer postfix templates: {:?}",
        snippet_labels(&found)
    );
    // Real members are still offered across the newline.
    assert!(labels(&found).contains(&"open"), "{:?}", labels(&found));
}

#[test]
fn postfix_if_and_for_rejected_on_nullable_receivers_while_any_templates_accepted() {
    let builtins = "package kotlin\n\
        class Boolean\n\
        interface Iterator<out T> { operator fun hasNext(): Boolean; operator fun next(): T }\n\
        interface Iterable<out T> { operator fun iterator(): Iterator<T> }\n\
        interface List<out T> : Iterable<T>";

    let nullable_bool = "fun f(flag: Boolean?) {\n    flag.|\n}";
    let found_nb = at_cursor(Kotlin, &[(Kotlin, builtins)], nullable_bool);
    let nb_snips = snippet_labels(&found_nb);
    assert!(
        !nb_snips.contains(&"if"),
        "`if` must be rejected on nullable Boolean?: {nb_snips:?}"
    );
    for expected in ["let", "also", "apply", "val", "return"] {
        assert!(
            nb_snips.contains(&expected),
            "{expected} must be offered on nullable Boolean?: {nb_snips:?}"
        );
    }

    let non_null_bool = "fun f(flag: Boolean) {\n    flag.|\n}";
    let found_b = at_cursor(Kotlin, &[(Kotlin, builtins)], non_null_bool);
    assert!(
        snippet_labels(&found_b).contains(&"if"),
        "`if` must be offered on non-null Boolean: {:?}",
        snippet_labels(&found_b)
    );

    let nullable_list = "fun f(items: List<Int>?) {\n    items.|\n}";
    let found_nl = at_cursor(Kotlin, &[(Kotlin, builtins)], nullable_list);
    let nl_snips = snippet_labels(&found_nl);
    assert!(
        !nl_snips.contains(&"for"),
        "`for` must be rejected on nullable List<Int>?: {nl_snips:?}"
    );
    for expected in ["let", "also", "apply", "val", "return"] {
        assert!(
            nl_snips.contains(&expected),
            "{expected} must be offered on nullable List<Int>?: {nl_snips:?}"
        );
    }
}

#[test]
fn postfix_is_not_offered_on_super_or_in_java() {
    let kt_super = "open class Base { fun baseWork() {} }\n\
        class Sub : Base() {\n\
            fun f() { super.| }\n\
        }";
    let found_super = at_cursor(Kotlin, &[], kt_super);
    assert!(
        snippet_items(&found_super).is_empty(),
        "super. must not offer postfix templates: {:?}",
        snippet_labels(&found_super)
    );
    assert!(labels(&found_super).contains(&"baseWork"));

    let java_dot = "class Box { void open() {} void f() { this.| } }";
    let found_java = at_cursor(Java, &[], java_dot);
    assert!(
        snippet_items(&found_java).is_empty(),
        "Java must never offer Kotlin postfix templates: {:?}",
        snippet_labels(&found_java)
    );
}

#[test]
fn postfix_templates_rank_after_real_members_in_defined_order() {
    let text = "class Box { fun open() {} }\n\
        fun f(box: Box) { box.| }";
    let found = at_cursor(Kotlin, &[], text);
    let snips = snippet_items(&found);
    assert_eq!(
        snippet_labels(&found),
        ["let", "also", "apply", "val", "return"]
    );
    let open = found
        .items
        .iter()
        .find(|i| i.label == "open")
        .expect("member open");
    for snip in snips {
        assert!(
            open.score > snip.score,
            "member ({}) must rank above postfix {} ({})",
            open.score,
            snip.label,
            snip.score
        );
    }
}

#[test]
fn receiver_cyclic_type_parameter_terminates_without_overflow() {
    let kt_any = "package kotlin\nopen class Any { open fun toString(): String = \"\" }";
    let self_cycle = "class SelfCycle<T : T> {\n\
        fun f(x: T) { x.| }\n\
    }";
    let found_self = at_cursor(Kotlin, &[(Kotlin, kt_any)], self_cycle);
    // Must terminate cleanly (MAX_TYPE_DEPTH) without stack overflow.
    assert!(found_self.items.len() <= 100);

    let mutual_cycle = "class Mutual<A : B, B : A> {\n\
        fun f(x: A) { x.| }\n\
    }";
    let found_mutual = at_cursor(Kotlin, &[(Kotlin, kt_any)], mutual_cycle);
    assert!(found_mutual.items.len() <= 100);
}

#[test]
fn receiver_integer_literal_unit_function_and_flexible_types_complete_in_kotlin() {
    let builtins = "package kotlin\n\
        open class Any { open fun anyMethod() {} }\n\
        class Int : Any() { fun inc(): Int = this }\n\
        class UInt : Any() { fun uInc(): UInt = this }\n\
        object Unit : Any() { fun unitMarker() {} }";

    // IntegerLiteral (signed) -> Int members.
    let int_lit = "fun f() { 1.| }";
    let found_int = at_cursor(Kotlin, &[(Kotlin, builtins)], int_lit);
    assert!(
        labels(&found_int).contains(&"inc"),
        "IntegerLiteral receiver must offer Int members: {:?}",
        labels(&found_int)
    );

    // Function type -> Any members.
    let fn_ty = "fun f(cb: () -> Int) { cb.| }";
    let found_fn = at_cursor(Kotlin, &[(Kotlin, builtins)], fn_ty);
    assert!(
        labels(&found_fn).contains(&"anyMethod"),
        "Function type receiver must offer Any members: {:?}",
        labels(&found_fn)
    );

    // Unit-returning call -> Unit members.
    let unit_call = "fun noop(): Unit = Unit\nfun f() { noop().| }";
    let found_unit = at_cursor(Kotlin, &[(Kotlin, builtins)], unit_call);
    assert!(
        labels(&found_unit).contains(&"unitMarker"),
        "Unit receiver must offer Unit members: {:?}",
        labels(&found_unit)
    );

    // Flexible (platform) type returned from Java -> lower bound class members.
    let java_api = "package p;\n\
        public class Widget { public void spin() {} }\n\
        public class Factory { public static Widget make() { return null; } }";
    let kt_flex = "package p\nfun f() { Factory.make().| }";
    let found_flex = at_cursor(Kotlin, &[(Java, java_api)], kt_flex);
    assert!(
        labels(&found_flex).contains(&"spin"),
        "Flexible Java return type must offer Widget members: {:?}",
        labels(&found_flex)
    );
}

#[test]
fn receiver_error_containing_type_falls_back_while_preserving_nullability() {
    let builtins = "package kotlin\n\
        class Boolean\n\
        interface Iterator<out T> { operator fun hasNext(): Boolean; operator fun next(): T }\n\
        interface Iterable<out T> { operator fun iterator(): Iterator<T> }\n\
        interface Box<out T> : Iterable<T> { fun peek(): Int }";

    // `Box<Missing>?` contains a TypeKind::Error type argument, so receiver_value
    // falls back to Value::of_class(Box) while preserving Nullable -> `for` rejected!
    let nullable_err = "fun f(b: Box<Missing>?) {\n    b.|\n}";
    let found_null = at_cursor(Kotlin, &[(Kotlin, builtins)], nullable_err);
    assert!(
        labels(&found_null).contains(&"peek"),
        "fallback must still offer Box members: {:?}",
        labels(&found_null)
    );
    assert!(
        !snippet_labels(&found_null).contains(&"for"),
        "fallback on Box<Missing>? must preserve Nullable and reject `for`: {:?}",
        snippet_labels(&found_null)
    );
}

#[test]
fn receiver_parenthesized_and_java_intersection_cast_offer_all_members() {
    let java_paren = "class Box { void openBox() {} }\n\
        class A { void f(Box b) { ((b)).| } }";
    assert!(labels(&at_cursor(Java, &[], java_paren)).contains(&"openBox"));

    let kt_paren = "class Box { fun openBox() {} }\n\
        fun f(b: Box) { ((b)).| }";
    assert!(labels(&at_cursor(Kotlin, &[], kt_paren)).contains(&"openBox"));

    let java_inter = "interface Left { void leftOp(); }\n\
        interface Right { void rightOp(); }\n\
        class A { void f(Object o) { ((Left & Right) o).| } }";
    let found_inter = at_cursor(Java, &[], java_inter);
    let names = labels(&found_inter);
    assert!(names.contains(&"leftOp"), "{names:?}");
    assert!(names.contains(&"rightOp"), "{names:?}");
}

#[test]
fn receiver_error_node_recovery_finds_expression_before_stray_dot() {
    // Incomplete statement where `.` is placed right after an expression in an ERROR recovery site.
    let java = "class Box { void openBox() {} }\n\
        class A {\n\
            void f(Box b) {\n\
                b.\n\
                if (true) {}\n\
            }\n\
        }";
    let offset = TextSize::of(&java[..java.find("b.").unwrap() + 2]);
    let mut db = TestDb::new();
    let file = db.add_java(java).0;
    db.seal_workspace();
    let found = completion(db.db(), file, offset);
    assert!(
        labels(&found).contains(&"openBox"),
        "ERROR-recovered dot after expression must resolve receiver: {:?}",
        labels(&found)
    );
}
