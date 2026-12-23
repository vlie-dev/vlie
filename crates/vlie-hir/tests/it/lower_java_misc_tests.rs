// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::common::LoweringTestCase;

#[test]
fn source_map_round_trip_java() {
    let tc = LoweringTestCase::java("class Foo { int bar() { return 42; } }", "bar");
    let result = vlie_hir::function_body(&*tc.db, tc.func());

    for (id, ptr) in result.source_map.expr_map_back.iter() {
        if let Some(p) = ptr {
            let round_tripped_id = result.source_map.expr_map.get(p);
            assert_eq!(
                round_tripped_id,
                Some(&id),
                "CstPtr {:?} should round-trip to same ExprId",
                p
            );
        }
    }

    for (id, ptr) in result.source_map.stmt_map_back.iter() {
        if let Some(p) = ptr {
            let round_tripped_id = result.source_map.stmt_map.get(p);
            assert_eq!(
                round_tripped_id,
                Some(&id),
                "CstPtr {:?} should round-trip to same StmtId",
                p
            );
        }
    }

    for (id, ptr) in result.source_map.pat_map_back.iter() {
        if let Some(p) = ptr {
            let round_tripped_id = result.source_map.pat_map.get(p);
            assert_eq!(
                round_tripped_id,
                Some(&id),
                "CstPtr {:?} should round-trip to same PatId",
                p
            );
        }
    }
}

/// REQ-1003: the type a Java body writes keeps its type-use annotations, on
/// a local, a cast and an array creation's element, and the source map keeps
/// those before a sized dimension, which no type holds (JLS 9.7.4).
#[test]
fn a_java_body_keeps_its_type_use_annotations() {
    let tc = LoweringTestCase::java(
        "class Foo { void bar(Object o) {
            java.util.List<@A String> local = null;
            Object cast = (@A String) o;
            Object made = new @A String @B [3] @C [];
        } }",
        "bar",
    );
    let result = vlie_hir::function_body(&*tc.db, tc.func());
    let annotations = |ty: &vlie_def::TypeRef| match ty {
        vlie_def::TypeRef::Annotated { annotations, .. } => annotations
            .iter()
            .map(|a| a.name.as_str().to_string())
            .collect(),
        _ => Vec::new(),
    };

    let argument = result.body.stmts.iter().find_map(|(_, stmt)| match stmt {
        vlie_hir::Stmt::Let {
            type_ref: Some(vlie_def::TypeRef::Named { type_args, .. }),
            ..
        } => type_args.first(),
        _ => None,
    });
    assert_eq!(annotations(argument.unwrap()), ["A"]);

    let mut cast = None;
    let mut made = None;
    for (id, expr) in result.body.exprs.iter() {
        match expr {
            vlie_hir::Expr::Cast { target_type, .. } => cast = Some(target_type),
            vlie_hir::Expr::ArrayNew { element_type, .. } => made = Some((id, element_type)),
            _ => {}
        }
    }
    assert_eq!(annotations(cast.unwrap()), ["A"]);
    let (creation, element) = made.unwrap();
    assert_eq!(annotations(element), ["C"]);
    let vlie_def::TypeRef::Array { element: inner, .. } = element.unannotated() else {
        panic!("the unsized dimension belongs to the element type");
    };
    assert_eq!(annotations(inner), ["A"]);
    let sized: Vec<Vec<String>> = result.source_map.dimension_annotations[&creation]
        .iter()
        .map(|dimension| dimension.iter().map(|a| a.name.to_string()).collect())
        .collect();
    assert_eq!(sized, [["B"]]);
}
