// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_queries::{Expr, ExprId, FunctionLoc, LiteralKind};
use vlie_name_resolution::constant::{
    STRING_CONCAT_PART_STEPS, STRING_CONCAT_UNITS_COPIED, kotlin_constant_value_in,
};
use vlie_name_resolution::file_import_map;
use vlie_test_mocks::TestDb;
use vlie_type_model::constant::{Constant, MAX_KEPT_UNITS};

/// The built-in types a declared type or a call names, which the test
/// database has no library for.
const BUILTINS: &str = "package kotlin\nclass Int\nclass Long\nclass Byte\nclass Short\nclass Char\nclass Boolean\nclass Double\nclass Float\nclass String\nclass UByte\nclass UShort\nclass UInt\nclass ULong\n";

#[test]
fn kotlin_string_concat_folds_many_parts_linearly() {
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
    let mut bwsm = (*vlie_hir_queries::function_body(db, func)).clone();
    let lit = bwsm.body.body_expr.unwrap();
    let part_expr = match &bwsm.body.exprs[lit] {
        Expr::StringConcat(parts) => bwsm.body.exprs[parts[0]].clone(),
        other => other.clone(),
    };
    let parts: Box<[ExprId<'_>]> = (0..5_000)
        .map(|_| bwsm.body.exprs.alloc(part_expr.clone()))
        .collect();
    let root = bwsm.body.exprs.alloc(Expr::StringConcat(parts));
    let fim = file_import_map(db, sf);
    STRING_CONCAT_PART_STEPS.with(|steps| steps.set(0));
    STRING_CONCAT_UNITS_COPIED.with(|copied| copied.set(0));
    assert_eq!(
        kotlin_constant_value_in(db, func, &bwsm, &fim, root),
        Some(Constant::String("a".repeat(5_000).into()))
    );
    assert_eq!(STRING_CONCAT_PART_STEPS.with(|steps| steps.get()), 5_000);
    assert_eq!(
        STRING_CONCAT_UNITS_COPIED.with(|copied| copied.get()),
        5_000
    );
}

/// Parts that are kept can make a value that isn't. The buffer stops
/// growing there, and the parts after it still count.
#[test]
fn kotlin_string_concat_past_the_kept_length_copies_no_more_units() {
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
    let mut bwsm = (*vlie_hir_queries::function_body(db, func)).clone();
    let half = "ab".repeat(MAX_KEPT_UNITS / 4);
    let parts: Box<[ExprId<'_>]> = [half.as_str(), half.as_str(), "c", "d"]
        .map(|text| {
            let kind = LiteralKind::String(text.into());
            bwsm.body
                .exprs
                .alloc(Expr::Literal(vlie_hir_queries::Literal { kind }))
        })
        .into();
    let root = bwsm.body.exprs.alloc(Expr::StringConcat(parts));
    let fim = file_import_map(db, sf);
    STRING_CONCAT_UNITS_COPIED.with(|copied| copied.set(0));
    let value = kotlin_constant_value_in(db, func, &bwsm, &fim, root);
    assert_eq!(
        value,
        Some(Constant::String(format!("{half}{half}cd").into()))
    );
    assert_eq!(
        STRING_CONCAT_UNITS_COPIED.with(|copied| copied.get()),
        MAX_KEPT_UNITS
    );
}
