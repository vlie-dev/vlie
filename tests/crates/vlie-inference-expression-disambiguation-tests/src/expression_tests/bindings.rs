// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::{Expr, FunctionLoc, Pat};
use vlie_inference_context::InferenceContext;
use vlie_inference_expression_disambiguation::{
    accessor_parameter_binding, callback_candidate_filtering, context_parameter_binding,
    extension_property_attribution, path_and_field_attribution, patterns,
};
use vlie_item_tree::Item;
use vlie_test_mocks::{InferenceWalk, TestDb};
use vlie_type_model::{InferTy, PrimitiveType, Type};

use super::{class, context, expression, nominal};

mod extension_properties;
mod parameter_bindings;
mod path_resolution;
mod pattern_attribution;

#[test]
fn star_projected_extension_receiver_property_preserves_declared_bound_nullability() {
    for (bound, nullability) in [
        ("", vlie_type_model::Nullability::Nullable),
        (": Any", vlie_type_model::Nullability::NotNull),
    ] {
        let source = format!(
            "class Box<T {bound}>(val content: T)\n\
             fun Box<*>.read() = content"
        );
        let (mut db, file) = TestDb::single_kotlin(&source);
        db.seal_workspace();
        let mut ctx = context(&db, file, 1);
        let read = expression(
            &ctx,
            |e| matches!(e, Expr::Path(path) if path.segments[0] == "content"),
        );
        let result = path_and_field_attribution::infer_path::<InferenceWalk>(
            &mut ctx,
            read,
            &["content".into()],
        );
        let InferTy::Resolved(ty) = result else {
            panic!("projected property: {source}");
        };
        assert!(
            ty.is_bare(ctx.db, vlie_salsa::WellKnownType::KotlinAny),
            "{source}"
        );
        assert_eq!(ty.nullability(ctx.db), nullability, "{source}");
        assert!(
            matches!(ctx.in_progress.path_resolutions.get(read),
                Some(vlie_name_resolution::ResolvedName::Extension { receiver, .. })
                    if *receiver == super::class(&ctx, "Box")),
            "{source}"
        );
        assert!(ctx.in_progress.diagnostics.is_empty(), "{source}");
    }
}

#[test]
fn star_projected_extension_receiver_property_preserves_intersection_nullability() {
    use vlie_type_model::{Nullability, TypeKind};

    for (second_bound, nullability) in
        [("I2?", Nullability::Nullable), ("I2", Nullability::NotNull)]
    {
        let source = format!(
            "interface I1\n\
             interface I2\n\
             class Box<T>(val content: T) where T : I1?, T : {second_bound}\n\
             fun Box<*>.read() = content"
        );
        let (mut db, file) = TestDb::single_kotlin(&source);
        db.seal_workspace();
        let mut ctx = context(&db, file, 3);
        let read = expression(
            &ctx,
            |e| matches!(e, Expr::Path(path) if path.segments[0] == "content"),
        );
        let result = path_and_field_attribution::infer_path::<InferenceWalk>(
            &mut ctx,
            read,
            &["content".into()],
        );
        let InferTy::Resolved(ty) = result else {
            panic!("projected property: {source}");
        };
        let TypeKind::Intersection(parts) = ty.kind(ctx.db) else {
            panic!("intersection of declared bounds: {source}");
        };
        assert_eq!(parts.len(), 2, "{source}");
        assert!(
            parts.contains(
                &nominal(&ctx, "I1").with_top_nullability(ctx.db, Nullability::Nullable,)
            )
        );
        assert!(parts.contains(&nominal(&ctx, "I2").with_top_nullability(ctx.db, nullability,)));
        assert_eq!(ty.nullability(ctx.db), nullability, "{source}");
        assert!(ctx.in_progress.diagnostics.is_empty(), "{source}");
    }
}
