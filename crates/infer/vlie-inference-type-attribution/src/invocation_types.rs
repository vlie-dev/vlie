// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Provides invocation receiver, argument and resolution types used by the body walk.

use rustc_hash::FxHashSet;
use vlie_hir_queries::{Expr, ExprId};
use vlie_name_resolution::{ConventionName, ResolvedName};
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_type_model::{InferTy, InferVarFlavour, InferVarId, Nullability, Type, TypeArg, TypeKind};

use vlie_inference_constraints::BoundKind;
use vlie_inference_context::context::{InferenceContext, resolve_type_ref_impl};
use vlie_type_relations::SubtypeChecker;

/// The classes the declared bounds of the type variable `owner`'s `index`-th
/// name (`declared_bounds::type_param_bound_classes`).
use vlie_inference_context::utils::called_member;
use vlie_inference_context::utils::owner_is_java;
use vlie_inference_receiver_lookup::call_site::CreationConstructors;
use vlie_inference_receiver_lookup::call_site::ReceiverClasses;
use vlie_inference_receiver_lookup::call_site::displayable_type_or_erased;
use vlie_inference_receiver_lookup::call_site::exprs_in_subtree;
use vlie_inference_receiver_lookup::call_site::invocation_is_unchecked;
use vlie_inference_receiver_lookup::call_site::is_kotlin_inner_class;
use vlie_inference_receiver_lookup::call_site::is_local_function_declaration;
use vlie_inference_receiver_lookup::call_site::is_reference_conditional;
use vlie_inference_receiver_lookup::call_site::local_function;
use vlie_inference_receiver_lookup::call_site::report_abstract_super_call;
use vlie_inference_receiver_lookup::call_site::resolves_to_non_generic_method;
use vlie_inference_receiver_lookup::call_site::reverse_bound;
use vlie_inference_receiver_lookup::call_site::type_arg_inner;

/// The receiver type a candidate callee declares: `None` for a function that
/// is no extension, and for an extension the classes its receiver has to be:
/// the one it names or those that bound the type parameter it names, and none
/// when that has no class.
pub enum ExtensionReceiver<'db> {
    /// A function supplied by a library or builtin declaration.
    Library(Option<ReceiverClasses<'db>>),
    /// A function or method a source file declares.
    Source(Option<ReceiverClasses<'db>>),
    /// A value, or a declaration no source or class file gives.
    NotAFunction,
}

/// One search for what a call means. A Kotlin call with an argument under an
/// unstable smart cast has two, and any other call the final one alone.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Pass {
    /// The arguments have their declared types. A declaration that doesn't
    /// take them is no answer, because the final pass asks it again.
    Declared,
    /// The arguments have the types their smart casts give, and a call that
    /// nothing takes is answered by the best effort.
    Final,
}

impl Pass {
    /// Whether this pass recovers through a declaration that doesn't take the
    /// arguments.
    pub fn fallback(
        self,
    ) -> vlie_inference_receiver_lookup::kotlin_member_signatures::ArityFallback {
        match self {
            Pass::Declared => {
                vlie_inference_receiver_lookup::kotlin_member_signatures::ArityFallback::Refused
            }
            Pass::Final => {
                vlie_inference_receiver_lookup::kotlin_member_signatures::ArityFallback::Allowed
            }
        }
    }
}

/// How the type argument of a type bounds a variable inside the argument of
/// the same type parameter of another, where `target` is the argument of the
/// type that takes the other's values, the parameter's class declares it with
/// the variance `declared`, and the types are in `relation` (Kotlin
/// specification, "Type containment"). An invariant argument is equal to the
/// other, and a contravariant one bounds it from the other side.
pub fn argument_relation(
    relation: BoundKind,
    declared: Option<vlie_item_tree::Variance>,
    target: &TypeArg<'_>,
) -> BoundKind {
    use vlie_item_tree::Variance;
    match (target, declared) {
        (TypeArg::Covariant(_), _) | (TypeArg::Invariant(_), Some(Variance::Covariant)) => relation,
        (TypeArg::Contravariant(_), _) | (TypeArg::Invariant(_), Some(Variance::Contravariant)) => {
            reverse_bound(relation)
        }
        _ => BoundKind::Equal,
    }
}

/// K06017: check the resolved callee `best` for an ambiguous `context(...)`
/// argument. Reads the callee's declared context parameters (if any) from the
/// item tree, resolves each one's type, and — for each required type — counts
/// how many of the *enclosing* context parameters (the function/method
/// currently under inference; see `crate::member_type_projection::enclosing_context_params`)
/// are subtypes of it. Zero enclosing context parameters, or a callee with no
/// `context(...)` clause, is a silent no-op (respectively: not this card's
/// concern, and nothing to check). More than one match for any single required
/// type reports the diagnostic once and stops — one ambiguous requirement is
/// enough to flag the call.
pub fn check_ambiguous_context_argument<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    callee_context_params: &[Type<'db>],
) {
    if callee_context_params.is_empty() {
        return;
    }

    let enclosing = crate::member_type_projection::enclosing_context_params(ctx);
    if enclosing.is_empty() {
        return;
    }
    let enclosing_tys: Vec<Type<'db>> = enclosing
        .iter()
        .map(|p| resolve_type_ref_impl(ctx.db, ctx.fim(), &p.type_ref))
        .collect();

    let mut checker = SubtypeChecker::new(ctx.db, ctx.view);
    for &required_ty in callee_context_params {
        if matches!(required_ty.kind(ctx.db), TypeKind::Error) {
            continue;
        }
        let match_count = enclosing_tys
            .iter()
            .filter(|t| {
                !matches!(t.kind(ctx.db), TypeKind::Error) && checker.is_subtype(**t, required_ty)
            })
            .count();
        if match_count > 1 {
            ctx.in_progress
                .diagnostics
                .push(vlie_diagnostics::Diagnostic::new(
                    vlie_diagnostics::DiagnosticKind::KAmbiguousContextArgument,
                    ctx.expr_diagnostic_range(expr_id),
                ));
            return;
        }
    }
}

/// The object or companion that can answer a call of a classifier's name.
pub fn classifier_invoke_receiver<'db>(
    ctx: &InferenceContext<'db>,
    class: TypeId<'db>,
) -> Option<Type<'db>> {
    let kind = vlie_hir_queries::local_class_item(ctx.db, class)
        .as_ref()
        .map_or_else(
            || ctx.type_decl(class).kind(ctx.db),
            |class| class.kind.into(),
        );
    let callable = match kind {
        vlie_declaration_types::DeclKind::Object
        | vlie_declaration_types::DeclKind::CompanionObject => class,
        _ => vlie_declaration_index::companion_type_id_in(ctx.db, ctx.view, class)?,
    };
    Some(crate::member_type_projection::identity_class_type(
        ctx, callable,
    ))
}

/// [`reference_conditional_arms`] for a caller that can't resolve a type
/// still being inferred: an operand whose type isn't resolved yet makes it
/// `None`.
pub fn conditional_operand_types<'db>(
    ctx: &InferenceContext<'db>,
    arg: ExprId<'db>,
) -> Option<Vec<(ExprId<'db>, Type<'db>)>> {
    if !matches!(ctx.bwsm.body.exprs[arg], Expr::If { .. }) {
        return None;
    }
    let mut leaves = Vec::new();
    let mut stack = vec![arg];
    while let Some(e) = stack.pop() {
        match ctx.bwsm.body.exprs[e] {
            Expr::If {
                then_branch,
                else_branch: Some(else_branch),
                ..
            } => {
                stack.push(else_branch);
                stack.push(then_branch);
            }
            Expr::If { .. } => return None,
            _ => match ctx.expr_ty(e) {
                InferTy::Resolved(ty)
                    if !ty.has_error(ctx.db) || ctx.nested_calls.contains_key(&e) =>
                {
                    leaves.push((e, ty));
                }
                // A literal's type is its default one, known whatever the
                // inference still open (JLS 15.8.1).
                literal @ (InferTy::IntLiteral
                | InferTy::LongLiteral
                | InferTy::FloatLiteral
                | InferTy::DoubleLiteral) => {
                    leaves.push((
                        e,
                        vlie_inference_receiver_lookup::overload_inputs::arg_type(ctx, &literal),
                    ));
                }
                _ => return None,
            },
        }
    }
    is_reference_conditional(ctx, &leaves).then_some(leaves)
}

/// Each argument's type as a diamond's selection reads it.
pub fn diamond_arg_types<'db>(ctx: &InferenceContext<'db>, args: &[ExprId<'db>]) -> Vec<Type<'db>> {
    args.iter()
        .map(|&a| vlie_inference_receiver_lookup::overload_inputs::arg_type(ctx, &ctx.expr_ty(a)))
        .collect()
}

/// The superclass of `own` as `own`'s declaration parameterizes it, the
/// target of `super(...)`, or the raw superclass `own` names raw (JLS 4.8);
/// `None` when the superclass isn't a declared type, so the call is left
/// unchecked.
pub fn explicit_superclass_type<'db>(
    ctx: &InferenceContext<'db>,
    own: Type<'db>,
) -> Option<Type<'db>> {
    let TypeKind::Applied { base, args, .. } = own.kind(ctx.db) else {
        return None;
    };
    // A local class's `extends` clause is on its record in the declaring
    // body, which no `DeclProvider` serves.
    if matches!(base.origin(ctx.db), DeclOrigin::Local { .. }) {
        return vlie_type_hierarchy::supertypes::body_class_superclass(ctx.db, *base, args);
    }
    let superclass = ctx.supertypes_of(*base).superclass?;
    if vlie_inference_receiver_lookup::overload_inputs::member_of_raw_type(ctx, superclass, own) {
        return Some(Type::new(
            ctx.db,
            TypeKind::Applied {
                base: superclass,
                args: Box::new([]),
                outer: None,
            },
            vlie_type_model::Nullability::NotNull,
        ));
    }
    vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, own)
        .iter()
        .copied()
        .find(|s| matches!(s.kind(ctx.db), TypeKind::Applied { base, .. } if *base == superclass))
}

/// Implicit dispatch receiver for.
pub fn implicit_dispatch_receiver_for<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    owner: TypeId<'db>,
) -> Option<Type<'db>> {
    let owner_ty = vlie_type_hierarchy::supertypes::erased_class_type(
        ctx.db,
        ctx.view,
        owner,
        Nullability::NotNull,
    );
    let mut checker = SubtypeChecker::new(ctx.db, ctx.view);
    vlie_inference_receiver_lookup::receiver_scope::implicit_receivers(ctx, expr_id)
        .into_iter()
        .find(|&recv| {
            let non_null = Type::new(ctx.db, recv.kind(ctx.db).clone(), Nullability::NotNull);
            checker.is_subtype(non_null, owner_ty)
        })
}

/// Whether `name` is an extension function.
pub fn is_extension_function<'db>(ctx: &InferenceContext<'db>, name: &ResolvedName<'db>) -> bool {
    use vlie_item_tree::{Item, MemberItem};
    let top_level = |file: vlie_core::FileId, item_index: u32| {
        matches!(
            ctx.db
                .lookup_file(file)
                .and_then(|sf| ctx.declarations(sf).items.get(item_index as usize)),
            Some(Item::Function(function)) if function.receiver_type.is_some()
        )
    };
    let (owner, member_index) = match *name {
        ResolvedName::TopLevelFn { file, item_index } => return top_level(file, item_index),
        ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => (owner, member_index),
        _ => return false,
    };
    let decl = ctx.type_decl(owner);
    if decl.is_kotlin_file_facade(ctx.db)
        && let DeclOrigin::Source(file) = owner.origin(ctx.db)
    {
        return top_level(file, member_index);
    }
    if decl.kotlin_receiver_type(member_index).is_some() {
        return !crate::member_type_projection::member_is_value(ctx, owner, member_index);
    }
    match owner.origin(ctx.db) {
        DeclOrigin::Source(file) => ctx
            .db
            .lookup_file(file)
            .and_then(|sf| {
                let class =
                    vlie_declaration_index::class_item_for_fqn(ctx.declarations(sf), &owner.fqn(ctx.db))?;
                class.members.get(member_index as usize)
            })
            .is_some_and(|member| {
                matches!(member, MemberItem::Method(function) if function.receiver_type.is_some())
            }),
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. } => {
            vlie_hir_queries::local_or_anon_member_method(ctx.db, owner, member_index)
                .is_some_and(|function| function.receiver_type.is_some())
        }
        _ => false,
    }
}

/// A lexical value rather than a declared local function.
pub fn is_lexical_function_value<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
) -> bool {
    matches!(name, ResolvedName::Local(_) | ResolvedName::Captured { .. })
        && !is_local_function_declaration(ctx, name)
}

/// Whether an argument is one `retype_and_record_poly_argument` re-types
/// against a candidate's parameter: a method invocation, which may be generic,
/// a diamond creation, which always is (JLS §15.9.3, §15.12), or a
/// conditional one of whose arms is either.
pub fn is_poly_argument<'db>(ctx: &InferenceContext<'db>, arg: ExprId<'db>) -> bool {
    match ctx.bwsm.body.exprs[arg] {
        Expr::Call { .. } => !resolves_to_non_generic_method(ctx, arg),
        Expr::New { diamond: true, .. } => true,
        Expr::NewAnonymous {
            anonymous_type_id, ..
        } => vlie_type_hierarchy::supertypes::is_diamond_anonymous(ctx.db, anonymous_type_id),
        Expr::If {
            then_branch,
            else_branch: Some(else_branch),
            ..
        } => [then_branch, else_branch].into_iter().any(|arm| {
            // A lambda or method reference operand makes the conditional a
            // poly expression whose type is its target (JLS 15.25.3), so
            // caffeine's `flag ? ForkJoinPool::commonPool : () -> Runnable::run`
            // is a `Factory<Executor>` there and not the arms' joined type.
            matches!(
                ctx.bwsm.body.exprs[arm],
                Expr::Lambda { .. } | Expr::MethodRef { .. }
            ) || is_poly_argument(ctx, arm)
        }),
        _ => false,
    }
}

/// Whether overload selection found the Java invocation `expr_id` of `best`
/// applicable only by an unchecked conversion of an argument (JLS
/// 15.12.2.6).
pub fn is_unchecked_invocation<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    best: &ResolvedName<'db>,
) -> bool {
    let ResolvedName::Member {
        owner,
        member_index,
    } = best
    else {
        return false;
    };
    ctx.in_progress
        .invocations
        .get(&expr_id)
        .is_some_and(|i| i.member == (*owner, *member_index))
        && invocation_is_unchecked(ctx, expr_id)
}

/// The parameters of the local function `binding` names, `count` of them,
/// each with its name, whether it has a default value and whether it is a
/// `vararg`. A value of a function type gives its parameters none of those.
pub fn local_function_parameters<'db>(
    bws: &vlie_hir_queries::BodyWithSourceMap<'db>,
    binding: vlie_hir_queries::BindingId<'db>,
    count: usize,
) -> Vec<vlie_binary_declarations::KotlinValueParam> {
    let body = &bws.body;
    let (params, signature) = match local_function(bws, binding).map(|f| &body.exprs[f]) {
        Some(Expr::Lambda {
            params, signature, ..
        }) => (&params[..], signature.as_deref()),
        _ => (&[][..], None),
    };
    let defaults = signature.map_or(&[][..], |signature| &signature.param_defaults);
    let vararg = signature.and_then(|signature| signature.vararg);
    (0..count)
        .map(|index| {
            let param = params.get(index).copied();
            vlie_binary_declarations::KotlinValueParam {
                name: match param.map(|pat| &body.pats[pat]) {
                    Some(vlie_hir_queries::Pat::Bind { binding, .. }) => {
                        body.bindings[*binding].name.clone()
                    }
                    _ => smol_str::SmolStr::default(),
                },
                has_default: defaults.iter().any(|&(pat, _)| Some(pat) == param),
                is_vararg: param.is_some() && param == vararg,
            }
        })
        .collect()
}

/// Whether every member of `receiver` is known: a source or a library
/// declares its class and each of its supertypes, as a class type. A
/// Kotlin intersection is known when each component is known. An
/// unresolved receiver, or one whose class no library on the classpath
/// declares, has members nobody can list, so a call through it that finds
/// none can't tell what it misses.
pub fn members_are_known<'db>(ctx: &InferenceContext<'db>, receiver: Type<'db>) -> bool {
    match receiver.kind(ctx.db) {
        TypeKind::Intersection(parts) if ctx.fim().language.is_kotlin() => {
            !parts.is_empty() && parts.iter().all(|part| members_are_known(ctx, *part))
        }
        TypeKind::Applied { .. } => {
            !receiver.has_error(ctx.db)
                && crate::member_type_projection::every_class_is_declared(ctx, receiver)
                && crate::member_type_projection::supertypes_fully_resolved(ctx, receiver)
        }
        _ => false,
    }
}

/// Whether `ty` names a raw class type, at its top or in an array's element
/// type or a type argument (JLS 4.8).
pub fn mentions_raw_class_type<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    ty: Type<'db>,
) -> bool {
    match ty.kind(db) {
        TypeKind::Applied { args, .. } => {
            vlie_type_hierarchy::supertypes::is_raw_class_type(db, view, ty)
                || args
                    .iter()
                    .filter_map(type_arg_inner)
                    .any(|a| mentions_raw_class_type(db, view, a))
        }
        TypeKind::Array(elem) => mentions_raw_class_type(db, view, *elem),
        _ => false,
    }
}

/// Whether `ty` names a type variable or a capture, whose bound may be raw,
/// at its top or in an array's element type or a type argument.
pub fn mentions_type_variable<'db>(db: &'db dyn vlie_salsa::Db, ty: Type<'db>) -> bool {
    match ty.kind(db) {
        TypeKind::TypeParam { .. } | TypeKind::Captured { .. } => true,
        TypeKind::Applied { args, .. } => args
            .iter()
            .filter_map(type_arg_inner)
            .any(|a| mentions_type_variable(db, a)),
        TypeKind::Array(elem) => mentions_type_variable(db, *elem),
        _ => false,
    }
}

/// The class nested in `outer_ty` that the Kotlin call `outer.name(..)`
/// constructs where `outer` is the name of that type. An inner class needs an
/// instance of the outer one.
pub fn nested_class_of_name<'db>(
    ctx: &InferenceContext<'db>,
    outer: ExprId<'db>,
    outer_ty: Type<'db>,
    name: &str,
) -> Option<TypeId<'db>> {
    let TypeKind::Applied { base, .. } = outer_ty.kind(ctx.db) else {
        return None;
    };
    if !ctx.in_progress.is_type_name(outer) {
        return None;
    }
    crate::member_type_projection::qualified_nested_class(ctx, *base, name)
        .filter(|nested| !is_kotlin_inner_class(ctx, *nested))
}

/// K14035: whether the call syntax on the `object` or `interface` `tid`
/// has no legitimate interpretation: its own body declares
/// no `operator fun invoke` and no companion object with one, declared or
/// inherited, which may take other arguments, and it is no interface a
/// function implements. A Kotlin type from a class file has no member data
/// here, so it is never reported.
pub fn object_or_interface_call_is_illegal<'db>(
    ctx: &InferenceContext<'db>,
    tid: TypeId<'db>,
) -> bool {
    use vlie_declaration_index::{locate_class_path, navigate_class_item};
    use vlie_item_tree::{ClassKind, MemberItem};
    let is_java_functional = owner_is_java(ctx, tid)
        && crate::functional_targets::sam_constructor_parameter(ctx, tid, &[]).is_some();
    let DeclOrigin::Source(file) = tid.origin(ctx.db) else {
        // A Java interface can declare no companion or `operator` member, so
        // its class file says enough.
        return owner_is_java(ctx, tid)
            && ctx.type_decl(tid).kind(ctx.db) == vlie_declaration_types::DeclKind::Interface
            && !is_java_functional;
    };
    let Some(sf) = ctx.db.lookup_file(file) else {
        return false;
    };
    let tree = ctx.declarations(sf);
    let fqn = tid.fqn(ctx.db);
    let Some(item) =
        locate_class_path(tree, &fqn.class_path).and_then(|loc| navigate_class_item(tree, &loc))
    else {
        return false;
    };
    let declares_invoke = |member: &MemberItem| {
        matches!(member, MemberItem::Method(f)
            if f.name.as_str() == ConventionName::Invoke.as_str()
                && f.modifiers.contains(vlie_item_tree::Modifiers::OPERATOR))
    };
    let answers_calls = item.members.iter().any(|m| match m {
        MemberItem::Nested(c) => {
            c.kind == ClassKind::CompanionObject
                && (c.superclass.is_some()
                    || !c.interfaces.is_empty()
                    || c.members.iter().any(declares_invoke))
        }
        _ => declares_invoke(m),
    });
    !answers_calls && !is_java_functional
}

/// The classes a receiver of the type `receiver` has to be, `params` the names
/// and bounds of the type parameters it is written among, and
/// `enclosing_class_path` the lexical class path of a member extension's
/// declaring class (empty for top-level or already-qualified library
/// declarations).
pub fn receiver_classes<'db>(
    ctx: &InferenceContext<'db>,
    imports: &vlie_name_resolution::FileImportMap<'db>,
    receiver: &vlie_item_tree::TypeRef,
    params: &[(&str, &[vlie_item_tree::TypeRef])],
    enclosing_class_path: &[smol_str::SmolStr],
) -> ReceiverClasses<'db> {
    let parameter = |ty: &vlie_item_tree::TypeRef| {
        let name = match ty.unannotated() {
            vlie_item_tree::TypeRef::Named {
                qualifier, name, ..
            } if qualifier.is_empty() => name,
            vlie_item_tree::TypeRef::TypeVariable { name, .. } => name,
            _ => return None,
        };
        let (_, bounds) = params.iter().find(|(param, _)| *param == name.as_str())?;
        Some(*bounds)
    };
    let class = |ty: &vlie_item_tree::TypeRef| {
        let declared = if enclosing_class_path.is_empty() {
            vlie_name_resolution::resolve_type_ref_to_id(ctx.db, imports, ty)
        } else {
            vlie_name_resolution::resolve_type_ref_to_id_in_class_scope(
                ctx.db,
                imports,
                ty,
                enclosing_class_path,
            )
        }?;
        // Match the receiver in the caller's view, as the full candidate
        // signature does. The common classifier may have an actual class
        // or an actual typealias target in this compilation.
        Some(vlie_declaration_index::canonical_in_view(
            ctx.db, ctx.view, declared,
        ))
    };
    match parameter(receiver) {
        Some(bounds) => bounds
            .iter()
            .flat_map(|bound| match bound {
                vlie_item_tree::TypeRef::Intersection(parts) => parts,
                bound => std::slice::from_ref(bound),
            })
            .filter(|bound| parameter(bound).is_none())
            .filter_map(class)
            // Every type meets the top type a class file writes for a
            // parameter with no bound.
            .filter(|class| !class.is(ctx.db, vlie_salsa::WellKnownType::JavaLangObject))
            .collect(),
        None => class(receiver).into_iter().collect(),
    }
}

/// Record `function` as what the call `expr_id` resolves to. A top-level
/// function is a member of its file's facade class, the one symbol Kotlin and
/// Java uses both name (SPC-0600). A selected abstract method also determines
/// whether a call through `super` can dispatch to an implementation.
pub fn record_call_resolution<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    function: &ResolvedName<'db>,
) {
    let member = called_member(ctx, function);
    if let Some((owner, member_index)) = member {
        ctx.in_progress.call_resolutions.insert(expr_id, member);
        if matches!(function, ResolvedName::Member { .. }) {
            report_abstract_super_call(ctx, expr_id, owner, member_index);
        }
    }
}

/// The leaf arms of `arg`, each with its type, when it is a reference
/// conditional expression (JLS 15.25): one whose arms aren't both numeric or
/// both boolean. Such a conditional is a poly expression in an invocation
/// context, and `‹e1 ? e2 : e3 → T›` reduces to `‹e2 → T›` and `‹e3 → T›`
/// (JLS 18.2.1), a nested conditional arm reducing in turn. `None` for any
/// other argument, or an arm whose type isn't known.
pub fn reference_conditional_arms<'db>(
    ctx: &mut InferenceContext<'db>,
    arg: ExprId<'db>,
) -> Option<Vec<(ExprId<'db>, Type<'db>)>> {
    let Expr::If {
        then_branch,
        else_branch: Some(else_branch),
        ..
    } = ctx.bwsm.body.exprs[arg]
    else {
        return None;
    };
    let mut leaves = Vec::new();
    let mut stack = vec![else_branch, then_branch];
    while let Some(e) = stack.pop() {
        match ctx.bwsm.body.exprs[e] {
            Expr::If {
                then_branch,
                else_branch: Some(else_branch),
                ..
            } => {
                stack.push(else_branch);
                stack.push(then_branch);
            }
            _ => {
                let ty = ctx.expr_ty(e);
                let ty = ctx.table.resolve_completely(ty, None, ctx.db);
                // A generic call or diamond that keeps its problem for the
                // enclosing invocation is typed by the joint solve, whatever
                // its standalone type left unknown.
                if ty.has_error(ctx.db) && !ctx.nested_calls.contains_key(&e) {
                    return None;
                }
                leaves.push((e, ty));
            }
        }
    }
    is_reference_conditional(ctx, &leaves).then_some(leaves)
}

/// Whether `class` or one of its superclasses in `supers` replaces the member
/// `declaration`, an owner and an index, of its own superclass by one it
/// gains by delegating an interface.
pub fn replaced_by_delegation<'db>(
    ctx: &InferenceContext<'db>,
    class: TypeId<'db>,
    supers: &[Type<'db>],
    declaration: (TypeId<'db>, u32),
) -> bool {
    !vlie_inference_context::utils::is_java(ctx)
        && supers
            .iter()
            .filter_map(|t| match t.kind(ctx.db) {
                TypeKind::Applied { base, .. } => Some(*base),
                _ => None,
            })
            .chain([class])
            .any(|c| {
                vlie_type_overrides::override_table::replaced_by_delegation(
                    ctx.db,
                    ctx.view,
                    c,
                    declaration,
                )
            })
}

/// K06007: the call `expr_id` invokes the value `name`, whose type `callee_ty`
/// has no way to be invoked.
pub fn report_function_expected<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    name: &str,
    callee_ty: &InferTy<'db>,
) {
    let label = match callee_ty {
        InferTy::Resolved(t) => {
            let Some(display_ty) = displayable_type_or_erased(ctx, *t) else {
                return;
            };
            ctx.type_printer().display_type(display_ty)
        }
        InferTy::IntLiteral => "Int".to_string(),
        InferTy::LongLiteral => "Long".to_string(),
        InferTy::FloatLiteral => "Float".to_string(),
        InferTy::DoubleLiteral => "Double".to_string(),
        InferTy::Var(_) => "?".to_string(),
    };
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::KFunctionExpected,
            ctx.expr_diagnostic_range(expr_id),
            [smol_str::SmolStr::new(name), smol_str::SmolStr::new(&label)],
        ));
}

/// Report K06004 when every declared constructor of a Kotlin class was hidden
/// by `@SinceKotlin` / `API_VERSION` availability.
pub fn report_unavailable_api_constructors<'db>(
    ctx: &mut InferenceContext<'db>,
    range: rowan::TextRange,
    name: &str,
    constructors: &CreationConstructors<'db>,
) -> bool {
    if constructors.candidates.is_empty()
        && constructors.hidden.is_empty()
        && !constructors.default_only
        && constructors.had_unavailable_api
    {
        ctx.in_progress
            .diagnostics
            .push(vlie_diagnostics::Diagnostic::with_args(
                vlie_diagnostics::DiagnosticKind::KUnresolvedReference,
                range,
                [smol_str::SmolStr::new(name)],
            ));
        return true;
    }
    false
}

/// Whether `ty` structurally contains a `BuilderReceiver` postponed variable
/// belonging to an *enclosing* builder call,
/// distinguishing an inner PCLA call (`myPclaRun` inside `myPclaBuilder`) from
/// an outer builder call's own lambda argument (`buildList {}`).
pub fn type_contains_outer_postponed<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
    call: ExprId<'db>,
) -> bool {
    if !ty.has_infer_var(ctx.db) {
        return false;
    }
    match ty.kind(ctx.db) {
        TypeKind::InferVar {
            id,
            flavour: InferVarFlavour::BuilderReceiver,
        } => ctx.pcla.local_call(*id).map_or_else(
            || {
                !ctx.pcla
                    .inner_variable_in(*id, ctx.expr_diagnostic_range(call))
            },
            |owner| owner != call && !ctx.encloses(call, owner),
        ),
        TypeKind::Applied { args, outer, .. } => {
            args.iter()
                .filter_map(type_arg_inner)
                .any(|t| type_contains_outer_postponed(ctx, t, call))
                || outer.is_some_and(|t| type_contains_outer_postponed(ctx, t, call))
        }
        TypeKind::Array(elem) => type_contains_outer_postponed(ctx, *elem, call),
        TypeKind::Function {
            receiver,
            params,
            ret,
            ..
        } => {
            receiver.is_some_and(|r| type_contains_outer_postponed(ctx, r, call))
                || params
                    .iter()
                    .any(|p| type_contains_outer_postponed(ctx, *p, call))
                || type_contains_outer_postponed(ctx, *ret, call)
        }
        TypeKind::Flexible { lower, upper } => {
            type_contains_outer_postponed(ctx, *lower, call)
                || type_contains_outer_postponed(ctx, *upper, call)
        }
        TypeKind::Intersection(parts) => parts
            .iter()
            .any(|p| type_contains_outer_postponed(ctx, *p, call)),
        captured @ TypeKind::Captured { .. } => captured
            .capture_bounds()
            .any(|b| type_contains_outer_postponed(ctx, b, call)),
        _ => false,
    }
}

/// Whether `ty` is, or structurally contains, a `BuilderReceiver`
/// [`TypeKind::InferVar`] matching `id`.
pub fn type_contains_postponed<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
    id: InferVarId,
) -> bool {
    if !ty.has_infer_var(ctx.db) {
        return false;
    }
    match ty.kind(ctx.db) {
        TypeKind::InferVar {
            id: pid,
            flavour: InferVarFlavour::BuilderReceiver,
        } => *pid == id,
        TypeKind::Applied { args, outer, .. } => {
            args.iter()
                .any(|a| type_arg_inner(a).is_some_and(|t| type_contains_postponed(ctx, t, id)))
                || outer.is_some_and(|t| type_contains_postponed(ctx, t, id))
        }
        TypeKind::Array(elem) => type_contains_postponed(ctx, *elem, id),
        TypeKind::Function {
            receiver,
            params,
            ret,
            ..
        } => {
            receiver.is_some_and(|r| type_contains_postponed(ctx, r, id))
                || params.iter().any(|p| type_contains_postponed(ctx, *p, id))
                || type_contains_postponed(ctx, *ret, id)
        }
        TypeKind::Flexible { lower, upper } => {
            type_contains_postponed(ctx, *lower, id) || type_contains_postponed(ctx, *upper, id)
        }
        TypeKind::Intersection(parts) => parts.iter().any(|p| type_contains_postponed(ctx, *p, id)),
        captured @ TypeKind::Captured { .. } => captured
            .capture_bounds()
            .any(|b| type_contains_postponed(ctx, b, id)),
        _ => false,
    }
}

/// Whether a builder lambda of `builder_lambda_args` can use its receiver
/// where no call on it is recorded: in the body of an object expression or
/// of a local class, each inferred on its own, or as a `this` that is neither
/// selected on nor passed as an argument to a resolved call.
pub fn uses_receiver_out_of_sight<'db>(
    ctx: &InferenceContext<'db>,
    builder_lambda_args: &[ExprId<'db>],
) -> bool {
    let body = &ctx.bwsm.body;
    builder_lambda_args.iter().any(|&lambda| {
        let Expr::Lambda { body: root, .. } = &body.exprs[lambda] else {
            return false;
        };
        let around = ctx.expr_diagnostic_range(lambda);
        if body
            .local_classes
            .iter()
            .any(|class| class.declaration_site.is_within_range_in_body(around))
        {
            return true;
        }
        let exprs = exprs_in_subtree(body, *root);
        let mut accounted_for: FxHashSet<ExprId<'db>> = FxHashSet::default();
        for &e in &exprs {
            match &body.exprs[e] {
                Expr::Call { receiver, args, .. } => {
                    if let Some(recv) = receiver {
                        accounted_for.insert(*recv);
                    }
                    if matches!(ctx.expr_ty(e), InferTy::Resolved(t) if !t.has_error(ctx.db)) {
                        accounted_for.extend(args.iter().copied());
                    }
                }
                Expr::FieldAccess { receiver, .. } => {
                    accounted_for.insert(*receiver);
                }
                _ => {}
            }
        }
        exprs.into_iter().any(|e| match &body.exprs[e] {
            Expr::NewAnonymous { .. } => true,
            Expr::This { .. } => !accounted_for.contains(&e),
            _ => false,
        })
    })
}

/// The nearest declaration of a callable value, retaining its binding.
pub fn value_name_in_scope<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    name: &str,
) -> Option<ResolvedName<'db>> {
    let scopes = &ctx.bwsm.scopes;
    let scope = scopes.expr_scopes.get(&expr_id).copied();
    vlie_name_resolution::resolve_callee_in_body(
        ctx.db,
        ctx.fim(),
        ctx.func,
        &ctx.bwsm,
        scope.unwrap_or(scopes.root),
        name,
        &ctx.resolution_facts(),
    )
    .first()
    .filter(|callee| !is_local_function_declaration(ctx, callee))
    .cloned()
}
