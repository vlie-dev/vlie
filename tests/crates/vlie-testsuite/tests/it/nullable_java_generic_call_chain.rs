// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The nullable Java generic call-chain fixtures also pin the inferred
//! extension-call resolution, independently of the diagnostics they report.

use vlie_core::Language;
use vlie_gold::{GoldWriter, infer::format_type};
use vlie_hir_queries::Expr;

fn assert_or_empty_resolves(writer: &GoldWriter, function: &str) {
    let db = writer.test_db().db();
    let file = writer.primary_file();
    let tree = vlie_item_tree::queries::item_tree(db, file);
    let func = vlie_hir_queries::file_functions(db, file)
        .into_iter()
        .find(|func| {
            func.function_item(db, tree)
                .is_some_and(|item| item.name.as_str() == function)
        })
        .expect("fixture function");
    let body = vlie_hir_queries::function_body(db, func);
    let result = vlie_inference_bodies::inference(db, func);
    let (call, receiver) = body
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::Call {
                receiver: Some(receiver),
                method_name,
                ..
            } if method_name.as_str() == "orEmpty" => Some((id, *receiver)),
            _ => None,
        })
        .expect("fixture orEmpty call");
    let receiver_type = result.expr_types.get(receiver).expect("receiver type");
    assert!(
        result.call_resolutions.get(call).is_some(),
        "{function}: orEmpty did not resolve on {}",
        format_type(receiver_type, db),
    );
}

#[test]
fn direct_call_chain_resolves_nullable_map_extension() {
    let source = include_str!(
        "../../../../diagnostics/kotlin/06-resolution/UnresolvedReference_nullable_java_generic_call_chain_direct.kt"
    );
    let writer = GoldWriter::new(
        source,
        "UnresolvedReference_nullable_java_generic_call_chain_direct.kt",
        Language::Kotlin,
    );
    assert_or_empty_resolves(&writer, "typed");
    assert_or_empty_resolves(&writer, "readMap");
}

#[test]
fn try_finally_call_chain_resolves_nullable_map_extension() {
    let source = include_str!(
        "../../../../diagnostics/kotlin/06-resolution/UnresolvedReference_nullable_java_generic_call_chain_finally.kt"
    );
    let writer = GoldWriter::new(
        source,
        "UnresolvedReference_nullable_java_generic_call_chain_finally.kt",
        Language::Kotlin,
    );
    assert_or_empty_resolves(&writer, "readMap");
}

#[test]
fn explicit_nullable_witness_survives_future_get() {
    let source = include_str!(
        "../../../../diagnostics/kotlin/06-resolution/UnresolvedReference_nullable_java_generic_call_chain_direct.kt"
    );
    let writer = GoldWriter::new(
        source,
        "UnresolvedReference_nullable_java_generic_call_chain_direct.kt",
        Language::Kotlin,
    );
    let db = writer.test_db().db();
    let file = writer.primary_file();
    let tree = vlie_item_tree::queries::item_tree(db, file);
    let func = vlie_hir_queries::file_functions(db, file)
        .into_iter()
        .find(|func| {
            func.function_item(db, tree)
                .is_some_and(|item| item.name.as_str() == "readMap")
        })
        .expect("fixture function");
    let body = vlie_hir_queries::function_body(db, func);
    let result = vlie_inference_bodies::inference(db, func);
    let call_type = |name| {
        let call = body
            .body
            .exprs
            .iter()
            .find_map(|(id, expr)| match expr {
                Expr::Call { method_name, .. } if method_name.as_str() == name => Some(id),
                _ => None,
            })
            .expect("fixture call");
        let ty = result.expr_types.get(call).expect("call type");
        format_type(ty.enhanced_for_warning(db), db)
    };
    assert_eq!(call_type("submit"), "Future<Map<String, String>?>!");
    assert_eq!(call_type("get"), "Map<String, String>?");
}
