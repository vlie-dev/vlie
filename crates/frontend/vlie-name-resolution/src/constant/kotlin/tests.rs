// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;
use vlie_salsa::TestDb;

/// The built-in types a declared type or a call names, which the test
/// database has no library for.
const BUILTINS: &str = "package kotlin\nclass Int\nclass Long\nclass Byte\nclass Short\nclass Char\nclass Boolean\nclass Double\nclass Float\nclass String\nclass UByte\nclass UShort\nclass UInt\nclass ULong\n";

fn constant_with(
    source: &str,
    extra_java: Option<&str>,
    class: Option<&str>,
    name: &str,
    versions: TargetVersions,
) -> Option<Constant> {
    let mut db = TestDb::new();
    db.add_kotlin(BUILTINS);
    if let Some(java) = extra_java {
        db.add_java(java);
    }
    let (file, _) = db.add_kotlin(source);
    let lv = LanguageVersions::new(db.db(), BTreeMap::new(), versions);
    db.db_mut().set_language_versions(lv);
    db.seal_workspace();
    let db = db.db();
    match class {
        Some(class) => {
            let mut path = class.split('.');
            let mut owner = vlie_declaration_index::resolve_type_id(db, "", path.next()?)?;
            for nested in path {
                owner = vlie_declaration_index::declared_nested_type_id(db, owner, nested)?;
            }
            let index = vlie_declaration_index::type_decl(db, owner)
                .members(db)
                .iter()
                .find(|m| m.name.as_str() == name)?
                .member_index;
            super::super::field_constant(db, file.file_id(db), owner, index)
        }
        None => {
            let owner = vlie_declaration_index::source_facade(db, file)?;
            let index = item_tree(db, file)
                .items
                .iter()
                .position(|item| matches!(item, Item::Property(p) if p.name.as_str() == name))?;
            super::super::field_constant(db, file.file_id(db), owner, index as u32)
        }
    }
}

/// The value of the `const val` `name` of the Kotlin file `source`, a
/// member of `class` or a top-level one.
fn constant(source: &str, class: Option<&str>, name: &str) -> Option<Constant> {
    constant_with(source, None, class, name, TargetVersions::default())
}

fn top_level(declaration: &str) -> Option<Constant> {
    constant(&format!("const val X{declaration}\n"), None, "X")
}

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
        value_in(db, func, &bwsm, &fim, root),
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
    let value = value_in(db, func, &bwsm, &fim, root);
    assert_eq!(
        value,
        Some(Constant::String(format!("{half}{half}cd").into()))
    );
    assert_eq!(
        STRING_CONCAT_UNITS_COPIED.with(|copied| copied.get()),
        MAX_KEPT_UNITS
    );
}
