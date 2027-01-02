// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-inference-bodies/src/walk/class_facts/tests.rs`.

// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::prelude::*;
use vlie_diagnostics::DiagnosticKind;
use vlie_test_mocks::TestDb;

#[test]
fn class_aliases_preserve_inferred_copy_with_later_loop_write() {
    let (mut db, file) = TestDb::single_kotlin(
        r#"
        class Box(val value: Int)
        fun read(p: Box?) {
            var x = p
            while (true) {
                class Reads { fun value() = if (x != null) x.value else 0 }
                Reads().value()
                break
            }
            x = Box(1)
        }
    "#,
    );
    db.seal_workspace();
    let db = db.db();
    let owner = vlie_hir_queries::file_functions(db, file)
        .into_iter()
        .find(|&func| {
            !vlie_hir_queries::function_body(db, func)
                .body
                .local_classes
                .is_empty()
        })
        .expect("function declaring a local class");
    let body = vlie_hir_queries::function_body(db, owner);
    let named = |name: &str| {
        body.body
            .bindings
            .iter()
            .find(|(_, binding)| binding.name == name)
            .map(|(binding, _)| NarrowTarget::Local(binding))
            .expect("local binding")
    };
    let x = named("x");
    let p = named("p");
    let p_binding = p.root_local().expect("p binding");
    let x_binding = x.root_local().expect("x binding");
    let class = InnerClass::Local(0);
    let types = crate::infer_compat::first_stage_inference(db, owner);
    let outer = crate::infer_compat::inference(db, owner);
    assert!(
        outer.class_aliases(class).contains(&(x, p)),
        "{:?}",
        outer.class_aliases(class)
    );
    let member = vlie_hir_queries::inner_class_bodies(db, owner, class)
        .into_iter()
        .find(|func| {
            func.inner_step(db)
                .is_some_and(|step| matches!(step.member, vlie_hir_queries::InnerMember::Method(_)))
        })
        .expect("local class method");
    let result = crate::infer_compat::inference(db, member);
    let capture = crate::infer_compat::refinements::completed_capture_relation(db, owner);
    assert!(capture.has_captures(x_binding), "no later write relation");
    let member_body = vlie_hir_queries::function_body(db, member);
    let reads: Vec<_> = member_body
        .body
        .exprs
        .iter()
        .map(|(id, _)| {
            (
                member_body.source_map.expr_range_in_body(id),
                result
                    .expr_types
                    .get(id)
                    .map(|ty| (ty.kind(db), ty.nullability(db))),
            )
        })
        .collect();
    assert!(
        result
            .diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::KUnsafeCall),
        "diagnostics {:?}; member reads {reads:?}; declared {:?}; p {:?}; first stage x {:?}; owner diagnostics {:?}",
        result.diagnostics,
        outer
            .binding_types
            .get(x_binding)
            .map(|ty| (ty.kind(db), ty.nullability(db))),
        outer
            .binding_types
            .get(p_binding)
            .map(|ty| (ty.kind(db), ty.nullability(db))),
        types
            .binding_types
            .get(x_binding)
            .map(|ty| (ty.kind(db), ty.nullability(db))),
        outer.diagnostics
    );
}

#[test]
fn class_aliases_do_not_join_shadowed_implicit_parameters() {
    let (mut db, file) = TestDb::single_kotlin(
        r#"
        class Box(val value: Int)
        inline fun <T, R> T.localLet(block: (T) -> R): R = block(this)
        fun read(p: Box?, q: Box?) {
            p.localLet {
                val first = it
                val second = it
                q.localLet {
                    class Uses {
                        fun length() = if (first != null) second.value else 0
                        fun count() = if (first != null) it.value else 0
                    }
                    Uses().length()
                }
            }
        }
    "#,
    );
    db.seal_workspace();
    let db = db.db();
    let owner = vlie_hir_queries::file_functions(db, file)
        .into_iter()
        .find(|&func| {
            !vlie_hir_queries::function_body(db, func)
                .body
                .local_classes
                .is_empty()
        })
        .expect("function declaring a local class");
    let body = vlie_hir_queries::function_body(db, owner);
    let named = |name: &str| {
        body.body
            .bindings
            .iter()
            .find(|(_, binding)| binding.name == name)
            .map(|(binding, _)| NarrowTarget::Local(binding))
            .expect("local binding")
    };
    let class = InnerClass::Local(0);
    let outer = crate::infer_compat::inference(db, owner);
    let aliases = outer.class_aliases(class);
    assert!(
        aliases.contains(&(named("second"), named("first"))),
        "{aliases:?}"
    );
    assert!(
        !aliases.iter().any(|(place, rep)| {
            *place == named("first") && matches!(rep, NarrowTarget::ImplicitIt(_))
        }),
        "{aliases:?}"
    );
    let params = outer
        .class_implicit_params(class)
        .expect("implicit parameter");
    let lambdas: Vec<_> = body
        .body
        .exprs
        .iter()
        .filter(|(_, expr)| matches!(expr, vlie_hir_queries::Expr::Lambda { .. }))
        .map(|(id, _)| (id, outer.expr_types.get(id).map(|ty| ty.kind(db))))
        .collect();
    assert!(
        matches!(params.read, vlie_hir_queries::ImplicitParam::Typed(ty)
        if ty.nullability(db) == vlie_type_model::Nullability::Nullable),
        "{:?}; lambdas {lambdas:?}",
        params.read
    );
    let diagnostics: Vec<_> = vlie_hir_queries::inner_class_bodies(db, owner, class)
        .into_iter()
        .flat_map(|func| {
            crate::infer_compat::inference(db, func)
                .diagnostics
                .to_vec()
        })
        .collect();
    assert_eq!(
        diagnostics
            .iter()
            .filter(|d| d.kind == DiagnosticKind::KUnsafeCall)
            .count(),
        1,
        "{diagnostics:?}"
    );
}
