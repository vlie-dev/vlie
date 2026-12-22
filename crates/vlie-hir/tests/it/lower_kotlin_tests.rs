// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::common::LoweringTestCase;

#[test]
fn source_map_round_trip_kotlin() {
    let tc = LoweringTestCase::kotlin("fun bar(): Int = 42", "bar");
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
}

/// Lower `fun t(...) { <stmt> }` and return every expression of its body.
fn kotlin_body_exprs(src: &str) -> Vec<String> {
    let tc = LoweringTestCase::kotlin(src, "t");
    let result = vlie_hir::function_body(&*tc.db, tc.func());
    assert!(
        vlie_hir::validate_body(&result.body).is_empty(),
        "body must validate"
    );
    result
        .body
        .exprs
        .iter()
        .map(|(id, e)| match e {
            vlie_hir::Expr::Call {
                receiver,
                method_name,
                ..
            } => format!(
                "Call {} {}",
                if receiver.is_some() { "recv" } else { "none" },
                method_name
            ),
            vlie_hir::Expr::SafeCall { call, .. } => {
                let kind = match &result.body.exprs[*call] {
                    vlie_hir::Expr::Call { method_name, .. } => format!("Call {method_name}"),
                    vlie_hir::Expr::FieldAccess { name, .. } => format!("Field {name}"),
                    _ => "INVALID".to_string(),
                };
                let _ = id;
                format!("SafeCall {kind}")
            }
            _ => String::new(),
        })
        .filter(|s| !s.is_empty())
        .collect()
}

#[test]
fn kotlin_name_call_lowers_to_receiverless_method_call() {
    let shapes = kotlin_body_exprs("fun g(): Int = 1\nfun t() { g() }");
    assert!(shapes.contains(&"Call none g".to_string()), "{shapes:?}");
}

#[test]
fn kotlin_dot_call_lowers_to_method_call_on_receiver() {
    let shapes = kotlin_body_exprs("fun t(a: String) { a.trim() }");
    assert!(shapes.contains(&"Call recv trim".to_string()), "{shapes:?}");
}

#[test]
fn kotlin_safe_call_wraps_method_call() {
    let shapes = kotlin_body_exprs("fun t(a: String?) { a?.trim() }");
    assert!(
        shapes.contains(&"SafeCall Call trim".to_string()),
        "{shapes:?}"
    );
}

#[test]
fn kotlin_safe_property_access_wraps_field_access() {
    let shapes = kotlin_body_exprs("fun t(a: String?) { a?.length }");
    assert!(
        shapes.contains(&"SafeCall Field length".to_string()),
        "{shapes:?}"
    );
}

#[test]
fn kotlin_parenthesized_callee_lowers_to_invoke() {
    let shapes = kotlin_body_exprs("fun t(f: () -> Int) { (f)() }");
    assert!(
        shapes.contains(&"Call recv invoke".to_string()),
        "{shapes:?}"
    );
}

#[test]
fn kotlin_malformed_safe_access_keeps_safe_call_shape() {
    let shapes = kotlin_body_exprs("fun t(a: String?) { a?. }");
    assert!(
        shapes.iter().all(|s| !s.starts_with("SafeCall INVALID")),
        "{shapes:?}"
    );
}
