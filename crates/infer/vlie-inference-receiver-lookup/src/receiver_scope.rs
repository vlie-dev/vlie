// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Finds the enclosing, lexical and qualified receivers available at an expression.

use vlie_hir_queries::{Expr, ExprId, FunctionLoc, PropertyReceiver, ScopeIdx};
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TypeId;
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use vlie_inference_context::context::{InferenceContext, LambdaReceiver};

use vlie_declaration_types::FieldScope;

/// The class that the Kotlin receiver `receiver_expr` is the name of, where
/// that name gives no instance of it. A class's name reaches the class's static
/// members and its companion object ([`companion_value`]), never an instance
/// member; an `object`'s name is its instance.
pub fn class_qualifier<'db>(
    ctx: &InferenceContext<'db>,
    receiver_expr: ExprId<'db>,
) -> Option<TypeId<'db>> {
    use vlie_declaration_types::DeclKind;
    let class = ctx.in_progress.type_name(receiver_expr)?;
    if vlie_inference_context::utils::is_java(ctx)
        || class.is(ctx.db, vlie_salsa::WellKnownType::KotlinUnit)
    {
        return None;
    }
    (!matches!(
        ctx.type_decl(class).kind(ctx.db),
        DeclKind::Object | DeclKind::CompanionObject
    ))
    .then_some(class)
}

/// The companion object that the name of `class` stands for as a receiver.
pub fn companion_value<'db>(ctx: &InferenceContext<'db>, class: TypeId<'db>) -> Option<Type<'db>> {
    let companion = vlie_declaration_index::companion_type_id_in(ctx.db, ctx.view, class)?;
    Some(vlie_type_hierarchy::supertypes::erased_class_type(
        ctx.db,
        ctx.view,
        companion,
        Nullability::NotNull,
    ))
}

/// The function literals around `expr` that have a receiver, innermost first,
/// each paired with its `ScopeKind::Lambda` scope.
pub fn enclosing_receivers<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> Vec<(ScopeIdx<'db>, LambdaReceiver<'db>)> {
    if ctx.lambda_receiver_scopes.is_empty() {
        return Vec::new();
    }
    let scopes = &ctx.bwsm.scopes;
    let at = scopes.expr_scopes.get(&expr).copied();
    at.into_iter()
        .flat_map(|at| scopes.lambda_scopes(at))
        .filter_map(|scope| {
            ctx.lambda_receiver_scopes
                .get(&scope)
                .copied()
                .map(|literal| (scope, literal))
        })
        .collect()
}

/// The class that declares the member `name`, when it or a class around it
/// has type parameters. A file's facade has none.
pub fn generic_owner<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
) -> Option<TypeId<'db>> {
    let (ResolvedName::Member { owner, .. }
    | ResolvedName::Extension {
        receiver: owner, ..
    }) = *name
    else {
        return None;
    };
    vlie_declarations_kotlin::class_and_enclosing(ctx.db, owner)
        .into_iter()
        .any(|class| !vlie_hir_queries::class_type_params(ctx.db, ctx.view, class).is_empty())
        .then_some(owner)
}

/// The implicit receivers at `expr`, innermost first, in exact lexical order.
/// Empty at a file's scope.
pub fn implicit_receivers<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> Vec<Type<'db>> {
    crate::lexical_receiver_tower::lexical_receivers(ctx, expr)
        .into_iter()
        .map(|receiver| receiver.ty)
        .collect()
}

/// `scope` as it applies to a receiver of type `receiver`: a Kotlin companion
/// object is a value, also where a class's name stands for it, so it gives no
/// static field.
pub fn narrow_field_scope<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    scope: FieldScope,
) -> FieldScope {
    let companion = matches!(
        receiver.kind(ctx.db),
        TypeKind::Applied { base, .. }
            if ctx.type_decl(*base).kind(ctx.db) == vlie_declaration_types::DeclKind::CompanionObject
    );
    if companion && !vlie_inference_context::utils::is_java(ctx) {
        FieldScope::InstanceOnly
    } else {
        scope
    }
}

/// The outermost item-tree declared function or property enclosing `ctx.func`.
pub fn outermost_function<'db>(ctx: &InferenceContext<'db>) -> FunctionLoc<'db> {
    let mut func = ctx.func;
    while func.inner_class(ctx.db).is_some() {
        func = vlie_hir_queries::declaring_function(ctx.db, func);
    }
    func
}

/// Give the unqualified `super` at `receiver` the type of the supertype
/// whose member `name` the access through it reaches: a method that takes
/// `arity` arguments, or a property when that is `None`. One of
/// [`vlie_type_overrides::super_members::kotlin_super_candidates`] is that supertype, and none leaves the
/// first supertype of all. Two or more make the access ambiguous, which
/// reaches no member: `super` then has the error type, so nothing is said of
/// a member picked at random.
pub fn select_super<'db>(
    ctx: &mut InferenceContext<'db>,
    receiver: ExprId<'db>,
    name: &str,
    arity: Option<usize>,
) {
    if vlie_inference_context::utils::is_java(ctx)
        || !matches!(
            ctx.bwsm.body.exprs[receiver],
            Expr::Super {
                supertype: None,
                ..
            }
        )
    {
        return;
    }
    let InferTy::Resolved(ty) = ctx.expr_ty(receiver) else {
        return;
    };
    let lone = [ty];
    let direct: &[Type<'db>] = match ty.kind(ctx.db) {
        TypeKind::Intersection(direct) => direct,
        TypeKind::Applied { .. } => &lone,
        _ => return,
    };
    let class_of = |t: Type<'db>| match t.kind(ctx.db) {
        TypeKind::Applied { base, .. } => Some(*base),
        _ => None,
    };
    let classes: Vec<_> = direct.iter().filter_map(|&t| class_of(t)).collect();
    let access = arity.map_or(
        vlie_type_overrides::super_members::SuperAccess::Property,
        |arguments| vlie_type_overrides::super_members::SuperAccess::Call { arguments },
    );
    let name = vlie_item_tree::Name::new(name);
    let selected = match vlie_type_overrides::super_members::kotlin_super_candidates(
        ctx.db, ctx.view, &classes, &name, access,
    )[..]
    {
        [] => direct.first().copied().map(InferTy::Resolved),
        [class] => Some(InferTy::Resolved(
            direct
                .iter()
                .copied()
                .find(|&t| class_of(t) == Some(class))
                // A candidate that is no direct supertype is `Any`.
                .unwrap_or_else(|| vlie_type_views::kotlin_view::top_class(ctx.db, ctx.view)),
        )),
        _ => Some(ctx.error_ty()),
    };
    if let Some(selected) = selected {
        ctx.in_progress.record_expr(receiver, selected);
    }
}

// --- merged from vlie-inference-type-attribution/java-func/java-call receivers ---

/// The class that the call `expr_id` is written through the name of, where
/// `receiver`, the type of its receiver, is that class
/// ([`class_qualifier`]).
pub fn call_class_qualifier<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: Type<'db>,
) -> Option<TypeId<'db>> {
    let Expr::Call {
        receiver: Some(written),
        ..
    } = ctx.bwsm.body.exprs[expr_id]
    else {
        return None;
    };
    let TypeKind::Applied { base, .. } = receiver.kind(ctx.db) else {
        return None;
    };
    class_qualifier(ctx, written).filter(|class| class == base)
}

/// The companion objects whose members the body of a class of type `class`
/// has: its own, then those of its superclasses.
pub fn companions_of<'db>(ctx: &InferenceContext<'db>, class: Type<'db>) -> Vec<Type<'db>> {
    let supertypes =
        vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, class);
    std::iter::once(&class)
        .chain(supertypes.iter())
        .filter_map(|ty| match ty.kind(ctx.db) {
            TypeKind::Applied { base, .. } => {
                vlie_declaration_index::companion_type_id_in(ctx.db, ctx.view, *base)
            }
            _ => None,
        })
        .map(|companion| vlie_inference_context::utils::identity_class_type(ctx, companion))
        .collect()
}

/// Whether the body belongs to a class. At a file's scope no class gives
/// `this`, and the type the enclosing one would have is `Object`.
pub fn is_in_class(ctx: &InferenceContext<'_>) -> bool {
    ctx.func.inner_class(ctx.db).is_some()
        || vlie_inference_context::utils::enclosing_owner_type_id(ctx).is_some()
}

/// Whether `this@label` names the receiver of the function literal
/// `lambda`: the label it is written under, or the name of the function it
/// is an argument of.
pub fn is_labeled<'db>(ctx: &InferenceContext<'db>, lambda: ExprId<'db>, label: &str) -> bool {
    match crate::callback_signatures::lambda_label(ctx, lambda) {
        Some(written) => ctx.bwsm.body.labels[written].name == label,
        None => ctx
            .implicit_lambda_labels
            .get(&lambda)
            .is_some_and(|function| function == label),
    }
}

/// The class type through which a receiver of type `ty` has the members of
/// `owner`, a class it is or inherits from.
pub fn class_with_members_of<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
    owner: TypeId<'db>,
) -> Option<Type<'db>> {
    member_classes(ctx, ty).into_iter().find(|class| {
        let is_owner = |ty: &Type<'db>| matches!(ty.kind(ctx.db), TypeKind::Applied { base, .. } if *base == owner);
        is_owner(class)
            || vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, *class)
                .iter()
                .any(is_owner)
    })
}

/// The declared enclosing classes of `ctx.func` that are in scope as implicit
/// receivers in Kotlin, innermost first:
/// - Instance receivers stay in scope across `inner` classes and stop after the
///   first non-`inner` class.
/// - Enclosing `object` and `companion object` declarations are singletons, so
///   they remain in scope even outside a non-`inner` nested class (without
///   re-opening an ordinary class enclosing the object).
/// - When `include_companions` is `true`, each enclosing class's companion
///   object is yielded immediately after that class (even if the class's own
///   instance is not in scope).
pub fn declared_kotlin_enclosing_receivers<'db>(
    ctx: &InferenceContext<'db>,
    include_companions: bool,
) -> Vec<Type<'db>> {
    let mut out = Vec::new();
    let mut seen: rustc_hash::FxHashSet<TypeId<'db>> = rustc_hash::FxHashSet::default();
    let mut push = |ty: Type<'db>| {
        if let TypeKind::Applied { base, .. } = ty.kind(ctx.db)
            && seen.insert(*base)
        {
            out.push(ty);
        }
    };
    let mut has_instance = true;
    for class in vlie_inference_context::utils::declared_enclosing_classes(ctx) {
        let (is_inner, is_object) = match class.kind(ctx.db) {
            TypeKind::Applied { base, .. } => {
                let decl = ctx.type_decl(*base);
                (
                    decl.modifiers(ctx.db)
                        .contains(vlie_item_tree::Modifiers::INNER),
                    matches!(
                        decl.kind(ctx.db),
                        vlie_declaration_types::DeclKind::Object
                            | vlie_declaration_types::DeclKind::CompanionObject
                    ),
                )
            }
            _ => (false, false),
        };
        if has_instance || is_object {
            push(class);
        }
        if has_instance {
            has_instance = is_inner;
        }
        if include_companions {
            for companion in companions_of(ctx, class) {
                push(companion);
            }
        }
    }
    out
}

/// The enclosing class instance receivers in scope for `ctx.func` in Kotlin,
/// innermost first: local/anonymous classes enclosing the body, then declared
/// enclosing classes stopping ordinary instances at the first non-`inner`
/// nested class while keeping enclosing `object` / `companion object`
/// receivers in scope.
pub fn enclosing_instance_classes<'db>(ctx: &InferenceContext<'db>) -> Vec<Type<'db>> {
    let mut out = Vec::new();
    if !is_in_class(ctx) {
        return out;
    }
    if ctx.func.inner_class(ctx.db).is_some() {
        out.push(vlie_inference_context::utils::enclosing_class_type_with_identity_args(ctx));
        let mut func = ctx.func;
        while func.inner_class(ctx.db).is_some() {
            func = vlie_hir_queries::declaring_function(ctx.db, func);
            if let Some(ty) = vlie_inference_context::utils::inner_class_type(ctx, func) {
                out.push(ty);
            }
        }
    }
    out.extend(declared_kotlin_enclosing_receivers(ctx, false));
    out
}

/// The enclosing class and companion receivers of `ctx.func` in Kotlin,
/// innermost first: local/anonymous classes with their companions, then
/// declared enclosing classes stopping ordinary instance receivers at the first
/// non-`inner` class while keeping enclosing `object` / `companion object`
/// receivers and outer companion objects once without duplicating the current
/// companion.
pub fn kotlin_enclosing_class_and_companion_receivers<'db>(
    ctx: &InferenceContext<'db>,
) -> Vec<Type<'db>> {
    let mut out = Vec::new();
    let mut seen: rustc_hash::FxHashSet<TypeId<'db>> = rustc_hash::FxHashSet::default();
    let mut push_unique = |ty: Type<'db>| {
        if let TypeKind::Applied { base, .. } = ty.kind(ctx.db)
            && seen.insert(*base)
        {
            out.push(ty);
        }
    };
    if !is_in_class(ctx) {
        return out;
    }
    if ctx.func.inner_class(ctx.db).is_some() {
        let first = vlie_inference_context::utils::enclosing_class_type_with_identity_args(ctx);
        push_unique(first);
        for comp in companions_of(ctx, first) {
            push_unique(comp);
        }
        let mut func = ctx.func;
        while func.inner_class(ctx.db).is_some() {
            func = vlie_hir_queries::declaring_function(ctx.db, func);
            if let Some(ty) = vlie_inference_context::utils::inner_class_type(ctx, func) {
                push_unique(ty);
                for comp in companions_of(ctx, ty) {
                    push_unique(comp);
                }
            }
        }
    }
    for class in declared_kotlin_enclosing_receivers(ctx, true) {
        push_unique(class);
    }
    out
}

/// The class types whose members a receiver of type `ty` has. Kotlin
/// member selection and extension applicability read the same bounds, including
/// the member scope of a platform type's lower bound.
pub fn member_classes<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> Vec<Type<'db>> {
    if vlie_type_views::kotlin_view::is_kotlin(ctx.view) {
        let ty = ctx.pcla.receiver_lookup_type(ctx.db, ty);
        return crate::receiver_bounds::receiver_bound_classes(ctx, ty)
            .into_classes()
            .into_vec();
    }
    match ty.kind(ctx.db) {
        TypeKind::TypeParam { owner, index } => {
            crate::call_site::type_param_member_bounds(ctx, *owner, *index)
        }
        TypeKind::Intersection(parts) => parts
            .iter()
            .flat_map(|part| member_classes(ctx, *part))
            .collect(),
        _ => vec![ty],
    }
}

/// The class types whose members the body reads without a receiver, innermost
/// first, the function literals' apart: those of the extension it belongs
/// to, of the enclosing classes and of the receivers around them.
pub fn body_receivers<'db>(ctx: &InferenceContext<'db>) -> Vec<Type<'db>> {
    let classes = if vlie_inference_context::utils::is_java(ctx) {
        vlie_inference_context::utils::implicit_receiver_candidates(ctx)
    } else {
        kotlin_enclosing_class_and_companion_receivers(ctx)
    };
    extension_type(ctx, None)
        .into_iter()
        .chain(classes)
        .chain(
            receivers_around_class(ctx)
                .into_iter()
                .map(|around| around.ty),
        )
        .flat_map(|receiver| member_classes(ctx, receiver))
        .collect()
}

/// The receiver of the extension the item tree declares that holds the body
/// under inference, with its identity.
pub fn declared_extension<'db>(
    ctx: &InferenceContext<'db>,
) -> Option<crate::lexical_receiver_tower::ScopedReceiver<'db>> {
    declared_extension_type(ctx, None).map(|ty| {
        let from_body_scope = ctx.func.inner_class(ctx.db).is_some();
        crate::lexical_receiver_tower::ScopedReceiver {
            id: PropertyReceiver::Extension(outermost_function(ctx)),
            ty,
            // `vlie-name-resolution` searches the receiver of the body's own function.
            resolves_members: from_body_scope,
            from_body_scope,
            smart_cast: false,
        }
    })
}

/// The receiver type of the extension the item tree declares that holds the
/// body under inference.
pub fn declared_extension_type<'db>(
    ctx: &InferenceContext<'db>,
    label: Option<&str>,
) -> Option<Type<'db>> {
    let file = ctx.db.lookup_file(ctx.func.file(ctx.db))?;
    let tree = ctx.declarations(file);
    let (name, receiver) = match ctx.func.function_item(ctx.db, tree) {
        Some(function) => (&function.name, &function.receiver_type),
        None => {
            let property = ctx.func.property_item(ctx.db, tree)?;
            (&property.name, &property.receiver_type)
        }
    };
    if label.is_some_and(|label| name.as_str() != label) {
        return None;
    }
    let ty = receiver.as_ref()?;
    Some(vlie_inference_context::walk_query_hooks::resolve_type_ref_in_body_scope(ctx, ty, None))
}

/// An extension binds bare `this` and `this@name` to its receiver, in its
/// body or, for a property, in its accessors'. In a member of a class the
/// extension's body declares, only the label reaches the receiver.
pub fn extension_type<'db>(ctx: &InferenceContext<'db>, label: Option<&str>) -> Option<Type<'db>> {
    if ctx.func.inner_class(ctx.db).is_some() {
        let own = inner_extension_type(ctx, label);
        if own.is_some() || label.is_none() {
            return own;
        }
    }
    declared_extension_type(ctx, label)
}

/// The receiver of the extension that is a member of a class declared in a
/// body and that the body under inference belongs to.
pub fn inner_extension_type<'db>(
    ctx: &InferenceContext<'db>,
    label: Option<&str>,
) -> Option<Type<'db>> {
    inner_extension_type_of(ctx, ctx.func, label)
}

/// The receiver of the extension that is a member of a class declared in a
/// body and that `func` belongs to.
pub fn inner_extension_type_of<'db>(
    ctx: &InferenceContext<'db>,
    func: FunctionLoc<'db>,
    label: Option<&str>,
) -> Option<Type<'db>> {
    let (name, receiver) = match vlie_hir_queries::anonymous_method_item(ctx.db, func) {
        Some(method) => (method.name, method.receiver_type),
        None => {
            let property = vlie_hir_queries::inner_property_item(ctx.db, func)?;
            (property.name, property.receiver_type)
        }
    };
    if label.is_some_and(|label| name.as_str() != label) {
        return None;
    }
    Some(
        vlie_inference_context::walk_query_hooks::resolve_type_ref_in_body_scope(
            ctx, &receiver?, None,
        ),
    )
}

/// The type of Kotlin's `super`, `super@Outer`, `super<I>` and
/// `super<I>@Outer`: the supertype of the labeled class, or of the innermost
/// one, that the brackets name. Without brackets it is the class's one
/// direct supertype, or all of them as an intersection that
/// [`select_super`] picks from. `None` when the label names no enclosing
/// class or the brackets none of its supertypes.
pub fn kotlin_super<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    label: Option<&str>,
    supertype: Option<&vlie_item_tree::TypeRef>,
) -> Option<Type<'db>> {
    let class = match label {
        None => {
            if !is_in_class(ctx) {
                return None;
            }
            vlie_inference_context::utils::enclosing_class_type_with_identity_args(ctx)
        }
        Some(label) => labeled_class(ctx, label)?,
    };
    let supertypes =
        vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, class);
    let TypeKind::Applied { base, .. } = class.kind(ctx.db) else {
        return None;
    };
    let direct: Box<[Type<'db>]> =
        vlie_type_hierarchy::supertypes::direct_supertypes(ctx.db, ctx.view, *base)
            .into_iter()
            .filter_map(|direct| {
                supertypes
                .iter()
                .find(
                    |s| matches!(s.kind(ctx.db), TypeKind::Applied { base, .. } if *base == direct),
                )
                .copied()
            })
            .collect();
    let Some(supertype) = supertype else {
        return Some(match *direct {
            [] => vlie_type_views::kotlin_view::top_class(ctx.db, ctx.view),
            [only] => only,
            _ => Type::new(ctx.db, TypeKind::Intersection(direct), Nullability::NotNull),
        });
    };
    let named = vlie_inference_context::walk_query_hooks::resolve_type_ref_in_body_scope(
        ctx,
        supertype,
        ctx.expr_position(expr_id),
    );
    let TypeKind::Applied { base: wanted, .. } = named.kind(ctx.db) else {
        return None;
    };
    if let Some(&found) = direct
        .iter()
        .find(|s| matches!(s.kind(ctx.db), TypeKind::Applied { base, .. } if base == wanted))
    {
        return Some(found);
    }
    let top = vlie_type_views::kotlin_view::top_class(ctx.db, ctx.view);
    let is_top = matches!(top.kind(ctx.db), TypeKind::Applied { base, .. } if base == wanted);
    if is_top
        && !direct.iter().any(|s| {
            matches!(
                s.kind(ctx.db),
                TypeKind::Applied { base, .. }
                    if ctx.type_decl(*base).kind(ctx.db) == vlie_declaration_types::DeclKind::Class
            )
        })
    {
        return Some(top);
    }
    None
}

/// Keep receiver identity separate from type. In `class C { fun C.f() }`,
/// `this@C` and `this@f` have equal types but can refer to different objects,
/// and two nested `with(a) { with(b) { ... } }` lambdas of one class carry
/// distinct lambda-scope identities.
pub fn kotlin_this<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    label: Option<&str>,
) -> Option<(PropertyReceiver<'db>, Type<'db>)> {
    if let Some((scope, literal)) = enclosing_receivers(ctx, expr)
        .into_iter()
        .find(|(_, literal)| label.is_none_or(|label| is_labeled(ctx, literal.lambda, label)))
    {
        return Some((
            PropertyReceiver::Lambda {
                owner: ctx.func,
                scope,
            },
            literal.ty,
        ));
    }
    if ctx.func.inner_class(ctx.db).is_some()
        && let Some(ty) = inner_extension_type(ctx, label)
    {
        return Some((PropertyReceiver::Extension(ctx.func), ty));
    }
    if let Some(label) = label {
        if let Some(found) = labeled_receiver_around_class(ctx, label) {
            return Some(found);
        }
        if let Some(ty) = declared_extension_type(ctx, Some(label)) {
            return Some((PropertyReceiver::Extension(outermost_function(ctx)), ty));
        }
        let ty = labeled_class(ctx, label)?;
        let TypeKind::Applied { base, .. } = ty.kind(ctx.db) else {
            return None;
        };
        return Some((PropertyReceiver::Dispatch(*base), ty));
    }
    if ctx.func.inner_class(ctx.db).is_none()
        && let Some(ty) = declared_extension_type(ctx, None)
    {
        return Some((PropertyReceiver::Extension(ctx.func), ty));
    }
    let ty = is_in_class(ctx)
        .then(|| vlie_inference_context::utils::enclosing_class_type_with_identity_args(ctx))?;
    let TypeKind::Applied { base, .. } = ty.kind(ctx.db) else {
        return None;
    };
    // Arguments of a constructor delegation run before this dispatch
    // receiver is initialized. A bare `this` first names another receiver
    // in the lexical tower, including a companion or an enclosing instance.
    // Keep the uninitialized receiver as recovery when none is available.
    if initializing_receiver(ctx, expr).is_some()
        && let Some(receiver) = crate::lexical_receiver_tower::lexical_receivers(ctx, expr)
            .into_iter()
            .find(|receiver| receiver.id != PropertyReceiver::Dispatch(*base))
    {
        return Some((receiver.id, receiver.ty));
    }
    Some((PropertyReceiver::Dispatch(*base), ty))
}

/// The class instance whose constructor delegation arguments are being
/// evaluated at `expr`. Its dispatch receiver is unavailable to ordinary
/// Kotlin receiver lookup, but can supply a recovery binding.
pub fn initializing_receiver<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> Option<TypeId<'db>> {
    let in_delegation = ctx
        .bwsm
        .body
        .constructor_delegations
        .iter()
        .any(|(call, _)| {
            ctx.bwsm
                .source_map
                .expr_source(*call)
                .and_then(Option::as_ref)
                .is_some_and(|ptr| {
                    matches!(
                        ptr.kind(),
                        vlie_syntax_kind::SyntaxKind::KT_DELEGATION_SPECIFIER
                            | vlie_syntax_kind::SyntaxKind::KT_CONSTRUCTOR_DELEGATION_CALL
                    ) && ctx.encloses(*call, expr)
                })
        });
    if !in_delegation {
        return None;
    }
    vlie_inference_context::utils::innermost_class(ctx)
}

/// The enclosing class that `label` names.
pub fn labeled_class<'db>(ctx: &InferenceContext<'db>, label: &str) -> Option<Type<'db>> {
    enclosing_instance_classes(ctx).into_iter().find(|ty| {
        matches!(ty.kind(ctx.db), TypeKind::Applied { base, .. }
            if base.fqn(ctx.db).class_path.last().is_some_and(|name| name.as_str() == label))
    })
}

/// The labeled receiver around a local or anonymous class that `ctx.func`
/// belongs to, walking outward in lexical innermost-first order through each
/// enclosing inner class and the function literals around its declaration.
/// Each lambda scope's label is read in O(1) from `InferenceResult`.
pub fn labeled_receiver_around_class<'db>(
    ctx: &InferenceContext<'db>,
    label: &str,
) -> Option<(PropertyReceiver<'db>, Type<'db>)> {
    let mut inner = ctx.func;
    while let Some(site) = vlie_name_resolution::capture_site(ctx.db, inner) {
        if let Some(ty) = vlie_inference_context::utils::inner_class_type(ctx, inner)
            && let TypeKind::Applied { base, .. } = ty.kind(ctx.db)
            && base
                .fqn(ctx.db)
                .class_path
                .last()
                .is_some_and(|name| name.as_str() == label)
        {
            return Some((PropertyReceiver::Dispatch(*base), ty));
        }
        let live = ctx.live_pcla_ancestors.get(&site.owner);
        let inferred = live.is_none().then(|| {
            vlie_inference_interface::body_inference_hooks::inference_cyclic(ctx.db, site.owner)
        });
        for scope in site.body.scopes.lambda_scopes(site.scope) {
            let receiver = live
                .and_then(|frame| frame.receivers.get(&scope))
                .map(|entry| (entry.ty, entry.label.as_deref()))
                .or_else(|| inferred.as_ref()?.lambda_receiver_with_label(scope));
            if let Some((ty, Some(recv_label))) = receiver
                && recv_label == label
            {
                return Some((
                    PropertyReceiver::Lambda {
                        owner: site.owner,
                        scope,
                    },
                    ty,
                ));
            }
        }
        if site.owner.inner_class(ctx.db).is_some()
            && let Some(ty) = inner_extension_type_of(ctx, site.owner, Some(label))
        {
            return Some((PropertyReceiver::Extension(site.owner), ty));
        }
        inner = site.owner;
    }
    None
}

/// The receivers around the class a body declares that the body under
/// inference is a member of, innermost first: those of the function literals
/// its declaration stands in and of the extension the outermost body is.
pub fn receivers_around_class<'db>(
    ctx: &InferenceContext<'db>,
) -> Vec<crate::lexical_receiver_tower::ScopedReceiver<'db>> {
    let mut receivers = Vec::new();
    let mut inner = ctx.func;
    while let Some(site) = vlie_name_resolution::capture_site(ctx.db, inner) {
        receivers.extend(crate::lexical_receiver_tower::literals_around_class(
            ctx, &site,
        ));
        inner = site.owner;
    }
    if ctx.func.inner_class(ctx.db).is_some() {
        receivers.extend(declared_extension(ctx));
    }
    receivers
}
