// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_queries::{Expr, ExprId, FunctionLoc, LiteralKind};
use vlie_name_resolution::constant::kotlin_constant_value_in;
use vlie_name_resolution::file_import_map;
use vlie_salsa::TestDb;
#[cfg(feature = "nightly-allocations")]
use vlie_test_support::allocations::allocated_by;
use vlie_type_model::constant::{Constant, MAX_KEPT_UNITS};

/// The built-in types a declared type or a call names, which the test
/// database has no library for.
const BUILTINS: &str = "package kotlin\nclass Int\nclass Long\nclass Byte\nclass Short\nclass Char\nclass Boolean\nclass Double\nclass Float\nclass String\nclass UByte\nclass UShort\nclass UInt\nclass ULong\n";

#[test]
fn kotlin_string_concat_folds_many_parts() {
    check_concat_parts(false);
}

#[test]
#[cfg(feature = "nightly-allocations")]
fn nightly_kotlin_string_concat_folds_many_parts_linearly() {
    check_concat_parts(true);
}

fn evaluate(measure: bool, fold: impl FnOnce() -> Option<Constant>) -> (Option<Constant>, u64) {
    #[cfg(feature = "nightly-allocations")]
    if measure {
        return allocated_by(fold);
    }
    let _ = measure;
    (fold(), 0)
}

fn check_concat_parts(measure: bool) {
    let mut db = TestDb::new();
    db.add_kotlin(BUILTINS);
    let (sf, _) = db.add_kotlin("const val X = \"a\"\n");
    db.seal_workspace();
    let db = db.db();
    let func = FunctionLoc::of_member(
        db,
        sf.file_id(db),
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );
    let body = vlie_hir_queries::function_body(db, func);
    let fim = file_import_map(db, sf);
    // Ten times as many parts cost about ten times the memory. A buffer
    // copied for each part would take a hundred times as much.
    let mut costs = Vec::new();
    for count in [500, 5_000] {
        let mut bwsm = (*body).clone();
        let lit = bwsm.body.body_expr.unwrap();
        let part_expr = match &bwsm.body.exprs[lit] {
            Expr::StringConcat(parts) => bwsm.body.exprs[parts[0]].clone(),
            other => other.clone(),
        };
        let parts: Box<[ExprId<'_>]> = (0..count)
            .map(|_| bwsm.body.exprs.alloc(part_expr.clone()))
            .collect();
        let root = bwsm.body.exprs.alloc(Expr::StringConcat(parts));
        let (value, bytes) = evaluate(measure, || {
            kotlin_constant_value_in(db, func, &bwsm, &fim, root)
        });
        assert_eq!(value, Some(Constant::String("a".repeat(count).into())));
        costs.push(bytes);
    }
    if measure {
        assert!(costs[1] <= 20 * costs[0], "500 and 5,000 parts: {costs:?}");
    }
}

/// Parts that are kept can make a value that isn't. The buffer stops
/// growing there, and the parts after it still count.
#[test]
fn kotlin_string_concat_counts_all_parts_past_the_kept_length() {
    check_concat_past_limit(false);
}

#[test]
#[cfg(feature = "nightly-allocations")]
fn nightly_kotlin_string_concat_past_the_kept_length_buffers_no_more_units() {
    check_concat_past_limit(true);
}

fn check_concat_past_limit(measure: bool) {
    let mut db = TestDb::new();
    db.add_kotlin(BUILTINS);
    let (sf, _) = db.add_kotlin("const val X = \"a\"\n");
    db.seal_workspace();
    let db = db.db();
    let func = FunctionLoc::of_member(
        db,
        sf.file_id(db),
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );
    let body = vlie_hir_queries::function_body(db, func);
    let fim = file_import_map(db, sf);
    let half = "ab".repeat(MAX_KEPT_UNITS / 4);
    let cost = |tail: usize| {
        let mut bwsm = (*body).clone();
        let parts: Box<[ExprId<'_>]> = [half.as_str(), half.as_str()]
            .into_iter()
            .chain(std::iter::repeat_n("c", tail))
            .map(|text| {
                let kind = LiteralKind::String(text.into());
                bwsm.body
                    .exprs
                    .alloc(Expr::Literal(vlie_hir_queries::Literal { kind }))
            })
            .collect();
        let root = bwsm.body.exprs.alloc(Expr::StringConcat(parts));
        let (value, bytes) = evaluate(measure, || {
            kotlin_constant_value_in(db, func, &bwsm, &fim, root)
        });
        let expected = format!("{half}{half}{}", "c".repeat(tail));
        assert_eq!(value, Some(Constant::String(expected.into())), "{tail}");
        bytes
    };
    let (one, many) = (cost(1), cost(101));
    let _ = (one, many);
    #[cfg(feature = "nightly-allocations")]
    if measure {
        let (_, control) =
            allocated_by(|| std::hint::black_box(Vec::<u8>::with_capacity(MAX_KEPT_UNITS)));
        assert!(
            many.saturating_sub(one) < control,
            "one part past the kept length: {one} bytes, 101 parts: {many} bytes"
        );
    }
}
