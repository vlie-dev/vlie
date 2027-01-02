// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The type parameters in scope in the body, and the types in the signatures of
//! the local and anonymous classes around it.

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_item_tree::TypeRef;
use vlie_salsa::TypeId;
use vlie_type_hierarchy::declared_bounds;
use vlie_type_model::Type;

use super::enclosing_classes::innermost_class;
use crate::context::InferenceContext;

/// The set of type-parameter names in scope for the function under inference —
/// the method's own type parameters plus those of the classes, local ones
/// included, and of the methods around it. Used to
/// avoid mistaking a type-variable reference (`T`) for an unresolvable type when
/// reporting [`UnresolvedTypeRef`](vlie_diagnostics::DiagnosticKind::UnresolvedTypeRef).
pub fn in_scope_type_param_names<'db>(ctx: &InferenceContext<'db>) -> FxHashSet<SmolStr> {
    let (db, view) = (ctx.db, ctx.view);
    let mut names = FxHashSet::default();
    let mut classes = vlie_name_resolution::enclosing_type_ids(db, ctx.func);
    // A method of an anonymous or local class declares its own, inside the
    // declaring method's (`public <T extends Annotation> T getAnnotation(..)`
    // in an anonymous `AnnotatedElement`), and so does each such method a
    // class around the body is declared in.
    for func in std::iter::successors(Some(ctx.func), |f| f.inner_step(db).map(|_| f.parent(db))) {
        classes.extend(vlie_hir_queries::inner_class_type_id(db, func));
        let own = declared_bounds::function_type_params(db, func);
        let own = own.into_iter().flat_map(|(params, _)| params);
        names.extend(own.map(|param| SmolStr::new(param.name.as_str())));
    }
    for class in classes {
        let own = vlie_hir_queries::class_type_params(db, view, class);
        names.extend(own.iter().map(|param| SmolStr::new(param.name.as_str())));
    }
    names
}

/// A type in the signature of `ctx.func`, a member of an anonymous or local
/// class. The shared body-class signature resolver reads the member's own
/// type parameters before the class's lexical scopes (JLS 6.3, 6.4.1).
/// A field passes no `own`.
pub fn resolve_inner_signature_type<'db>(
    ctx: &InferenceContext<'db>,
    own: Option<(&[(&str, u16)], TypeId<'db>)>,
    type_ref: &TypeRef,
) -> Type<'db> {
    let Some(class) = innermost_class(ctx) else {
        return Type::new_error(ctx.db);
    };
    vlie_type_hierarchy::supertypes::resolve_body_class_member_type_with_params(
        ctx.db,
        ctx.view,
        ctx.fim(),
        class,
        type_ref,
        own,
    )
}
