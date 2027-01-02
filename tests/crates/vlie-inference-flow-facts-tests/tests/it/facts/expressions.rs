// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What an expression reads: a local, a literal, or the place behind a safe
//! call or a non-null assertion.

use std::sync::Arc;

use vlie_hir_queries::{
    BindingId, Body, BodyWithSourceMap, Expr, ExprId, FunctionLoc, ItemLoc, Literal, LiteralKind,
};
use vlie_inference_flow_facts::facts::is_null_expr;
use vlie_inference_flow_facts::{bool_literal, place_read, resolve_local};
use vlie_salsa::{Db, SourceFile, TestDb};

use crate::support::binding;

/// A body of the given expressions, which name each other by position.
fn body<'db>(exprs: impl IntoIterator<Item = Expr<'db>>) -> (Body<'db>, Vec<ExprId<'db>>) {
    let mut body = Body::default();
    let ids = exprs
        .into_iter()
        .map(|expr| body.exprs.alloc(expr))
        .collect();
    (body, ids)
}

#[test]
fn a_safe_call_and_a_non_null_assertion_read_the_place_within() {
    use crate::support::expr;
    let (body, ids) = body([
        Expr::LocalRef(binding(0)),
        Expr::LocalRef(binding(1)),
        // `a?.b`, `(a?.b)!!`, and `a?.((a?.b)!!)`.
        Expr::SafeCall {
            receiver: expr(0),
            call: expr(1),
        },
        Expr::NotNullAssert(expr(2)),
        Expr::SafeCall {
            receiver: expr(0),
            call: expr(3),
        },
        // An elvis operator can give another value.
        Expr::Elvis {
            expr: expr(1),
            fallback: expr(0),
        },
        Expr::NotNullAssert(expr(5)),
    ]);
    for (read, place) in [(0, 0), (1, 1), (2, 1), (3, 1), (4, 1), (5, 5), (6, 5)] {
        assert_eq!(
            place_read(&body, ids[read]),
            ids[place],
            "expression {read}"
        );
    }
}

#[test]
fn a_literal_is_known_by_its_kind() {
    let literal = |kind| Expr::Literal(Literal { kind });
    let (body, ids) = body([
        literal(LiteralKind::Bool(true)),
        literal(LiteralKind::Bool(false)),
        literal(LiteralKind::Null),
        literal(LiteralKind::Int(0)),
        literal(LiteralKind::Unit),
        Expr::LocalRef(binding(0)),
        Expr::NotNullAssert(crate::support::expr(2)),
    ]);
    for (index, truth, is_null) in [
        (0, Some(true), false),
        (1, Some(false), false),
        (2, None, true),
        (3, None, false),
        (4, None, false),
        (5, None, false),
        (6, None, false),
    ] {
        let id = ids[index];
        assert_eq!(bool_literal(id, &body.exprs), truth, "expression {index}");
        assert_eq!(is_null_expr(id, &body.exprs), is_null, "expression {index}");
    }
}

/// The body of the first function of `file`.
fn first_body(db: &dyn Db, file: SourceFile) -> Arc<BodyWithSourceMap<'_>> {
    let function = FunctionLoc::of_member(db, file.file_id(db), ItemLoc::top_level(0), 0);
    vlie_hir_queries::function_body(db, function)
}

/// What each path expression of `body` with `segments` names resolves to, as
/// the position of the local among those of the body, in source order.
fn paths<'db>(hir: &BodyWithSourceMap<'db>, segments: &[&str]) -> Vec<Option<BindingId<'db>>> {
    hir.body
        .exprs
        .iter()
        .filter(|(_, expr)| {
            matches!(expr, Expr::Path(path)
                if path.segments.iter().map(|name| name.as_str()).eq(segments.iter().copied()))
        })
        .map(|(id, _)| resolve_local(id, &hir.body, &hir.scopes))
        .collect()
}

/// The locals named `name`, in the order the body declares them.
fn locals<'db>(hir: &BodyWithSourceMap<'db>, name: &str) -> Vec<BindingId<'db>> {
    hir.body
        .bindings
        .iter()
        .filter(|(_, binding)| binding.name.as_str() == name)
        .map(|(id, _)| id)
        .collect()
}

#[test]
fn a_name_resolves_to_the_nearest_local_in_scope() {
    let (fixture, file) = TestDb::single_kotlin(
        "fun f(x: Int) {\n    use(x)\n    run { val x = 1\n use(x) }\n    use(x)\n    use(y)\n}",
    );
    let hir = first_body(fixture.db(), file);
    let declared = locals(&hir, "x");
    assert_eq!(declared.len(), 2, "the parameter and the inner local");
    assert_eq!(
        paths(&hir, &["x"]),
        [declared[0], declared[1], declared[0]].map(Some)
    );
    assert_eq!(paths(&hir, &["y"]), [None], "no local has the name");
}

#[test]
fn a_local_reference_is_its_own_binding() {
    let (fixture, file) = TestDb::single_kotlin("fun f(x: Int) {}");
    let hir = first_body(fixture.db(), file);
    let mut body = hir.body.clone();
    let reference = body.exprs.alloc(Expr::LocalRef(binding(7)));
    assert_eq!(
        resolve_local(reference, &body, &hir.scopes),
        Some(binding(7))
    );
}

#[test]
fn a_literal_and_a_longer_path_are_no_local() {
    let (fixture, file) = TestDb::single_kotlin("fun f(x: Int) { use(x, 1) }");
    let hir = first_body(fixture.db(), file);
    let mut body = hir.body.clone();
    let x = body
        .exprs
        .iter()
        .find_map(|(_, expr)| match expr {
            Expr::Path(path) => Some(path.clone()),
            _ => None,
        })
        .expect("a path");
    let mut longer = x.clone();
    longer.segments = [x.segments[0].clone(), x.segments[0].clone()].into();
    let longer = body.exprs.alloc(Expr::Path(longer));
    assert_eq!(resolve_local(longer, &body, &hir.scopes), None);
    let literal = body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::Literal(_)).then_some(id))
        .expect("the argument 1");
    assert_eq!(resolve_local(literal, &body, &hir.scopes), None);
}
