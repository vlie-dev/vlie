// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn nullable_receiver_selects_applicable_nullable_extension_over_member_and_rejects_wrong_arity() {
    let (mut test_db, file) = TestDb::single_kotlin(
        "class Box {\n\
                 fun value(): Int = 1\n\
                 fun count(): Int = 2\n\
             }\n\
             fun Box?.value(): String = \"ext\"\n\
             fun Box?.count(x: Int): String = \"ext\"\n\
             fun ok(b: Box?) = b.value()\n\
             fun bad(b: Box?) = b.count()\n",
    );
    test_db.seal_workspace();
    let db = test_db.db();
    let file_id = file.file_id(db);
    let view = vlie_declaration_index::ClassViewKey::of_file(db, file_id);
    let printer = TypePrinter::new(db);

    // `ok` is top-level item 3 (`Box`=0, `Box?.value`=1, `Box?.count`=2, `ok`=3, `bad`=4).
    let ok_loc = FunctionLoc::of_member(
        db,
        file_id,
        vlie_declaration_types::ItemLoc::top_level(3),
        0,
    );
    let ok_result = inference(db, ok_loc);
    assert!(
        !ok_result
            .diagnostics
            .iter()
            .any(|d| d.kind == vlie_diagnostics::DiagnosticKind::KUnsafeCall),
        "applicable nullable extension must suppress K12004, got: {:?}",
        ok_result.diagnostics
    );
    let ok_body = vlie_hir_queries::function_body(db, ok_loc);
    let ok_call = ok_body
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| matches!(e, vlie_hir_queries::Expr::Call { .. }).then_some(id))
        .expect("call in ok");
    let ok_ty = ok_result
        .expr_types
        .get(ok_call)
        .expect("inferred call type in ok");
    assert_eq!(
        printer.display_type(ok_ty),
        "String",
        "nullable receiver must select `Box?.value(): String` over member `Box.value(): Int`"
    );
    let ok_def = ok_result
        .call_resolutions
        .get(ok_call)
        .expect("resolved call in ok");
    let DefKind::Function(ok_member) = ok_def.kind else {
        panic!("expected extension function `Box?.value`");
    };
    assert!(
        vlie_declaration_index::type_decl_in(db, view, ok_member.owner).is_kotlin_file_facade(db),
        "expected top-level extension `Box?.value`, got member of {:?}",
        ok_member.owner.fqn(db)
    );

    let bad_loc = FunctionLoc::of_member(
        db,
        file_id,
        vlie_declaration_types::ItemLoc::top_level(4),
        0,
    );
    let bad_result = inference(db, bad_loc);
    assert!(
        bad_result
            .diagnostics
            .iter()
            .any(|d| d.kind == vlie_diagnostics::DiagnosticKind::KUnsafeCall),
        "wrong-arity nullable extension must not suppress K12004, got: {:?}",
        bad_result.diagnostics
    );
    let bad_body = vlie_hir_queries::function_body(db, bad_loc);
    let bad_call = bad_body
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| matches!(e, vlie_hir_queries::Expr::Call { .. }).then_some(id))
        .expect("call in bad");
    let bad_ty = bad_result
        .expr_types
        .get(bad_call)
        .expect("inferred call type in bad");
    assert_eq!(
        printer.display_type(bad_ty),
        "Int",
        "unsafe member recovery should preserve `Box.count(): Int`"
    );
}

#[test]
fn java_enum_entries_records_synthetic_field_resolution() {
    let mut db = TestDb::new();
    db.add_java("package p;\npublic enum Color { RED, BLUE; }\n");
    db.add_kotlin("package kotlin.enums\ninterface EnumEntries<E : Enum<E>>\n");
    let (kt, _) = db.add_kotlin("import p.Color\nfun f() = Color.entries\n");
    db.seal_workspace();
    let db = db.db();
    let color = vlie_declaration_index::resolve_type_id(db, "p", "Color").expect("Color");
    let func = func_loc(db, kt);
    let result = inference(db, func);
    let resolved = result
        .field_resolutions
        .iter()
        .any(|(_, def)| match def.kind {
            DefKind::Property(m) => {
                m.owner == color && m.index == vlie_declaration_types::SYNTHETIC_ENUM_ENTRIES_INDEX
            }
            _ => false,
        });
    assert!(
        resolved,
        "Color.entries must record synthetic field resolution identity"
    );
}

#[test]
fn kotlin_script_reports_implicit_recursion_and_nothing_diagnostics() {
    let mut db = TestDb::new();
    let (file, _) = db.add_file_lang(
        "fun loop() = loop()\nfun fail() = throw Exception()\n",
        vlie_core::Language::KotlinScript,
    );
    let diags = type_diagnostics(db.db(), file);
    let kinds: Vec<_> = diags.iter().map(|d| d.kind).collect();
    assert!(
        kinds.contains(&vlie_diagnostics::DiagnosticKind::KRecursionInImplicitTypes),
        "expected K10001 in .kts script, got {kinds:?}"
    );
    assert!(
        kinds.contains(&vlie_diagnostics::DiagnosticKind::KImplicitNothingType),
        "expected K10002 in .kts script, got {kinds:?}"
    );
}

#[test]
fn inner_class_type_parameter_misuse_reports_outer_type_param() {
    let (db, file) = TestDb::single_kotlin(
        "class Outer<T> {\n    inner class Inner {\n        fun m() = T\n    }\n}\n",
    );
    let diags = type_diagnostics(db.db(), file);
    assert!(
        diags
            .iter()
            .any(|d| d.kind == vlie_diagnostics::DiagnosticKind::KTypeParameterNotAValue),
        "expected K09016 for outer type parameter T inside inner class: {diags:?}"
    );
}
