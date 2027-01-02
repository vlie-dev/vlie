// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `named_arguments.rs` and `names.rs`: Kotlin named-argument
//! retyping before `=`, backtick-quoted parameter names, overloaded call
//! deduplication, non-`(`/`non-,` suppression, `still_declaring` in Java and
//! Kotlin, recursive local `fun`, parameter defaults reading earlier params,
//! extension receiver shadowing, and keyword locality tiers.

use rowan::TextSize;
use vlie_core::Language::{self, Java, Kotlin};
use vlie_ide_completion::completion::{CompletionItem, CompletionKind, Completions, completion};
use vlie_salsa::TestDb;

fn labels(found: &Completions) -> Vec<&str> {
    found.items.iter().map(|i| i.label.as_str()).collect()
}

fn at_cursor(language: Language, text: &str) -> Completions {
    let offset = TextSize::of(&text[..text.find('|').unwrap()]);
    let cleaned = text.replacen('|', "", 1);
    let mut db = TestDb::new();
    let file = db.add_file_lang(&cleaned, language).0;
    db.seal_workspace();
    completion(db.db(), file, offset)
}

fn item_named<'a>(found: &'a Completions, label: &str) -> &'a CompletionItem {
    found
        .items
        .iter()
        .find(|i| i.label == label)
        .unwrap_or_else(|| panic!("expected {label:?} in {:?}", labels(found)))
}

#[test]
fn named_arguments_offered_after_open_paren_and_comma_with_equals_suffix() {
    let text = "fun send(host: String, port: Int, tls: Boolean) {}\n\
        fun f() { send(\"localhost\", |) }";
    let found = at_cursor(Kotlin, text);
    let port = item_named(&found, "port =");
    assert_eq!(port.kind, CompletionKind::Parameter);
    assert_eq!(port.insert.as_deref(), Some("port = "));
    assert_eq!(port.detail.as_deref(), Some("port: Int"));

    let tls = item_named(&found, "tls =");
    assert_eq!(tls.insert.as_deref(), Some("tls = "));

    assert!(
        !labels(&found).contains(&"host ="),
        "already-passed positional parameter must not be offered: {:?}",
        labels(&found)
    );
}

#[test]
fn named_arguments_retyping_before_existing_equals_omits_duplicate_equals() {
    let text = "fun configure(timeout: Int, retries: Int) {}\n\
        fun f() { configure(ti| = 30) }";
    let found = at_cursor(Kotlin, text);
    let timeout = item_named(&found, "timeout =");
    assert_eq!(
        timeout.insert.as_deref(),
        Some("timeout"),
        "retyping before existing `=` must insert only the identifier"
    );
}

#[test]
fn named_arguments_quote_backtick_kotlin_parameter_names_with_and_without_equals() {
    let fresh = "fun query(`in`: Int, `is`: String) {}\n\
        fun f() { query(|) }";
    let found_fresh = at_cursor(Kotlin, fresh);
    let in_param = item_named(&found_fresh, "in =");
    assert_eq!(in_param.insert.as_deref(), Some("`in` = "));
    let is_param = item_named(&found_fresh, "is =");
    assert_eq!(is_param.insert.as_deref(), Some("`is` = "));

    let retype = "fun query(`in`: Int, `is`: String) {}\n\
        fun f() { query(i| = 1) }";
    let found_retype = at_cursor(Kotlin, retype);
    let in_retype = item_named(&found_retype, "in =");
    assert_eq!(in_retype.insert.as_deref(), Some("`in`"));
}

#[test]
fn named_arguments_merge_overloaded_calls_without_duplicate_names() {
    let text = "fun connect(host: String, port: Int) {}\n\
        fun connect(host: String, timeout: Long) {}\n\
        fun f() { connect(|) }";
    let found = at_cursor(Kotlin, text);
    let names = labels(&found);
    assert!(names.contains(&"host ="), "{names:?}");
    assert!(names.contains(&"port ="), "{names:?}");
    assert!(names.contains(&"timeout ="), "{names:?}");
    assert_eq!(
        names.iter().filter(|&&l| l == "host =").count(),
        1,
        "shared parameter name across overloads must appear once: {names:?}"
    );
}

#[test]
fn named_arguments_absent_after_non_paren_and_non_comma_tokens() {
    let cases = [
        "fun take(count: Int, label: String) {}\nfun f() { take(1 + |) }",
        "fun take(count: Int, label: String) {}\nfun f() { take(count = |) }",
        "fun take(count: Int, label: String) {}\nfun f(x: Int) { take(x.|) }",
    ];
    for text in cases {
        let found = at_cursor(Kotlin, text);
        let named_args: Vec<_> = found
            .items
            .iter()
            .filter(|i| i.label.ends_with(" ="))
            .collect();
        assert!(
            named_args.is_empty(),
            "{text}: no named argument should be offered here: {named_args:?}"
        );
    }
}

#[test]
fn java_calls_never_offer_named_arguments() {
    let text = "class A { void take(int count, String label) {} void f() { take(|); } }";
    let found = at_cursor(Java, text);
    assert!(
        found.items.iter().all(|i| !i.label.ends_with(" =")),
        "{:?}",
        labels(&found)
    );
}

#[test]
fn java_still_declaring_excludes_self_in_initializer_but_includes_prior_declarator() {
    let self_init = "class Box {}\n\
        class A { void f() { Box myBox = myB| } }";
    let found_self = at_cursor(Java, self_init);
    assert!(
        !labels(&found_self).contains(&"myBox"),
        "variable must not be offered in its own initializer: {:?}",
        labels(&found_self)
    );

    let multi_decl = "class A { void f() { int firstVal = 1, secondVal = firstVal + |; } }";
    let found_multi = at_cursor(Java, multi_decl);
    let names = labels(&found_multi);
    assert!(
        names.contains(&"firstVal"),
        "earlier declarator in same statement must be visible: {names:?}"
    );
    assert!(
        !names.contains(&"secondVal"),
        "current declarator must not be visible in its own initializer: {names:?}"
    );

    let after_semi = "class A { void f() { int doneVal = 1; int next = done|; } }";
    let found_after = at_cursor(Java, after_semi);
    assert!(labels(&found_after).contains(&"doneVal"));
}

#[test]
fn java_for_loop_initializer_variable_is_visible_in_condition_and_body() {
    let in_cond = "class A { void f() { for (int idx = 0; id| < 10; idx++) {} } }";
    assert!(labels(&at_cursor(Java, in_cond)).contains(&"idx"));

    let in_body = "class A { void f() { for (int idx = 0; idx < 10; idx++) { int y = id|; } } }";
    assert!(labels(&at_cursor(Java, in_body)).contains(&"idx"));
}

#[test]
fn kotlin_still_declaring_excludes_incomplete_multiline_property_and_includes_completed_one() {
    let same_line = "fun f() {\n    val alphaVal = alp|\n}";
    assert!(
        !labels(&at_cursor(Kotlin, same_line)).contains(&"alphaVal"),
        "Kotlin property must not be offered in its own initializer"
    );

    // Incomplete `val x = \n |` still has `=` as last token, so `x` is still declaring!
    let multiline_eq = "fun f() {\n    val alphaVal =\n    alp|\n}";
    assert!(
        !labels(&at_cursor(Kotlin, multiline_eq)).contains(&"alphaVal"),
        "Kotlin property after `=\\n` is still being declared"
    );

    // Completed `val x = 1\n |` ended at newline, so `x` IS visible!
    let completed = "fun f() {\n    val alphaVal = 1\n    alp|\n}";
    assert!(
        labels(&at_cursor(Kotlin, completed)).contains(&"alphaVal"),
        "Kotlin property completed on prior line must be visible"
    );
}

#[test]
fn kotlin_local_fun_is_recursively_visible_inside_its_own_body() {
    let text = "fun outer() {\n\
        fun factorial(n: Int): Int {\n\
            return if (n <= 1) 1 else n * fact|(n - 1)\n\
        }\n\
    }";
    let found = at_cursor(Kotlin, text);
    assert!(
        labels(&found).contains(&"factorial"),
        "local Kotlin function must be visible recursively in its own body: {:?}",
        labels(&found)
    );
}

#[test]
fn kotlin_parameter_default_value_reads_earlier_params_and_excludes_self() {
    let text = "class Build(firstArg: Int, secondArg: Int = fir|)";
    let found = at_cursor(Kotlin, text);
    let names = labels(&found);
    assert!(
        names.contains(&"firstArg"),
        "earlier parameter must be visible in later parameter default value: {names:?}"
    );
    assert!(
        !names.contains(&"secondArg"),
        "parameter must not be visible in its own default value: {names:?}"
    );

    let self_ref = "class Build(firstArg: Int, secondArg: Int = sec|)";
    assert!(
        !labels(&at_cursor(Kotlin, self_ref)).contains(&"secondArg"),
        "parameter must not be visible in its own default value"
    );
}

#[test]
fn kotlin_extension_function_exposes_receiver_members_and_locals_shadow_properties() {
    let text = "class Receiver {\n\
            val label: String = \"\"\n\
            val count: Int = 0\n\
            fun ping() {}\n\
        }\n\
        fun Receiver.inspect() {\n\
            val label = 42\n\
            |\n\
        }";
    let found = at_cursor(Kotlin, text);
    let names = labels(&found);
    assert!(names.contains(&"count"), "{names:?}");
    assert!(names.contains(&"ping"), "{names:?}");
    let label_item = item_named(&found, "label");
    assert_eq!(
        label_item.kind,
        CompletionKind::Variable,
        "local variable must shadow receiver property of same name"
    );
}

#[test]
fn keyword_locality_tiers_rank_prefix_match_with_locals_and_scattered_with_remote() {
    // Prefix match `ret` puts `return` in Locality::Scope (3000+), ahead of Member (2000+).
    let prefix_text = "class Host {\n\
        int retryCount;\n\
        void f() { ret| }\n\
    }";
    let found_prefix = at_cursor(Java, prefix_text);
    let ret = item_named(&found_prefix, "return");
    let field = item_named(&found_prefix, "retryCount");
    assert!(
        ret.score > field.score,
        "prefix-matched keyword ({}) must rank in Scope above Member field ({})",
        ret.score,
        field.score
    );

    // Scattered subsequence `rn` matches `return` (score 5) -> Locality::Remote (0+),
    // below a Member field matching `rn` (2000+).
    let scattered_text = "class Host {\n\
        int rnField;\n\
        void f() { rn| }\n\
    }";
    let found_scattered = at_cursor(Java, scattered_text);
    let ret_s = item_named(&found_scattered, "return");
    let field_s = item_named(&found_scattered, "rnField");
    assert!(
        field_s.score > ret_s.score,
        "scattered keyword ({}) must rank in Remote below Member field ({})",
        ret_s.score,
        field_s.score
    );
}
