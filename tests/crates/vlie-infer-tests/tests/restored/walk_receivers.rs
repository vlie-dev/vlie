// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-infer/src/walk/receivers.rs`.

    use vlie_hir::{Expr, FunctionLoc};
    use vlie_salsa::{TestDb, WellKnownType};
    use vlie_types::TypeKind;

    use crate::infer_compat::context::InferenceContext;

    #[test]
    fn kotlin_super_without_explicit_supertype_resolves_to_kotlin_any() {
        let mut db = TestDb::new();
        let (sf, file_id) = db.add_kotlin(
            "class Plain {
                fun s(): String = super.toString()
            }",
        );
        db.seal_workspace();
        let db = db.db();
        let func = FunctionLoc::of_member(db, file_id, vlie_def::ItemLoc::top_level(0), 0);
        let body = vlie_hir::function_body(db, func);
        let super_expr = body
            .body
            .exprs
            .iter()
            .find_map(|(id, expr)| matches!(expr, Expr::Super { .. }).then_some(id))
            .expect("super expression in body");
        let inferred = crate::infer_compat::inference_cyclic(db, func);
        let super_ty = inferred
            .expr_types
            .get(super_expr)
            .expect("super expression typed");
        let TypeKind::Applied { base, .. } = super_ty.kind(db) else {
            panic!(
                "expected Applied type for super, got {:?}",
                super_ty.kind(db)
            );
        };
        assert!(
            base.is(db, WellKnownType::KotlinAny),
            "expected kotlin.Any for super on Plain, got {:?}",
            base.fqn(db)
        );
        let diags = crate::infer_compat::type_diagnostics(db, sf);
        assert!(diags.is_empty(), "unexpected diagnostics: {diags:?}");
    }

    #[test]
    fn this_at_outer_does_not_resolve_inside_non_inner_nested_class() {
        let mut db = TestDb::new();
        let (_, file_id) = db.add_kotlin(
            "class Outer {
                class Nested {
                    fun f() { this@Outer }
                }
                inner class Inner {
                    fun g() { this@Outer }
                }
            }",
        );
        db.seal_workspace();
        let db = db.db();
        let sf = db.lookup_file(file_id).expect("source file");
        let imports = vlie_resolve::file_import_map(db, sf);

        let nested_loc = vlie_def::ItemLoc::top_level(0).nested(0);
        let nested_fn = FunctionLoc::of_member(db, file_id, nested_loc, 0);
        let nested_body = vlie_hir::function_body(db, nested_fn);
        let nested_this = nested_body
            .body
            .exprs
            .iter()
            .find_map(|(id, expr)| matches!(expr, Expr::This { .. }).then_some(id))
            .expect("this@Outer in Nested");
        let nested_ctx = InferenceContext::new(db, nested_fn, nested_body, imports.clone());
        assert!(
            crate::infer_compat::walk::receivers::kotlin_this(&nested_ctx, nested_this, Some("Outer")).is_none(),
            "this@Outer must not resolve inside a non-inner nested class"
        );

        let inner_loc = vlie_def::ItemLoc::top_level(0).nested(1);
        let inner_fn = FunctionLoc::of_member(db, file_id, inner_loc, 0);
        let inner_body = vlie_hir::function_body(db, inner_fn);
        let inner_this = inner_body
            .body
            .exprs
            .iter()
            .find_map(|(id, expr)| matches!(expr, Expr::This { .. }).then_some(id))
            .expect("this@Outer in Inner");
        let inner_ctx = InferenceContext::new(db, inner_fn, inner_body, imports);
        assert!(
            crate::infer_compat::walk::receivers::kotlin_this(&inner_ctx, inner_this, Some("Outer")).is_some(),
            "this@Outer must resolve inside an inner class"
        );
    }
