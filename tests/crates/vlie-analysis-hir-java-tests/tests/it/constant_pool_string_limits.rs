// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_mocks::TestDb;

use std::cell::RefCell;

use rustc_hash::FxHashMap;
use vlie_analysis_hir_java::java::string_limits::{BodyStrings, Entry};
use vlie_hir_queries::{BinaryOp, Expr};
use vlie_type_model::constant::ConstantString;

/// A chain of additions is flattened once from its outermost one, not
/// again from each addition inside it.
#[test]
fn a_chain_of_additions_reads_each_operand_once() {
    const ADDITIONS: usize = 100;
    for first in ["i", "\"\""] {
        let chain = " + i".repeat(ADDITIONS);
        let source = format!("class T {{ Object f(int i) {{ return {first}{chain}; }} }}");
        let (mut db, file) = TestDb::single_java(&source);
        db.seal_workspace();
        let db = db.db();
        let mut additions = 0;
        let mut leaves = 0;
        for func in vlie_hir_queries::file_functions(db, file) {
            let bwsm = vlie_hir_queries::function_body(db, func);
            let constants = vlie_name_resolution::constant::body_constants(db, func);
            let reads = RefCell::new(FxHashMap::default());
            let strings = BodyStrings::new(
                db,
                func,
                &bwsm.body,
                |expr| {
                    *reads.borrow_mut().entry(expr).or_insert(0_usize) += 1;
                    constants.get(expr)
                },
                true,
            );
            assert!(strings.collect().is_empty(), "{first}");
            let reads = reads.into_inner();
            for (expr, node) in bwsm.body.exprs.iter() {
                match node {
                    Expr::BinaryOp {
                        op: BinaryOp::Add, ..
                    } => {
                        additions += 1;
                        assert_eq!(reads.get(&expr), Some(&1), "{first}, {expr:?}");
                    }
                    Expr::Literal(_) | Expr::Path(_) | Expr::LocalRef(_) => {
                        leaves += 1;
                        let expected = if constants.get(expr).is_some() { 3 } else { 4 };
                        assert_eq!(reads.get(&expr), Some(&expected), "{first}, {expr:?}");
                    }
                    _ => {}
                }
            }
        }
        assert_eq!(additions, ADDITIONS);
        assert_eq!(leaves, ADDITIONS + 1);
    }
}

/// A chain of constants that each double the one before reaches a length
/// no `usize` holds, which stays the largest one.
#[test]
fn a_string_of_saturated_length_overflows_its_recipe() {
    let longest = (0..80).fold(ConstantString::from("ab"), |text, _| text.concat(&text));
    assert_eq!(longest.utf16_len(), usize::MAX);
    let recipe = |constants: &[&ConstantString], others| Entry::Recipe {
        constants: constants.iter().copied().cloned().collect(),
        others,
    };
    let short = ConstantString::from("ab");
    assert!(recipe(&[&longest], 1).overflows());
    assert!(recipe(&[&short, &longest, &longest], 2).overflows());
    assert!(!recipe(&[&short], 1).overflows());
    assert!(Entry::Value(longest.clone()).is_rejected_by_gen());
    assert!(Entry::Argument(longest).overflows());
}

#[test]
fn class_file_limits_distinguish_utf16_units_and_modified_utf8_bytes() {
    for (unit, count, gen_rejected, overflow) in [
        ("x", 65_534, false, false),
        ("x", 65_535, true, false),
        ("x", 65_536, true, true),
        ("\0", 32_767, false, false),
        ("\0", 32_768, false, true),
        ("界", 21_845, false, false),
        ("界", 21_846, false, true),
        ("😀", 10_922, false, false),
        ("😀", 10_923, false, true),
    ] {
        let text = unit.repeat(count);
        let value = ConstantString::from(text.as_str());
        assert_eq!(
            Entry::Value(value.clone()).is_rejected_by_gen(),
            gen_rejected,
            "{unit:?} * {count}"
        );
        assert_eq!(
            Entry::Value(value.clone()).overflows(),
            overflow,
            "{unit:?} * {count}"
        );
        assert!(!Entry::Argument(value.clone()).is_rejected_by_gen());
        assert_eq!(Entry::Argument(value).overflows(), overflow);
    }
}

#[test]
fn recipe_length_counts_nonconstant_operands_and_multiple_constants() {
    let first = ConstantString::from("a".repeat(32_767).as_str());
    let second = ConstantString::from("b".repeat(32_767).as_str());
    for (others, overflow) in [(0, false), (1, false), (2, true)] {
        let entry = Entry::Recipe {
            constants: vec![first.clone(), second.clone()],
            others,
        };
        assert_eq!(entry.overflows(), overflow);
        assert!(!entry.is_rejected_by_gen());
    }
}

#[test]
fn constant_pool_check_reports_one_bad_value_per_class_in_generation_order() {
    use crate::checks::{STRING, file_check, fixture};
    use vlie_diagnostics::DiagnosticKind as K;

    let short = "x".repeat(65_534);
    let long = "a".repeat(65_535);
    let later = "b".repeat(65_536);
    let source = format!(
        "class C {{ String fine = \"{short}\"; String a() {{ return \"{long}\"; }} String b() {{ return \"{later}\"; }} }}"
    );
    let (db, file) = fixture(&source, &[STRING]);
    let found = file_check(&db, file, "StringConstantLimitsCheck");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].kind, K::ConstantStringTooLong);
    // The raw literal source-map range starts with the space after return.
    let at = usize::from(found[0].range.start());
    assert_eq!(at, source.find(&long).unwrap() - 2);
    assert_eq!(
        &source[at..usize::from(found[0].range.end())],
        format!(" \"{long}\"")
    );
}

#[test]
fn nonconstant_concatenation_loads_values_before_java_nine_and_recipes_afterward() {
    use crate::checks::{STRING, file_check, fixture, versions};
    use vlie_diagnostics::DiagnosticKind as K;

    let long = "a".repeat(65_535);
    let source = format!("class C {{ String f(int n) {{ return \"{long}\" + n; }} }}");
    let (mut db, file) = fixture(&source, &[STRING]);
    versions(&mut db, 8, 27, false);
    let found = file_check(&db, file, "StringConstantLimitsCheck");
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [K::ConstantStringTooLong]
    );
    versions(&mut db, 9, 27, false);
    let found = file_check(&db, file, "StringConstantLimitsCheck");
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [K::ConstantStringEncodingTooLong]
    );
}

#[test]
fn constant_pool_recipe_splits_at_two_hundred_nonconstant_operands() {
    let first = "a".repeat(40_000);
    let last = "b".repeat(40_000);
    let middle = " + n".repeat(199);
    let source =
        format!("class C {{ String f(int n) {{ return \"{first}\"{middle} + \"{last}\"; }} }}");
    let (db, file) = crate::checks::fixture(&source, &[crate::checks::STRING]);
    let db = db.db();
    let func = vlie_hir_queries::file_functions(db, file)
        .into_iter()
        .next()
        .unwrap();
    let body = vlie_hir_queries::function_body(db, func);
    let constants = vlie_name_resolution::constant::body_constants(db, func);
    let entries =
        BodyStrings::new(db, func, &body.body, |expr| constants.get(expr), true).collect();
    assert_eq!(entries.len(), 2);
    for (index, (_, entry)) in entries.iter().enumerate() {
        let Entry::Recipe { constants, others } = entry else {
            panic!("expected a recipe")
        };
        assert_eq!(constants.len(), 1);
        assert_eq!(constants[0].utf16_len(), 40_000);
        assert_eq!(*others, if index == 0 { 199 } else { 0 });
        assert!(!entry.overflows());
    }
}

#[test]
fn a_recipe_tag_in_a_folded_string_creates_a_bootstrap_argument() {
    let wide = "x".repeat(65_534);
    let source = format!("class C {{ String f(int n) {{ return \"{wide}\\1\" + n; }} }}");
    let (db, file) = crate::checks::fixture(&source, &[crate::checks::STRING]);
    let db = db.db();
    let func = vlie_hir_queries::file_functions(db, file)
        .into_iter()
        .next()
        .unwrap();
    let body = vlie_hir_queries::function_body(db, func);
    let constants = vlie_name_resolution::constant::body_constants(db, func);
    let entries =
        BodyStrings::new(db, func, &body.body, |expr| constants.get(expr), true).collect();
    assert_eq!(entries.len(), 2);
    let Entry::Argument(arg) = &entries[0].1 else {
        panic!("recipe tag must produce an argument")
    };
    assert_eq!(arg.utf16_len(), 65_535);
    assert!(!entries[0].1.is_rejected_by_gen());
    assert!(!entries[0].1.overflows());
    let Entry::Recipe { constants, others } = &entries[1].1 else {
        panic!("missing recipe")
    };
    assert!(constants.is_empty());
    assert_eq!(*others, 2);
    assert!(!entries[1].1.overflows());
}

#[test]
fn unreachable_constant_string_loads_do_not_produce_constant_pool_errors() {
    use crate::checks::{STRING, file_check, fixture};

    let long = "a".repeat(65_535);
    let source = format!(
        "class C {{ String f() {{ if (false) return \"{long}\"; return \"short\"; }} String g() {{ return true ? \"short\" : \"{long}\"; }} }}"
    );
    let (db, file) = fixture(&source, &[STRING]);
    assert!(file_check(&db, file, "StringConstantLimitsCheck").is_empty());
}

#[test]
fn writer_stops_after_first_encoding_error_but_generation_checks_later_classes() {
    use crate::checks::{STRING, file_check, fixture};
    use vlie_diagnostics::DiagnosticKind as K;

    let wide = "界".repeat(21_846);
    let long = "x".repeat(65_535);
    let source = format!(
        "class A {{ String f() {{ return \"{wide}\"; }} }} class B {{ String f() {{ return \"{wide}\"; }} }} class C {{ String f() {{ return \"{long}\"; }} }}"
    );
    let (db, file) = fixture(&source, &[STRING]);
    let found = file_check(&db, file, "StringConstantLimitsCheck");
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [K::ConstantStringEncodingTooLong, K::ConstantStringTooLong]
    );
    assert!(usize::from(found[0].range.start()) < source.find("class B").unwrap());
    assert!(usize::from(found[1].range.start()) > source.find("class C").unwrap());
}

#[test]
fn constant_pool_limit_checks_folded_concatenation_of_short_literals() {
    use crate::checks::{STRING, file_check, fixture};
    use vlie_diagnostics::DiagnosticKind as K;
    let first = "a".repeat(32_767);
    let second = "b".repeat(32_768);
    let source = format!("class C {{ String value = \"{first}\" + \"{second}\"; }}");
    let (db, file) = fixture(&source, &[STRING]);
    let found = file_check(&db, file, "StringConstantLimitsCheck");
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [K::ConstantStringTooLong]
    );
    let selected = &source[found[0].range];
    assert!(selected.contains(&first) && selected.contains(&second));
}

#[test]
fn two_byte_modified_utf8_and_overflowing_bootstrap_argument_report_at_boundary() {
    use crate::checks::{STRING, file_check, fixture};
    use vlie_diagnostics::DiagnosticKind as K;

    for (count, overflow) in [(32_767, false), (32_768, true)] {
        let two_byte = "\u{0080}".repeat(count);
        let value = ConstantString::from(two_byte.as_str());
        assert!(!Entry::Value(value.clone()).is_rejected_by_gen());
        assert_eq!(Entry::Value(value).overflows(), overflow, "count={count}");
    }

    // A nonconstant concatenation whose tagged constant operand exceeds 65,535
    // modified UTF-8 bytes emits `Entry::Argument`, hitting `PoolWriter` overflow.
    let wide = "界".repeat(21_846);
    let source = format!("class C {{ String f(int n) {{ return \"{wide}\\1\" + n; }} }}");
    let (db, file) = fixture(&source, &[STRING]);
    let found = file_check(&db, file, "StringConstantLimitsCheck");
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [K::ConstantStringEncodingTooLong]
    );
    assert!(!found[0].args[0].is_empty());
}

#[test]
fn switch_string_labels_use_constant_values_for_legacy_switches_and_bootstrap_arguments_for_pattern_switches()
 {
    use crate::checks::{OBJECT, STRING, file_check, fixture};
    use vlie_diagnostics::DiagnosticKind as K;

    let long_ascii = "a".repeat(65_535);
    let legacy = format!(
        "class C {{ int f(String s) {{ return switch (s) {{ case \"ok\", \"{long_ascii}\" -> 1; default -> 0; }}; }} }}"
    );
    let (db, file) = fixture(&legacy, &[OBJECT, STRING]);
    let found = file_check(&db, file, "StringConstantLimitsCheck");
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [K::ConstantStringTooLong]
    );

    // Adding `case null` or a type pattern turns the switch into a pattern
    // switch (`TransPatterns.handleSwitch`), storing string labels as bootstrap
    // arguments (`Entry::Argument`) that `Gen` does not reject at 65,535 ASCII bytes.
    for pattern_arm in ["case null -> 2;", "case String x -> 2;"] {
        let pattern_sw = format!(
            "class C {{ int f(String s) {{ return switch (s) {{ case \"{long_ascii}\" -> 1; {pattern_arm} default -> 0; }}; }} }}"
        );
        let (db, file) = fixture(&pattern_sw, &[OBJECT, STRING]);
        assert!(
            file_check(&db, file, "StringConstantLimitsCheck").is_empty(),
            "{pattern_arm}"
        );
    }

    let overflow_ascii = "a".repeat(65_536);
    let pattern_overflow = format!(
        "class C {{ int f(String s) {{ return switch (s) {{ case \"{overflow_ascii}\" -> 1; case null -> 2; default -> 0; }}; }} }}"
    );
    let (db, file) = fixture(&pattern_overflow, &[OBJECT, STRING]);
    let found = file_check(&db, file, "StringConstantLimitsCheck");
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [K::ConstantStringEncodingTooLong]
    );
}

#[test]
fn compound_concatenation_and_numeric_subexpressions_count_exact_recipe_placeholders() {
    use crate::checks::{STRING, file_check, fixture};
    use vlie_diagnostics::DiagnosticKind as K;

    let pad = "a".repeat(65_534);
    // `(i + j)` has type `int`, so it occupies 1 recipe placeholder (`65_534 + 1 <= 65_535`).
    let fits = format!("class C {{ String f(int i, int j) {{ return \"{pad}\" + (i + j); }} }}");
    let (db, file) = fixture(&fits, &[STRING]);
    assert!(file_check(&db, file, "StringConstantLimitsCheck").is_empty());

    // `s += ...` with two `String` operands occupies 2 placeholders (`65_534 + 2 > 65_535`).
    let compound = format!("class C {{ void f(String s, int n) {{ s += \"{pad}\" + n; }} }}");
    let (db, file) = fixture(&compound, &[STRING]);
    let found = file_check(&db, file, "StringConstantLimitsCheck");
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [K::ConstantStringEncodingTooLong]
    );
}

#[test]
fn generation_order_ranks_static_constants_before_methods_before_static_initializers_across_class_kinds()
 {
    use crate::checks::{OBJECT, STRING, file_check, fixture, slices};
    use vlie_diagnostics::DiagnosticKind as K;

    let long_a = "a".repeat(65_535);
    let long_b = "b".repeat(65_535);
    let long_c = "c".repeat(65_535);
    let wide = "界".repeat(21_846);
    let source = format!(
        "class Ranked {{ static {{ String s = \"{long_a}\"; }} String m() {{ return \"{long_b}\"; }} static final String FIRST = (\"{long_c}\"); }} \
         interface Api {{ String CONST = \"{long_a}\"; }} \
         enum Kind {{ ITEM {{ String f() {{ return \"{wide}\"; }} }}; }} \
         class AnonHost {{ Object o = new Object() {{ String f() {{ return \"{long_a}\"; }} }}; }}"
    );
    let (db, file) = fixture(&source, &[OBJECT, STRING]);
    let found = file_check(&db, file, "StringConstantLimitsCheck");
    // Once `Ranked` fails in `Gen`, `PoolWriter` is skipped for `Kind`, while `Gen` still checks `Api` and `AnonHost`.
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [
            K::ConstantStringTooLong,
            K::ConstantStringTooLong,
            K::ConstantStringTooLong,
        ],
        "{found:?}"
    );
    let texts = slices(&source, &found);
    assert!(texts[0].trim_start().starts_with("(\""), "{:?}", texts[0]);
    assert!(texts[0].contains(&long_c));

    // When no class fails in `Gen`, `PoolWriter` reports the first class whose UTF-8 pool entry overflows.
    let utf8_only = format!(
        "enum Kind {{ ITEM {{ String f() {{ return \"{wide}\"; }} }}; }} \
         class SecondOverflow {{ String g() {{ return \"{wide}\"; }} }}"
    );
    let (db2, file2) = fixture(&utf8_only, &[OBJECT, STRING]);
    let found2 = file_check(&db2, file2, "StringConstantLimitsCheck");
    assert_eq!(
        found2.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [K::ConstantStringEncodingTooLong],
        "{found2:?}"
    );
    assert!(slices(&utf8_only, &found2)[0].trim().starts_with("ITEM"));
}
