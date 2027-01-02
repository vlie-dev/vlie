// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Per-body walk entry point.

pub use vlie_inference_context::utils::{
    has_unprintable_type, in_scope_type_param_names, java_class_type, java_get_class_type,
    java_lang_type, object_type, resolve_inner_signature_type, string_type, well_known_type_id,
};

use std::cell::OnceCell;
use std::sync::Arc;

use rustc_hash::FxHashMap;
use vlie_hir_queries::flow::FlowSkeleton;
use vlie_hir_queries::{DetachedBody, FunctionLoc, InferenceResult};
use vlie_salsa::{Db, TypeId};
use vlie_type_model::{InferTy, Nullability, Type};

use vlie_inference_context::ChangedSignatures;
use vlie_inference_context::context::{
    Expected, InferenceContext, ReturnExpectation, resolve_type_ref_with_owner,
};
use vlie_inference_flow_facts::InferenceFlow;

use crate::expr::infer_expr;
use vlie_inference_expression_disambiguation::patterns::infer_pat;
use vlie_inference_expressions::lambda_and_constructor_scheduling::infer_lambda_deferred;

/// Infer the types of `detached`, a Kotlin body lowered as one of the
/// declared function `func`, whose value parameters start with those that
/// the body binds.
pub fn detached_kotlin_inference<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    detached: &DetachedBody<'db>,
) -> Option<InferenceResult<'db>> {
    let body = &detached.body.body;
    if !body.anonymous_classes.is_empty()
        || !body.local_classes.is_empty()
        || body.bindings.iter().any(|(_, local)| local.is_mutable)
    {
        return None;
    }
    let file = db.lookup_file(func.file(db))?;
    let imports = vlie_name_resolution::file_import_map(db, file);
    let mut ctx = InferenceContext::new(db, func, Arc::clone(&detached.body), imports);
    ctx.sites = OnceCell::from(Arc::clone(&detached.sites));
    let skeleton = Arc::new(FlowSkeleton::of_body(&detached.body, true));
    ctx.refinements = InferenceFlow::with_skeleton(db, ctx.view, skeleton);
    walk_body(&mut ctx);
    vlie_inference_diagnostics::dsl_scope::check_dsl_scopes(&mut ctx);
    Some(crate::fixup_result(ctx))
}

/// Resolve the enclosing method/constructor's declared return expectation for
/// the `return`-value checks (J20004/J20005). Java only; Kotlin functions
/// return [`ReturnExpectation::Unknown`]. An anonymous-class method reads its
/// own declaration, not that of the method creating it.
fn lookup_return_expectation<'db>(ctx: &InferenceContext<'db>) -> ReturnExpectation<'db> {
    use vlie_item_tree::{MemberItem, TypeRef};
    if !matches!(ctx.fim().language, vlie_core::Language::Java) {
        return ReturnExpectation::Unknown;
    }
    if let Some(result) = ChangedSignatures::body_result(ctx) {
        return if vlie_type_views::kotlin_view::is_unit(ctx.db, ctx.view, result) {
            ReturnExpectation::Void
        } else {
            ReturnExpectation::Value(result)
        };
    }
    let Some(sf) = ctx.db.lookup_file(ctx.func.file(ctx.db)) else {
        return ReturnExpectation::Unknown;
    };
    let tree = ctx.declarations(sf);
    let anonymous = vlie_hir_queries::inner_member_item(ctx.db, ctx.func);
    if ctx.func.inner_class(ctx.db).is_some() && anonymous.is_none() {
        return ReturnExpectation::Unknown;
    }
    let member = match &anonymous {
        Some(m) => Some(m),
        None => ctx.func.class_member(ctx.db, tree),
    };
    match member {
        Some(MemberItem::Constructor(_)) => ReturnExpectation::Void,
        Some(MemberItem::Method(m)) => {
            match m.return_type.as_ref().map(TypeRef::unannotated) {
                None | Some(TypeRef::Primitive(vlie_item_tree::PrimitiveType::Void)) => {
                    ReturnExpectation::Void
                }
                Some(tr) => {
                    let owner = vlie_inference_type_attribution::member_type_projection::enclosing_owner_type_id(ctx);
                    // The method's own type parameters are in scope in its return
                    // type, `S` in `<S> S make()`, as they are in its parameters.
                    let method_tp_names: Vec<(&str, u16)> = m
                        .type_params
                        .iter()
                        .enumerate()
                        .filter_map(|(i, tp)| Some((tp.name.as_str(), u16::try_from(i).ok()?)))
                        .collect();
                    let ty = if anonymous.is_some() {
                        let own = (!method_tp_names.is_empty())
                        .then(|| vlie_inference_type_lookup::body_scope_type_lookup::own_type_param_owner(ctx))
                        .flatten()
                        .map(|o| (method_tp_names.as_slice(), o));
                        if !method_tp_names.is_empty() && own.is_none() {
                            Type::new_error(ctx.db)
                        } else {
                            resolve_inner_signature_type(ctx, own, tr)
                        }
                    } else if method_tp_names.is_empty() {
                        resolve_type_ref_with_owner(ctx.db, ctx.fim(), tr, owner)
                    } else if let Some(method_owner) =
                        vlie_inference_type_lookup::body_scope_type_lookup::own_type_param_owner(
                            ctx,
                        )
                    {
                        let cls_tp = owner
                            .map(|o| vlie_hir_queries::class_type_params(ctx.db, ctx.view, o))
                            .unwrap_or_default();
                        let cls_tp_names: Vec<(&str, u16)> = cls_tp
                            .iter()
                            .enumerate()
                            .filter_map(|(i, tp)| Some((tp.name.as_str(), u16::try_from(i).ok()?)))
                            .collect();
                        vlie_inference_context::context::resolve_type_ref_with_type_params(
                            ctx.db,
                            ctx.fim(),
                            tr,
                            &method_tp_names,
                            method_owner,
                            owner.map(|o| (cls_tp_names.as_slice(), o)),
                        )
                    } else {
                        Type::new_error(ctx.db)
                    };
                    if vlie_type_views::kotlin_view::is_unit(ctx.db, ctx.view, ty) {
                        ReturnExpectation::Void
                    } else {
                        ReturnExpectation::Value(ty)
                    }
                }
            }
        }
        _ => ReturnExpectation::Unknown,
    }
}

/// The declared type of the Java field whose initializer is the body under
/// inference, or `None` for any other body.
pub fn java_field_type<'db>(ctx: &InferenceContext<'db>) -> Option<Type<'db>> {
    use vlie_item_tree::MemberItem;
    if !matches!(ctx.fim().language, vlie_core::Language::Java) {
        return None;
    }
    // An anonymous or local class's field reads its type from its own
    // declaration, in the scopes of the class's other members.
    if ctx.func.inner_class(ctx.db).is_some() {
        let field = vlie_hir_queries::inner_field_item(ctx.db, ctx.func)?;
        return Some(resolve_inner_signature_type(ctx, None, &field.type_ref));
    }
    let sf = ctx.db.lookup_file(ctx.func.file(ctx.db))?;
    // The initializer is the source's, so its target is the type the source
    // writes, which a processor plugin may have replaced for every other
    // reader: `@Getter(lazy = true)`'s field holds a holder, while its
    // initializer computes the declared value (ADR-0688).
    let tree = vlie_declaration_index::normalized_java_declarations(ctx.db, sf);
    let MemberItem::Field(field) = ctx.func.class_member(ctx.db, tree)? else {
        return None;
    };
    let owner =
        vlie_inference_type_attribution::member_type_projection::enclosing_owner_type_id(ctx);
    Some(resolve_type_ref_with_owner(
        ctx.db,
        ctx.fim(),
        &field.type_ref,
        owner,
    ))
}

/// Look up the declared parameter types for the function being inferred.
///
/// Returns one `InferTy` per parameter in signature order. Falls back to fresh
/// Vars for any params that can't be resolved (e.g., missing source).
fn lookup_param_types<'db>(ctx: &InferenceContext<'db>) -> Vec<InferTy<'db>> {
    use vlie_declaration_index::navigate_class_item;
    use vlie_inference_context::context::resolve_type_ref_with_type_params;
    use vlie_item_tree::{Item, MemberItem, TypeParam};
    let file_id = ctx.func.file(ctx.db);
    let Some(sf) = ctx.db.lookup_file(file_id) else {
        return Vec::new();
    };
    let tree = ctx.declarations(sf);
    let owner =
        vlie_inference_type_attribution::member_type_projection::enclosing_owner_type_id(ctx);

    // Navigate to the item — `item_loc.top_level` alone only names the
    // top-level class; a method of a *nested* class needs the full nesting
    // chain, or `cls.members.get(member_index)` below indexes into the wrong
    // (outer) class's member array entirely.
    let params: Option<Vec<InferTy<'db>>> = (|| {
        let item_loc = ctx.func.item_loc(ctx.db)?;
        // A method of a class the function's body declares has parameters of
        // its own.
        if ctx.func.inner_class(ctx.db).is_none()
            && item_loc.nesting.is_empty()
            && let Some(Item::Function(f)) = tree.items.get(item_loc.top_level as usize)
        {
            // Top-level function.
            // Build method-level type param names for resolution.
            let method_tp_names: Vec<(&str, u16)> = f
                .type_params
                .iter()
                .enumerate()
                .filter_map(|(i, tp)| Some((tp.name.as_str(), u16::try_from(i).ok()?)))
                .collect();
            let method_owner = (!method_tp_names.is_empty())
                .then(|| {
                    vlie_inference_type_lookup::body_scope_type_lookup::own_type_param_owner(ctx)
                })
                .flatten();
            // Class-level type param names for enclosing resolution.
            let cls_tp_arc = owner
                .map(|o| vlie_hir_queries::class_type_params(ctx.db, ctx.view, o))
                .unwrap_or_default();
            let cls_tp_names: Vec<(&str, u16)> = cls_tp_arc
                .iter()
                .enumerate()
                .filter_map(|(i, tp)| Some((tp.name.as_str(), u16::try_from(i).ok()?)))
                .collect();
            // Carried through whenever an enclosing class exists at all, not
            // only when it has type parameters of its own — a param/return
            // type referencing a *nested* type of that class (`OfEntries` in
            // `Maps.OfEntries<K, V, M>`, used bare from a method inside
            // `Maps`) needs the owner for nested-type lookup below
            // regardless of whether `Maps` itself is generic.
            let enclosing: vlie_inference_context::context::EnclosingTypeParams<'_, 'db> =
                owner.map(|o| (cls_tp_names.as_slice(), o));
            return Some(
                f.params
                    .iter()
                    .map(|p| {
                        let ty = if method_tp_names.is_empty() {
                            resolve_param_type_ref(ctx, owner, &p.type_ref)
                        } else if let Some(method_owner) = method_owner {
                            resolve_type_ref_with_type_params(
                                ctx.db,
                                ctx.fim(),
                                &p.type_ref,
                                &method_tp_names,
                                method_owner,
                                enclosing,
                            )
                        } else {
                            Type::new_error(ctx.db)
                        };
                        InferTy::Resolved(parameter_type_in_body(ctx, p, ty))
                    })
                    .collect(),
            );
        }
        // A method or constructor of an anonymous or local class takes its
        // parameters from its own declaration; `member_index` names the
        // method that declares the class.
        let inner = vlie_hir_queries::inner_member_item(ctx.db, ctx.func);
        let body_class;
        let member = match &inner {
            Some(m) => m,
            None if ctx.func.inner_class(ctx.db).is_some() => {
                let class =
                    vlie_inference_type_lookup::body_scope_type_lookup::innermost_class(ctx)?;
                body_class = vlie_hir_queries::local_class_item(ctx.db, class)?;
                body_class
                    .members
                    .first()
                    .filter(|m| matches!(m, MemberItem::Constructor(_)))?
            }
            // A property's value and a class's initialization see the
            // parameters of the primary constructor, which the member list
            // puts first.
            None => match ctx.func.class_member(ctx.db, tree) {
                None | Some(MemberItem::Property(_)) => navigate_class_item(tree, item_loc)?
                    .members
                    .first()
                    .filter(|m| matches!(m, MemberItem::Constructor(_)))?,
                Some(member) => member,
            },
        };
        let (param_refs, method_type_params): (&[vlie_item_tree::ParamItem], &[TypeParam]) =
            match member {
                MemberItem::Method(m) => (&m.params, &m.type_params),
                MemberItem::Constructor(c) => (&c.params, &c.type_params),
                _ => return None,
            };
        // Build method-level type param names for resolution.
        let method_tp_names: Vec<(&str, u16)> = method_type_params
            .iter()
            .enumerate()
            .filter_map(|(i, tp)| Some((tp.name.as_str(), u16::try_from(i).ok()?)))
            .collect();
        let method_owner = (!method_tp_names.is_empty())
            .then(|| vlie_inference_type_lookup::body_scope_type_lookup::own_type_param_owner(ctx))
            .flatten();
        // Class-level type param names for enclosing resolution.
        let cls_tp_arc = owner
            .map(|o| vlie_hir_queries::class_type_params(ctx.db, ctx.view, o))
            .unwrap_or_default();
        let cls_tp_names: Vec<(&str, u16)> = cls_tp_arc
            .iter()
            .enumerate()
            .filter_map(|(i, tp)| Some((tp.name.as_str(), u16::try_from(i).ok()?)))
            .collect();
        // Carried through whenever an enclosing class exists at all, not
        // only when it has type parameters of its own — a param/return type
        // referencing a *nested* type of that class needs the owner for
        // nested-type lookup regardless of whether it's itself generic.
        let enclosing: vlie_inference_context::context::EnclosingTypeParams<'_, 'db> =
            owner.map(|o| (cls_tp_names.as_slice(), o));
        Some(
            param_refs
                .iter()
                .map(|p| {
                    let ty = if ctx.func.inner_class(ctx.db).is_some() {
                        if !method_tp_names.is_empty() && method_owner.is_none() {
                            Type::new_error(ctx.db)
                        } else {
                            resolve_inner_signature_type(
                                ctx,
                                method_owner.map(|o| (method_tp_names.as_slice(), o)),
                                &p.type_ref,
                            )
                        }
                    } else if method_tp_names.is_empty() {
                        resolve_param_type_ref(ctx, owner, &p.type_ref)
                    } else if let Some(method_owner) = method_owner {
                        resolve_type_ref_with_type_params(
                            ctx.db,
                            ctx.fim(),
                            &p.type_ref,
                            &method_tp_names,
                            method_owner,
                            enclosing,
                        )
                    } else {
                        Type::new_error(ctx.db)
                    };
                    InferTy::Resolved(parameter_type_in_body(ctx, p, ty))
                })
                .collect(),
        )
    })();

    params.unwrap_or_default()
}

/// The type the body reads the parameter `param` as, whose written type is
/// `written`: a Kotlin `vararg` parameter writes the type of one argument and
/// is an array of them. Java's variable-arity parameter is an array as
/// declared.
fn parameter_type_in_body<'db>(
    ctx: &InferenceContext<'db>,
    param: &vlie_item_tree::ParamItem,
    written: Type<'db>,
) -> Type<'db> {
    if vlie_inference_context::utils::is_java(ctx)
        || !param.modifiers.contains(vlie_item_tree::Modifiers::VARARG)
    {
        return written;
    }
    vlie_type_views::kotlin_view::vararg_parameter(ctx.db, ctx.view, written)
}

/// Resolve a parameter's declared `TypeRef`, preferring a nested type of the
/// enclosing class `owner` (JLS §6.5.5) — including one used as a *type
/// argument* (`List<Worker> threads`'s `Worker`) — before falling back to
/// ordinary import-based resolution. See `resolve::resolve_member_type_ref`,
/// which this mirrors for a signature's own parameter list.
fn resolve_param_type_ref<'db>(
    ctx: &InferenceContext<'db>,
    owner: Option<TypeId<'db>>,
    type_ref: &vlie_item_tree::TypeRef,
) -> Type<'db> {
    resolve_type_ref_with_owner(ctx.db, ctx.fim(), type_ref, owner)
}

/// Whether `body` is a Kotlin block body (`{ ... }`), whose final expression
/// is discarded rather than returned.
fn is_kotlin_block_body<'db>(
    ctx: &InferenceContext<'db>,
    body: vlie_hir_queries::ExprId<'db>,
) -> bool {
    ctx.bwsm
        .source_map
        .expr_source(body)
        .and_then(|ptr| ptr.as_ref())
        .is_some_and(|ptr| ptr.kind() == vlie_syntax_kind::SyntaxKind::KT_BLOCK)
}

/// [`lookup_param_types`] with the types that a signature change gives the
/// parameters.
fn changed_param_types<'db>(ctx: &InferenceContext<'db>) -> Vec<InferTy<'db>> {
    let mut types = lookup_param_types(ctx);
    for (position, ty) in types.iter_mut().enumerate() {
        if let InferTy::Resolved(declared) = ty {
            *declared = ChangedSignatures::body_parameter(ctx, position, *declared);
        }
    }
    types
}

/// The type the Kotlin function or getter under inference declares for its
/// result, which its expression body and each `return` meet. A Unit-valued
/// expression body gives nested calls a real contextual target; a block
/// body has statements whose values are discarded.
fn kotlin_result_target<'db>(
    ctx: &InferenceContext<'db>,
    property: Option<&vlie_item_tree::PropertyItem>,
) -> Option<Type<'db>> {
    if vlie_inference_context::utils::is_java(ctx) {
        return None;
    }
    let declared = match property {
        Some(property) if vlie_inference_type_attribution::property_typing_body::is_getter(ctx) => {
            vlie_inference_type_lookup::property_type_inference::signature_type(
                ctx,
                property,
                property.type_ref.as_ref()?,
            )
        }
        Some(_) => return None,
        None => match ChangedSignatures::body_result(ctx) {
            Some(result) => result,
            None => {
                let written = written_result_type(ctx)?;
                vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(ctx, &written, None)
            }
        },
    };
    let block = ctx
        .bwsm
        .body
        .body_expr
        .is_some_and(|body| is_kotlin_block_body(ctx, body));
    (!declared.has_error(ctx.db)
        && (!block || !vlie_type_views::kotlin_view::is_unit(ctx.db, ctx.view, declared)))
    .then_some(declared)
}

/// The type the walked body gives its Kotlin function or property, which
/// writes none. `None` for a body that decides no type.
pub fn omitted_result_type<'db>(ctx: &InferenceContext<'db>) -> Option<Type<'db>> {
    let body = ctx.bwsm.body.body_expr?;
    if vlie_inference_context::utils::is_java(ctx) || is_kotlin_block_body(ctx, body) {
        return None;
    }
    let property =
        vlie_inference_receiver_lookup::property_declarations::property_under_inference(ctx);
    if kotlin_result_is_written(ctx, property.as_ref()) {
        return None;
    }
    match ctx.expr_ty(body) {
        InferTy::Resolved(ty) => Some(ty),
        _ => None,
    }
}

/// The result type the Kotlin function under inference writes.
fn written_result_type<'db>(ctx: &InferenceContext<'db>) -> Option<vlie_item_tree::TypeRef> {
    if ctx.func.inner_class(ctx.db).is_some() {
        return match vlie_hir_queries::inner_member_item(ctx.db, ctx.func) {
            Some(vlie_item_tree::MemberItem::Method(method)) => method.return_type,
            _ => None,
        };
    }
    let file = ctx.db.lookup_file(ctx.func.file(ctx.db))?;
    let function = ctx.func.function_item(ctx.db, ctx.declarations(file))?;
    function.return_type.clone()
}

/// Whether the Kotlin function, or the `property` whose value or accessor the
/// body under inference is, writes the type of its result, so the body
/// doesn't decide it.
fn kotlin_result_is_written<'db>(
    ctx: &InferenceContext<'db>,
    property: Option<&vlie_item_tree::PropertyItem>,
) -> bool {
    match property {
        Some(property) => {
            property.has_delegate
                || property.stored_type_ref().is_some()
                || property.type_ref.is_some()
        }
        None => written_result_type(ctx).is_some(),
    }
}

/// The written return type of the Kotlin function under inference, resolved in
/// the body's scope, including `Unit`. `None` when omitted, Java, or
/// unresolved/erroneous.
pub fn kotlin_written_return_ty<'db>(ctx: &InferenceContext<'db>) -> Option<Type<'db>> {
    if vlie_inference_context::utils::is_java(ctx) {
        return None;
    }
    let ty = match ChangedSignatures::body_result(ctx) {
        Some(result) => result,
        None => {
            let tr = written_result_type(ctx)?;
            vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(ctx, &tr, None)
        }
    };
    if !vlie_type_views::kotlin_view::type_is_known_for_comparison(ctx.db, ty)
        || ty.has_infer_var(ctx.db)
    {
        return None;
    }
    Some(ty)
}

/// The declared return type of the Kotlin function under inference, resolved
/// in the body's scope. `None` when there is no explicit return type (Kotlin
/// infers it), the function is Java, or the resolved type is `Unit` or
/// unresolved/erroneous. Used for return-position checks (`K12002`/`K46001`).
pub fn kotlin_declared_return_ty<'db>(ctx: &InferenceContext<'db>) -> Option<Type<'db>> {
    kotlin_written_return_ty(ctx)
        .filter(|&ty| !vlie_type_views::kotlin_view::is_unit(ctx.db, ctx.view, ty))
}

/// Emit `K12002` `NullForNonNullType` when `value` is a `null` **literal**
/// returned (via `return null` or a `= null` expression body) where the Kotlin
/// function declares a non-null return type. Shares the literal-null soundness
/// argument with the `let_binding_type` initializer check: a literal `null` is
/// unconditionally null and can never be narrowed, so there is no false positive.
pub fn maybe_emit_null_return<'db>(
    ctx: &mut InferenceContext<'db>,
    value: vlie_hir_queries::ExprId<'db>,
) {
    let Some(expected) = kotlin_declared_return_ty(ctx) else {
        return;
    };
    vlie_inference_receiver_lookup::operand_types::report_null_for_non_null(ctx, value, expected);
}

/// How a Kotlin function gives its result.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ReturnForm {
    /// `return value`, which a compiler checks against Java's nullability
    /// annotations from `KotlincChange::JavaNullabilityOfReturnedValue` on.
    Statement,
    /// `= value`, which every compiler checks.
    ExpressionBody,
}

/// Emit `K46001` `KPlatformTypeCoercion` when `value`'s inferred type is a
/// Java platform type (`Unknown` nullability) returned where the Kotlin
/// function declares a non-null return type — the return-position
/// counterpart of the `let_binding_type` initializer check.
pub fn maybe_emit_return_platform_coercion<'db>(
    ctx: &mut InferenceContext<'db>,
    value: vlie_hir_queries::ExprId<'db>,
    value_ty: &InferTy<'db>,
    form: ReturnForm,
) {
    let Some(expected) = kotlin_declared_return_ty(ctx) else {
        return;
    };
    let InferTy::Resolved(actual) = value_ty else {
        return;
    };
    if form == ReturnForm::ExpressionBody
        || ctx.kotlinc_has(vlie_core::KotlincChange::JavaNullabilityOfReturnedValue)
    {
        vlie_inference_nullability_kotlin::check_enhanced_type_mismatch(
            ctx, value, *actual, expected,
        );
    }
    if expected.nullability(ctx.db) != Nullability::NotNull
        || vlie_type_hierarchy::kotlin_nullability::holds_null(ctx.db, ctx.view, expected)
    {
        return;
    }
    if actual.nullability(ctx.db) != Nullability::Unknown
        || actual.warning_enhancement(ctx.db).is_some()
        || has_unprintable_type(ctx.db, *actual)
        || has_unprintable_type(ctx.db, expected)
    {
        return;
    }
    if !vlie_inference_receiver_lookup::operand_types::platform_coercion_checked(ctx) {
        return;
    }
    let label = ctx.type_printer().display_type(*actual);
    let range = ctx.expr_diagnostic_range(value);
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::KPlatformTypeCoercion,
            range,
            [smol_str::SmolStr::new(&label)],
        ));
}

/// Establish the types of lexical context parameter bindings.
pub fn bind_context_params<'db>(
    ctx: &mut InferenceContext<'db>,
    params: &[(vlie_hir_queries::PatId<'db>, vlie_item_tree::TypeRef)],
    at: Option<rowan::TextSize>,
) {
    for (pat, written) in params {
        let ty = vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(ctx, written, at);
        infer_pat::<crate::worklist_walk::WorklistWalk>(ctx, *pat, InferTy::Resolved(ty));
    }
}

/// Walk the entire function body, filling `ctx.in_progress` with inferred types.
pub fn walk_body<'db>(ctx: &mut InferenceContext<'db>) {
    let property =
        vlie_inference_receiver_lookup::property_declarations::property_under_inference(ctx);
    let accessor = property.as_ref().is_some_and(|property| {
        vlie_inference_expression_disambiguation::accessor_parameter_binding::bind_accessor_params::<
            crate::worklist_walk::WorklistWalk,
        >(ctx, property)
    });
    let hir = ctx.bwsm.clone();
    bind_context_params(ctx, &hir.body.context_params, None);
    // Initialize param types from the function signature in the item tree.
    let (params, sig_param_types) = if accessor {
        (Vec::new(), Vec::new())
    } else {
        (ctx.bwsm.body.params.to_vec(), changed_param_types(ctx))
    };
    for (pat_id, sig_ty) in params.iter().zip(sig_param_types.iter()) {
        infer_pat::<crate::worklist_walk::WorklistWalk>(ctx, *pat_id, sig_ty.clone());
    }
    // Params beyond the signature (shouldn't happen in well-formed code) get a fresh Var.
    for pat_id in params.iter().skip(sig_param_types.len()) {
        let ty = ctx.table.fresh_var();
        infer_pat::<crate::worklist_walk::WorklistWalk>(ctx, *pat_id, ty);
    }

    if !vlie_inference_context::utils::is_java(ctx) {
        vlie_inference_contract_attribution_kotlin::contracts::preclassify_in_place_closures(ctx);
        vlie_inference_type_attribution::class_facts::assume(ctx);
    }

    // Resolve the declared return expectation for the `return`-value checks.
    ctx.fn_return = lookup_return_expectation(ctx);

    // Set up expected return type context. A Java field's initializer, its
    // body, is in an assignment context whose target is the field's type
    // (JLS 8.3.2), which a poly expression there types against.
    let return_ty = ctx.return_ty.clone();
    let field_ty = java_field_type(ctx);
    let property_ty = property.as_ref().and_then(|property| {
        let ty = property.stored_type_ref().or(property.type_ref.as_ref())?;
        Some(vlie_inference_type_lookup::property_type_inference::signature_type(ctx, property, ty))
    });
    let property_value = property_ty.filter(|_| {
        !accessor
            && property
                .as_ref()
                .is_some_and(|property| property.has_value() && !property.has_delegate)
    });
    let kotlin_target = kotlin_result_target(ctx, property.as_ref());
    let target = field_ty.or(property_value).or(kotlin_target);
    ctx.push_expected(match target {
        Some(target) => Expected::Type(vlie_type_model::InferTy::Resolved(target)),
        None if !vlie_inference_context::utils::is_java(ctx)
            && !kotlin_result_is_written(ctx, property.as_ref()) =>
        {
            Expected::Inferred(return_ty.clone())
        }
        None => Expected::Type(return_ty.clone()),
    });
    // The target of every `return` in the body, on its own stack because a
    // Java block hides the expected type from its statements (`Expr::Block`).
    // A Java `return` value is in an assignment context whose target is the
    // method's *declared* return type (JLS §14.17). `ctx.return_ty` is not
    // that: it is an inference variable unified with each returned value, so
    // it is unbound before the first `return` and afterwards holds whatever
    // that `return` produced.
    let return_target = match &ctx.fn_return {
        vlie_inference_context::context::ReturnExpectation::Value(ty)
            if matches!(ctx.fim().language, vlie_core::Language::Java) =>
        {
            vlie_type_model::InferTy::Resolved(*ty)
        }
        _ => kotlin_target.map_or_else(|| return_ty.clone(), vlie_type_model::InferTy::Resolved),
    };
    ctx.push_return_target(Some(return_target));

    // A parameter's default value has the parameter's type for its target.
    let hir = std::sync::Arc::clone(&ctx.bwsm);
    for &(pat, default) in &hir.body.param_defaults {
        infer_param_default(ctx, pat, default);
    }

    // Infer the body expression (if present).
    if let Some(body_expr) = ctx.bwsm.body.body_expr {
        // K12002: `fun g(): T = null` — a null-literal expression body against a
        // non-null declared return type.
        maybe_emit_null_return(ctx, body_expr);
        let inferred = infer_expr(ctx, body_expr);
        if !vlie_inference_context::utils::is_java(ctx)
            && let Some(expected) = target.or_else(|| {
                (!is_kotlin_block_body(ctx, body_expr))
                    .then(|| kotlin_declared_return_ty(ctx))
                    .flatten()
            })
        {
            vlie_inference_call_selection::unstable_smartcast::settle_for_target(
                ctx, body_expr, expected,
            );
            if ctx.record_lowering_facts {
                ctx.in_progress
                    .assignment_targets
                    .insert(body_expr, expected);
                if let vlie_type_model::InferTy::Resolved(actual) = &inferred
                    && vlie_type_relations::SubtypeChecker::new(ctx.db, ctx.view)
                        .with_sam_rule(ctx.sam_rule())
                        .is_assignable(*actual, expected)
                {
                    ctx.valid_conversions.insert(
                        body_expr,
                        vlie_inference_context::context::ValidConversion {
                            target: expected,
                            constant_narrowing: false,
                        },
                    );
                }
            }
        }
        // K46001: `fun g(): T = platformValue` — a platform-typed expression
        // body against a non-null declared return type.
        if !is_kotlin_block_body(ctx, body_expr) {
            maybe_emit_return_platform_coercion(
                ctx,
                body_expr,
                &inferred,
                ReturnForm::ExpressionBody,
            );
        }
        if let Some(field_ty) = field_ty {
            vlie_inference_invocation_checks::assignment_and_nullability_checks::check_java_assignment(
                ctx,
                body_expr,
                &inferred,
                &vlie_type_model::InferTy::Resolved(field_ty),
            );
        }
        if let Some(declared) = property_value {
            vlie_inference_expressions::property_value_checks::check_value(
                ctx,
                declared,
                body_expr,
                inferred.clone(),
            );
        }
        ctx.table.unify(ctx.db, inferred, return_ty);
    }

    ctx.pop_expected();

    // Phase 2: resolve deferred lambdas (up to 2 passes each), draining any
    // nested deferred lambdas pushed while walking a deferred body.
    let mut visits: FxHashMap<vlie_hir_queries::ExprId<'db>, u8> = FxHashMap::default();
    let mut deferred_order: Vec<vlie_hir_queries::ExprId<'db>> = Vec::new();
    while !ctx.deferred_lambdas.is_empty() {
        let batch = std::mem::take(&mut ctx.deferred_lambdas);
        for deferred_lambda in batch {
            let count = visits.entry(deferred_lambda.expr_id).or_insert_with(|| {
                deferred_order.push(deferred_lambda.expr_id);
                deferred_lambda.visit_count
            });
            if *count < 2 {
                *count += 1;
                ctx.refinements.defer_continuation();
                ctx.refinements.follow_point(deferred_lambda.entry);
                infer_lambda_deferred::<crate::worklist_walk::WorklistWalk>(
                    ctx,
                    deferred_lambda.expr_id,
                );
                ctx.refinements.follow_continuation();
            }
        }
    }
    if !deferred_order.is_empty() {
        let calls = argument_calls(ctx);
        for expr_id in deferred_order {
            // K10006: even after Phase 2, a deferred lambda's own type may
            // never have been unified with a concrete `Function`/SAM type (the
            // enclosing call itself never got fixed, or the lambda really is
            // unreachable from any inferable context). Its parameters were
            // bound to fresh `InferenceTable` vars in `schedule_lambda`'s
            // case C — check each one for zero bounds (never unified, no
            // lower/upper bound) and report per parameter. Case A/B lambdas
            // never defer, so they never reach this check.
            report_unresolved_deferred_params(ctx, &calls, expr_id);
        }
    }
    ctx.pop_return_target();

    // Every lambda is typed for good now, so each is checked once against
    // its target function type.
    if matches!(ctx.fim().language, vlie_core::Language::Java) {
        vlie_inference_invocation_checks::functional_argument_checks::check_java_lambda_congruence(
            ctx,
        );
        vlie_inference_overload_applicability::functional_descriptors::check_java_functional_exprs(
            ctx,
        );
    } else {
        settle_kotlin_lambda_returns(ctx);
        vlie_inference_nullability_kotlin::check_kotlin_lambda_returns(ctx);
    }

    // An annotation's values resolve in the body's scopes, and what is wrong
    // with them is the semantic checks' of element values to report. Run after
    // popping the return target and draining Phase 2 so malformed expressions
    // like `@Ann(return "bad")` or `@Ann({ x -> })` cannot corrupt
    // `ctx.return_ty` or leak into Phase 2.
    let saved_return_ty = std::mem::replace(&mut ctx.return_ty, ctx.table.fresh_var());
    let reported = ctx.in_progress.diagnostics.len();
    for value in hir.body.annotation_arguments() {
        infer_expr(ctx, value);
    }
    ctx.in_progress.diagnostics.truncate(reported);
    ctx.deferred_lambdas.clear();
    ctx.return_ty = saved_return_ty;
}

/// Settle pending unstable smart-cast diagnostics (`K17001`–`K17005`) on each
/// Kotlin lambda or anonymous function's owned value-producing exits (explicit
/// returns resolved to that callable and normal-exit tails, including `try`
/// body and `catch` tails) against that callable's resolved target return type.
/// A `Unit` lambda ignores its normal-exit tail value, while explicit returns
/// and non-`Unit` targets settle only when the declared type fits the target.
fn settle_kotlin_lambda_returns<'db>(ctx: &mut InferenceContext<'db>) {
    if ctx.lambda_value_exits.is_empty()
        || vlie_inference_call_selection::unstable_smartcast::is_settled(ctx)
    {
        return;
    }
    let mut lambdas: Vec<vlie_hir_queries::ExprId<'db>> =
        ctx.lambda_value_exits.keys().copied().collect();
    // Deterministic order independent of FxHashMap iteration order.
    lambdas.sort_by_key(|lambda| lambda.into_raw());
    for lambda in lambdas {
        let Some(exits) = ctx.lambda_value_exits.get(&lambda).cloned() else {
            continue;
        };
        let target = ctx
            .lambda_targets
            .get(&lambda)
            .copied()
            .filter(|t| !t.has_error(ctx.db) && !t.has_infer_var(ctx.db))
            .or_else(|| {
                exits.frame_target.as_ref().and_then(|t| {
                    match ctx.table.shallow_resolve(t.clone()) {
                        InferTy::Resolved(ty)
                            if !ty.has_error(ctx.db) && !ty.has_infer_var(ctx.db) =>
                        {
                            Some(ty)
                        }
                        _ => None,
                    }
                })
            });
        let Some(target) = target else {
            continue;
        };
        let is_unit = vlie_type_views::kotlin_view::is_unit(ctx.db, ctx.view, target);
        for ret_expr in exits.returns {
            vlie_inference_call_selection::unstable_smartcast::settle_for_target(
                ctx, ret_expr, target,
            );
        }
        for tail_expr in exits.tails {
            if is_unit {
                vlie_inference_call_selection::unstable_smartcast::settle_in_any_value(
                    ctx, tail_expr,
                );
            } else {
                vlie_inference_call_selection::unstable_smartcast::settle_for_target(
                    ctx, tail_expr, target,
                );
            }
        }
    }
}

/// Type the default value `default` of the parameter `pat` against the
/// parameter's type, as a local's initializer is typed against the local's.
pub fn infer_param_default<'db>(
    ctx: &mut InferenceContext<'db>,
    pat: vlie_hir_queries::PatId<'db>,
    default: vlie_hir_queries::ExprId<'db>,
) {
    let declared = match &ctx.bwsm.body.pats[pat] {
        vlie_hir_queries::Pat::Bind { binding, .. } => ctx.binding_types.get(binding).cloned(),
        _ => None,
    };
    ctx.push_expected(Expected::of_argument(declared.clone()));
    let value_ty = infer_expr(ctx, default);
    ctx.pop_expected();
    if let Some(InferTy::Resolved(declared)) = declared {
        vlie_inference_expressions::property_value_checks::check_value(
            ctx, declared, default, value_ty,
        );
    }
}

/// K10006 `CannotInferParameterType`: report every parameter of a deferred
/// lambda whose inference variable is still wholly unconstrained after both
/// Phase 2 passes. Kotlin-only: a Java lambda reaching case C at all (rather
/// than case A/B with the target functional-interface type) means the
/// enclosing expression itself already carries its own diagnostic for the
/// missing type context (e.g. `J10004 CannotInferLocalVariableType` for
/// `var v = (x, y) -> x + y`, a poly lambda with no target type) — Java has
/// no per-parameter counterpart to `K10006`, and using the Kotlin code for a
/// Java file would be a diagnostic-catalog mismatch on top of the
/// duplication.
///
/// Conservative: skipped entirely when the lambda is a direct argument of a
/// call on a receiver whose type has an unknown part, or of a call whose
/// callee never resolved (`xs.map { x -> x + 1 }` where `map` itself is an
/// unresolved reference) — that call already carries its own
/// unresolved-reference diagnostic, and the callee's failure, not a genuine
/// inference gap, is why no function/SAM type ever reached the lambda's
/// parameters. Reporting both would double up on one root cause.
///
/// Skipped as well when a call around the lambda, `listOf` of
/// `listOf("" to { a -> })`, has an expected type. kotlinc infers a call's
/// nested argument calls with it, so that type may supply the parameter's,
/// and the walk types each call by itself.
fn report_unresolved_deferred_params<'db>(
    ctx: &mut InferenceContext<'db>,
    calls: &FxHashMap<vlie_hir_queries::ExprId<'db>, vlie_hir_queries::ExprId<'db>>,
    expr_id: vlie_hir_queries::ExprId<'db>,
) {
    if !matches!(
        ctx.fim().language,
        vlie_core::Language::Kotlin | vlie_core::Language::KotlinScript
    ) {
        return;
    }
    let vlie_hir_queries::Expr::Lambda { params, .. } = ctx.bwsm.body.exprs[expr_id].clone() else {
        return;
    };
    let unknown = calls.get(&expr_id).is_some_and(|&call| {
        let on_unknown = matches!(
            ctx.bwsm.body.exprs[call],
            vlie_hir_queries::Expr::Call { receiver: Some(receiver), .. }
                if matches!(ctx.expr_ty(receiver), InferTy::Resolved(ty) if ty.has_error(ctx.db))
        );
        on_unknown || !matches!(ctx.in_progress.call_resolutions.get(call), Some(Some(_)))
    });
    let has_outer_target = std::iter::successors(calls.get(&expr_id), |call| calls.get(call))
        .any(|call| ctx.targeted_calls.contains(call));
    if unknown || has_outer_target {
        return;
    }
    for pat_id in params.iter().copied() {
        let vlie_hir_queries::Pat::Bind { binding, .. } = ctx.bwsm.body.pats[pat_id].clone() else {
            continue;
        };
        let Some(ty) = ctx.binding_types.get(&binding).cloned() else {
            continue;
        };
        let name = ctx.bwsm.body.bindings[binding].name.clone();
        // A destructuring lambda parameter (`{ (a, b) -> ... }`) lowers to a
        // synthetic `$destructuredN` binding (see `lower_kt_lambda_param`) —
        // never a name the source actually spells, so it must not leak into a
        // user-facing message. Its individual components (`a`, `b`) are
        // themselves plain `Stmt::Let` bindings, not lambda parameters, so
        // they are out of this check's scope entirely.
        if name.starts_with('$') {
            continue;
        }
        let range = ctx.pat_range(pat_id);
        // A parameter the parser made up in recovery has no text.
        if ctx.table.is_wholly_unconstrained(&ty) && !range.is_empty() {
            ctx.in_progress
                .diagnostics
                .push(vlie_diagnostics::Diagnostic::with_args(
                    vlie_diagnostics::DiagnosticKind::KCannotInferParameterType,
                    range,
                    [name],
                ));
        }
    }
}

/// The call each call argument of the body belongs to, an annotated argument
/// with the expression it annotates. HIR bodies carry no parent pointers.
fn argument_calls<'db>(
    ctx: &InferenceContext<'db>,
) -> FxHashMap<vlie_hir_queries::ExprId<'db>, vlie_hir_queries::ExprId<'db>> {
    let mut calls = FxHashMap::default();
    for (call, expr) in ctx.bwsm.body.exprs.iter() {
        if let vlie_hir_queries::Expr::Call { args, .. } = expr {
            for &argument in args {
                let mut argument = argument;
                calls.insert(argument, call);
                while let vlie_hir_queries::Expr::Annotated { expr, .. } =
                    &ctx.bwsm.body.exprs[argument]
                {
                    argument = *expr;
                    calls.insert(argument, call);
                }
            }
        }
    }
    calls
}
