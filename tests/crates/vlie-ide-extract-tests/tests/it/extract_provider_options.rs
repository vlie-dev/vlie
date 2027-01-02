// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public API contract tests for `ExtractLocal`: provider metadata, CLI option
//! keys, option overrides, parse-error and type-filtering guards, and stale
//! content detection.

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_core::config_defaults::ExtractLocalOptions;
use vlie_core::{ContentHash, Language};
use vlie_ide_edit::code_action_api::{CodeActionData, CodeActionKind, CodeActionProvider};
use vlie_ide_edit::formatting::FormatOptions;
use vlie_ide_edit::transaction::TransactionError;
use vlie_ide_extract::refactor::ExtractLocal;
use vlie_salsa::TestDb;

use crate::common::{
    apply_tx, compute_action, compute_action_with_options, range, set_java_version,
};

#[test]
fn provider_metadata_reports_extract_kind_and_supported_languages() {
    assert_eq!(ExtractLocal.kind(), CodeActionKind::Extract);
    assert_eq!(
        ExtractLocal.languages(),
        &[Language::Java, Language::Kotlin, Language::KotlinScript]
    );
}

#[test]
fn provider_id_distinguishes_single_and_replace_all_actions() {
    let single = CodeActionData::ExtractLocal {
        start: 0,
        end: 5,
        expression_hash: ContentHash::of("1 + 2"),
        replace_all_occurrences: false,
    };
    let all = CodeActionData::ExtractLocal {
        start: 0,
        end: 5,
        expression_hash: ContentHash::of("1 + 2"),
        replace_all_occurrences: true,
    };
    let unrelated = CodeActionData::AddImport {
        fqn: SmolStr::from("java.util.List"),
    };

    assert_eq!(ExtractLocal.id(&single), "extract-local-variable");
    assert_eq!(ExtractLocal.id(&all), "extract-local-variable:all");
    assert_eq!(ExtractLocal.id(&unrelated), "extract-local-variable");
}

#[test]
fn cli_option_keys_vary_by_language_and_ignore_unrelated_action_data() {
    let unrelated = CodeActionData::AddImport {
        fqn: SmolStr::from("java.util.List"),
    };
    let extract_data = CodeActionData::ExtractLocal {
        start: 0,
        end: 3,
        expression_hash: ContentHash::of("1+2"),
        replace_all_occurrences: false,
    };

    let (java_db, java_file) = crate::common::single_java("class A { int f() { return 1 + 2; } }");
    assert_eq!(
        ExtractLocal.cli_option_keys(java_db.db(), java_file, &extract_data),
        vec![
            SmolStr::from("name"),
            SmolStr::from("replace_all_occurrences"),
            SmolStr::from("declare_final"),
            SmolStr::from("use_var"),
        ]
    );
    assert!(
        ExtractLocal
            .cli_option_keys(java_db.db(), java_file, &unrelated)
            .is_empty()
    );

    let (kt_db, kt_file) = crate::common::single_kotlin("fun f(): Int { return 1 + 2 }");
    assert_eq!(
        ExtractLocal.cli_option_keys(kt_db.db(), kt_file, &extract_data),
        vec![
            SmolStr::from("name"),
            SmolStr::from("replace_all_occurrences"),
        ]
    );
    assert!(
        ExtractLocal
            .cli_option_keys(kt_db.db(), kt_file, &unrelated)
            .is_empty()
    );

    let mut kts_db = TestDb::new();
    let (kts_file, _) = kts_db.add_file_lang("val x = 1 + 2", Language::KotlinScript);
    kts_db.seal_workspace();
    assert_eq!(
        ExtractLocal.cli_option_keys(kts_db.db(), kts_file, &extract_data),
        vec![
            SmolStr::from("name"),
            SmolStr::from("replace_all_occurrences"),
        ]
    );
}

#[test]
fn compute_returns_none_for_non_extract_local_code_action_data() {
    let (db, file) = crate::common::single_java("class A { int f() { return 1 + 2; } }");
    let unrelated = CodeActionData::AddImport {
        fqn: SmolStr::from("java.util.List"),
    };
    assert!(
        ExtractLocal
            .compute(&[], db.db(), file, &unrelated, &FormatOptions::default())
            .is_none()
    );
    assert!(
        ExtractLocal
            .compute_with_options(
                &[],
                db.db(),
                file,
                &unrelated,
                &FormatOptions::default(),
                &[("name".to_owned(), "x".to_owned())],
            )
            .is_none()
    );
}

#[test]
fn parse_error_intersecting_selection_is_refused_in_offer() {
    for (language, source, expr) in [
        (
            Language::Java,
            "class A { int f() { return 12 + ; } }",
            "12 + ;",
        ),
        (
            Language::Java,
            "class A { int f() { return (12 + ); } }",
            "(12 + )",
        ),
        (Language::Kotlin, "fun f(): Int { return 12 + }", "12 +"),
        (
            Language::Kotlin,
            "fun f(): Int { return (12 + ) }",
            "(12 + )",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(source, language).0;
        db.seal_workspace();
        assert!(
            ExtractLocal
                .offer_range(db.db(), file, range(source, expr))
                .is_empty(),
            "{language:?}: {source}"
        );
    }
}

#[test]
fn unrelated_parse_error_elsewhere_in_file_does_not_block_extraction() {
    for (language, source, expected_decl) in [
        (
            Language::Java,
            "class A {\n    int f() {\n        return 12 + 30;\n    }\n    void broken( { }\n}",
            "final int value = 12 + 30;",
        ),
        (
            Language::Kotlin,
            "fun f(): Int {\n    return 12 + 30\n}\nfun broken( { }",
            "val int = 12 + 30",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(source, language).0;
        db.seal_workspace();
        let actions = ExtractLocal.offer_range(db.db(), file, range(source, "12 + 30"));
        assert_eq!(actions.len(), 1, "{language:?}: {source}");
        let tx = compute_action(db.db(), file, &actions[0].1).unwrap();
        let edited = apply_tx(source, &tx);
        assert!(edited.contains(expected_decl), "{edited}");
    }
}

#[test]
fn parse_error_introduced_between_offer_and_compute_returns_stale_content() {
    let before = "class A {\n    int f() {\n        return (12 + 30);\n    }\n}";
    let (mut db, file) = crate::common::single_java(before);
    let actions = ExtractLocal.offer_range(db.db(), file, range(before, "12 + 30"));
    assert_eq!(actions.len(), 1);
    let action = actions[0].1.clone();

    // Introduce a syntax error overlapping the expression range.
    let after = "class A {\n    int f() {\n        return (12 +   );\n    }\n}";
    db.set_file_text(file, after);
    assert_eq!(
        compute_action(db.db(), file, &action),
        Err(TransactionError::StaleContent(file.file_id(db.db())))
    );
}

#[test]
fn error_never_and_void_or_unit_expressions_are_refused() {
    for (language, source, expr) in [
        // TypeKind::Error from unresolved identifier in Java and Kotlin
        (
            Language::Java,
            "class A { int f() { return missingSymbol; } }",
            "missingSymbol",
        ),
        (
            Language::Kotlin,
            "fun f(): Int { return missingSymbol }",
            "missingSymbol",
        ),
        // TypeKind::Unit (void in Java, Unit in Kotlin)
        (
            Language::Java,
            "class A { void side() {} void f() { side(); } }",
            "side()",
        ),
        (
            Language::Kotlin,
            "fun side(): Unit {}\nfun f(): Unit { return side() }",
            "side()",
        ),
        // TypeKind::Never (`Nothing` from throw/return in Kotlin)
        (
            Language::Kotlin,
            "fun fail(): Nothing = throw RuntimeException()\nfun f(): Int { return fail() }",
            "fail()",
        ),
        (
            Language::Kotlin,
            "fun f(): Int { return (throw RuntimeException()) }",
            "(throw RuntimeException())",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(source, language).0;
        db.seal_workspace();
        assert!(
            ExtractLocal
                .offer_range(db.db(), file, range(source, expr))
                .is_empty(),
            "{language:?}: {source}"
        );
    }
}

#[test]
fn offer_range_with_options_handles_use_var_false_and_invalid_values() {
    let source = "class A { Object f() { return new Object() {}; } }";
    let (mut db, file) = crate::common::single_java(source);
    set_java_version(&mut db, file, 21);

    // When config has `use_var = true`, `offer_range_with_options` with
    // `use_var = false` still filters only `enabled == true` into probe_overrides,
    // so the offer succeeds (deferring the explicit InvalidOption error to compute).
    db.db_mut().set_extract_local_options(ExtractLocalOptions {
        use_var: true,
        ..Default::default()
    });
    let actions_false = ExtractLocal.offer_range_with_options(
        db.db(),
        file,
        range(source, "new Object() {}"),
        &[("use_var".to_owned(), "false".to_owned())],
    );
    assert_eq!(actions_false.len(), 1);
    let err = compute_action_with_options(
        db.db(),
        file,
        &actions_false[0].1,
        &[("use_var".to_owned(), "false".to_owned())],
    );
    assert!(matches!(
        err,
        Err(TransactionError::InvalidOption { ref key, .. }) if key == "use_var"
    ));

    // When config has `use_var = false`, an invalid `use_var=maybe` is ignored
    // during offer (so anonymous class is not offered) and rejected during compute
    // on a normal expression.
    db.db_mut().set_extract_local_options(ExtractLocalOptions {
        use_var: false,
        ..Default::default()
    });
    let actions_maybe = ExtractLocal.offer_range_with_options(
        db.db(),
        file,
        range(source, "new Object() {}"),
        &[("use_var".to_owned(), "maybe".to_owned())],
    );
    assert!(actions_maybe.is_empty());

    let normal = "class A { int f() { return 12 + 30; } }";
    let (db_normal, file_normal) = crate::common::single_java(normal);
    let normal_actions =
        ExtractLocal.offer_range(db_normal.db(), file_normal, range(normal, "12 + 30"));
    let invalid_var = compute_action_with_options(
        db_normal.db(),
        file_normal,
        &normal_actions[0].1,
        &[("use_var".to_owned(), "maybe".to_owned())],
    );
    assert!(matches!(
        invalid_var,
        Err(TransactionError::InvalidOption { ref key, ref reason })
            if key == "use_var" && reason.contains("maybe")
    ));
}

#[test]
fn replace_all_occurrences_option_overrides_action_default_and_config() {
    let source = "class A { int f(int n) { int x = n + 1; return n + 1; } }";
    let (mut db, file) = crate::common::single_java(source);

    // Default config: replace_all_occurrences = false -> two actions offered.
    let actions = ExtractLocal.offer_range(db.db(), file, range(source, "n + 1"));
    assert_eq!(actions.len(), 2);
    let single_action = &actions[0].1;
    let all_action = &actions[1].1;
    assert_eq!(ExtractLocal.id(single_action), "extract-local-variable");
    assert_eq!(ExtractLocal.id(all_action), "extract-local-variable:all");

    // Passing replace_all_occurrences=false on the `:all` action replaces only one.
    let tx_one = compute_action_with_options(
        db.db(),
        file,
        all_action,
        &[("replace_all_occurrences".to_owned(), "false".to_owned())],
    )
    .unwrap();
    let edited_one = apply_tx(source, &tx_one);
    assert_eq!(edited_one.matches("n + 1").count(), 2, "{edited_one}");

    // Passing replace_all_occurrences=true on the single action replaces both.
    let tx_all = compute_action_with_options(
        db.db(),
        file,
        single_action,
        &[("replace_all_occurrences".to_owned(), "true".to_owned())],
    )
    .unwrap();
    let edited_all = apply_tx(source, &tx_all);
    assert_eq!(edited_all.matches("n + 1").count(), 1, "{edited_all}");

    // With config replace_all_occurrences = true, passing false still replaces only one.
    db.db_mut().set_extract_local_options(ExtractLocalOptions {
        replace_all_occurrences: true,
        ..Default::default()
    });
    let cfg_actions = ExtractLocal.offer_range(db.db(), file, range(source, "n + 1"));
    assert_eq!(cfg_actions.len(), 1);
    assert_eq!(
        ExtractLocal.id(&cfg_actions[0].1),
        "extract-local-variable:all"
    );
    let tx_override = compute_action_with_options(
        db.db(),
        file,
        &cfg_actions[0].1,
        &[("replace_all_occurrences".to_owned(), "false".to_owned())],
    )
    .unwrap();
    let edited_override = apply_tx(source, &tx_override);
    assert_eq!(
        edited_override.matches("n + 1").count(),
        2,
        "{edited_override}"
    );
}

#[test]
fn stale_content_returned_when_overtakes_callee_becomes_true_after_offer() {
    let before = "// padding comment so after_prefix fits before f\nfun g(a: Int) {}\nfun n(): Int = 1\nfun f() { g(n()) }";
    let (mut db, file) = crate::common::single_kotlin(before);
    let actions = ExtractLocal.offer_range(db.db(), file, crate::common::last_range(before, "n()"));
    assert_eq!(actions.len(), 1);
    let action = actions[0].1.clone();

    // Change `g` from a function to a mutable lambda property while keeping
    // the exact offset of `n()` inside `fun f() { g(n()) }` identical.
    let after_prefix = "var g:(Int)->Unit={};fun n():Int{g={};return 1}\n";
    let before_offset = before.rfind("n()").unwrap();
    let f_call = "fun f() { g(n()) }";
    let f_n_rel = f_call.find("n()").unwrap();
    let target_f_start = before_offset - f_n_rel;
    assert!(
        after_prefix.len() <= target_f_start,
        "prefix too long: {} > {target_f_start}",
        after_prefix.len()
    );
    let pad = " ".repeat(target_f_start - after_prefix.len());
    let after = format!("{after_prefix}{pad}{f_call}");
    assert_eq!(after.rfind("n()").unwrap(), before_offset);

    db.set_file_text(file, &after);
    assert_eq!(
        compute_action(db.db(), file, &action),
        Err(TransactionError::StaleContent(file.file_id(db.db())))
    );
}

#[test]
fn stale_content_returned_when_expression_type_becomes_unresolvable_after_offer() {
    let before = "class A { int foo = 1; int f() { return foo; } }";
    let (mut db, file) = crate::common::single_java(before);
    let expr_start = before.rfind("foo").unwrap();
    let actions = ExtractLocal.offer_range(
        db.db(),
        file,
        TextRange::at((expr_start as u32).into(), TextSize::of("foo")),
    );
    assert_eq!(actions.len(), 1);
    let action = actions[0].1.clone();

    // Rename the field declaration from `foo` to `bar` (same length), keeping
    // `return foo;` at the exact same byte range and content hash, so
    // `expression_type` now resolves to `TypeKind::Error` -> `None`.
    let after = "class A { int bar = 1; int f() { return foo; } }";
    assert_eq!(after.rfind("foo").unwrap(), expr_start);
    db.set_file_text(file, after);
    assert_eq!(
        compute_action(db.db(), file, &action),
        Err(TransactionError::StaleContent(file.file_id(db.db())))
    );
}

#[test]
fn stale_content_returned_for_out_of_bounds_or_empty_anchored_range() {
    let source = "class A { int f() { return 12 + 30; } }";
    let (db, file) = crate::common::single_java(source);

    let out_of_bounds = CodeActionData::ExtractLocal {
        start: 900,
        end: 905,
        expression_hash: ContentHash::of("12 + "),
        replace_all_occurrences: false,
    };
    assert_eq!(
        compute_action(db.db(), file, &out_of_bounds),
        Err(TransactionError::StaleContent(file.file_id(db.db())))
    );

    let empty_anchor = CodeActionData::ExtractLocal {
        start: 27,
        end: 27,
        expression_hash: ContentHash::of(""),
        replace_all_occurrences: false,
    };
    assert_eq!(
        compute_action(db.db(), file, &empty_anchor),
        Err(TransactionError::StaleContent(file.file_id(db.db())))
    );
}

#[test]
fn declare_final_invalid_boolean_and_kotlin_option_error_messages_are_specific() {
    let (java_db, java_file) =
        crate::common::single_java("class A { int f() { return 12 + 30; } }");
    let java_actions = ExtractLocal.offer_range(
        java_db.db(),
        java_file,
        range("class A { int f() { return 12 + 30; } }", "12 + 30"),
    );
    let err = compute_action_with_options(
        java_db.db(),
        java_file,
        &java_actions[0].1,
        &[("declare_final".to_owned(), "yes".to_owned())],
    );
    assert!(matches!(
        err,
        Err(TransactionError::InvalidOption { ref key, ref reason })
            if key == "declare_final" && reason.contains("expected `true` or `false`")
    ));

    let (kt_db, kt_file) = crate::common::single_kotlin("fun f(): Int { return 12 + 30 }");
    let kt_actions = ExtractLocal.offer_range(
        kt_db.db(),
        kt_file,
        range("fun f(): Int { return 12 + 30 }", "12 + 30"),
    );
    let err = compute_action_with_options(
        kt_db.db(),
        kt_file,
        &kt_actions[0].1,
        &[("declare_final".to_owned(), "true".to_owned())],
    );
    assert!(matches!(
        err,
        Err(TransactionError::InvalidOption { ref key, ref reason })
            if key == "declare_final" && reason.contains("only supported for Java")
    ));
}
