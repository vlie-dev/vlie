// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Describes call sites, creation constructors and diamond inference inputs.

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_hir_queries::{Expr, ExprId};
use vlie_name_resolution::{ConventionName, ResolvedName};
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_type_model::{InferTy, InferVarId, Nullability, Type, TypeArg, TypeKind};

use vlie_inference_constraints::{Bound, BoundKind};
use vlie_inference_context::context::InferenceContext;
use vlie_type_relations::SubtypeChecker;

/// The classes the declared bounds of the type variable `owner`'s `index`-th
/// name (`declared_bounds::type_param_bound_classes`).
use vlie_inference_context::utils::replace_infer_vars;
use vlie_inference_context::utils::resolve_type_param_bound_types;
use vlie_inference_context::utils::substitute_type_params;
use vlie_inference_context::utils::type_contains_any_postponed;

/// What the diamond of an anonymous class creation gives its class.
pub enum AnonymousDiamond<'db> {
    /// The class or interface the creation names, with its inferred
    /// arguments, or raw when the creation is unchecked.
    Supertype(Type<'db>),
    /// No supertype, because the diamond is an error (J10001).
    Rejected,
}

/// What a call is written on.
#[derive(Clone)]
pub struct CallSite<'db> {
    pub receiver: Option<ExprId<'db>>,
    /// The type of `receiver`.
    pub receiver_ty: Option<InferTy<'db>>,
    /// The functions that a Kotlin call through a package's name chooses
    /// among. Such a call has no receiver.
    pub package_functions: smallvec::SmallVec<[ResolvedName<'db>; 1]>,
    /// The package it names.
    pub package: Option<String>,
}

/// Creationconstructors.
pub struct CreationConstructors<'db> {
    pub candidates: Vec<ResolvedName<'db>>,
    /// The constructors the creation can't access, with their visibility.
    pub hidden: Vec<(ResolvedName<'db>, vlie_item_tree::Visibility)>,
    pub first_visibility: Option<vlie_item_tree::Visibility>,
    pub default_only: bool,
    pub had_unavailable_api: bool,
}

/// What `solve_diamond` concluded for the constructor it settled on.
pub struct DiamondSolve<'db> {
    /// The class's type arguments.
    pub args: Box<[TypeArg<'db>]>,
    /// Whether every argument is denotable (`Check.checkDenotable`).
    pub denotable: bool,
}

/// The constructor signatures of a Kotlin classifier, separated by whether a
/// direct call may select them. Rejected signatures still type its arguments.
pub struct KotlinConstructorCandidates<'db> {
    pub available: Vec<vlie_inference_context::state::Candidate<'db>>,
    pub rejected: Vec<vlie_inference_context::state::Candidate<'db>>,
    /// Constructor declarations inaccessible to a callable reference.
    pub reference_hidden: Vec<(ResolvedName<'db>, vlie_item_tree::Visibility)>,
}

/// The members of a class a receiver reaches.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MemberScope {
    /// A value of the class: every member.
    All,
    /// The class's name: its static members.
    Static,
}

/// The access through a receiver that selects no declaration, which decides
/// the extensions of the name that are its candidates.
#[derive(Copy, Clone)]
pub enum ReceiverAccess {
    /// A call, whose candidates are the extension functions.
    Call,
    /// A property read or write, whose candidates are the extension
    /// properties and functions.
    Property(vlie_declaration_index::KotlinApiUseSite),
}

/// Receiverclasses.
pub type ReceiverClasses<'db> = smallvec::SmallVec<[TypeId<'db>; 1]>;

/// The per-argument named-argument labels of the `Call` at `expr_id` (see
/// [`vlie_hir_queries::Expr::Call::arg_names`]), or empty when `expr_id` is not a `Call`
/// (never the case for a call-application diagnostic call site, but keeps this
/// total).
pub fn call_arg_names<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
) -> Box<[Option<smol_str::SmolStr>]> {
    match &ctx.bwsm.body.exprs[expr_id] {
        vlie_hir_queries::Expr::Call { arg_names, .. } => arg_names.clone(),
        _ => Box::new([]),
    }
}

/// Candidate vararg element.
pub fn candidate_vararg_element<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &vlie_inference_context::state::Candidate<'db>,
) -> Option<Type<'db>> {
    candidate
        .kotlin_mapping
        .as_ref()
        .and_then(|mapping| mapping.vararg_element)
        .or_else(|| {
            candidate
                .varargs
                .then(|| candidate.params.last())
                .flatten()
                .map(|p| {
                    vlie_type_views::kotlin_view::array_element(ctx.db, ctx.view, *p).unwrap_or(*p)
                })
        })
}

/// The class types whose members a captured type variable with upper bound
/// `upper` has (JLS 4.4, 5.1.10): the bound's own class types, and for a
/// bound that is a type variable, as `? extends T` captures, that
/// variable's declared bounds, followed through captures and type variables
/// until a class type is reached. Without the type variable step,
/// `found.get(0).getSymbol()` on a `List<? extends T>` with `T extends
/// Mirror` found only `Object`'s members (pmd's `ReferenceCtx`). A capture,
/// a type variable or an intersection given as `upper` itself yields its
/// bounds' class types the same way.
pub fn captured_bound_classes<'db>(
    ctx: &InferenceContext<'db>,
    upper: Type<'db>,
) -> Vec<Type<'db>> {
    let mut out = Vec::new();
    let mut pending = vec![upper];
    let mut seen = FxHashSet::default();
    while let Some(ty) = pending.pop() {
        if !seen.insert(ty) {
            continue;
        }
        match ty.kind(ctx.db) {
            TypeKind::Applied { .. } => out.push(ty),
            TypeKind::Intersection(parts) => pending.extend(parts.iter().rev().copied()),
            TypeKind::Captured { upper, .. } => {
                pending.push(ty.captured_upper(ctx.db).unwrap_or(*upper));
            }
            TypeKind::TypeParam { owner, index } => pending.extend(
                resolve_type_param_bound_types(ctx, *owner, *index)
                    .into_iter()
                    .rev(),
            ),
            _ => {}
        }
    }
    out
}

/// `name` as the one declaration it names: lookup gives a member extension
/// as a member of its class or as an extension, by the way it reaches it.
pub fn declaration<'db>(name: &ResolvedName<'db>) -> ResolvedName<'db> {
    match *name {
        ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => ResolvedName::Member {
            owner,
            member_index,
        },
        _ => name.clone(),
    }
}

/// The receiver type the extension `name` declares, with the import map of
/// its file when a source file declares it; a class file's is read by the
/// use site's.
pub fn declared_extension_receiver<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
) -> Option<(
    vlie_item_tree::TypeRef,
    Option<std::sync::Arc<vlie_name_resolution::FileImportMap<'db>>>,
)> {
    // A source extension, top-level or a member one, reads its receiver in
    // its own file's scope.
    if let Some((file, function)) = vlie_inference_context::utils::source_function(ctx, name) {
        let imports = vlie_name_resolution::file_import_map(ctx.db, ctx.db.lookup_file(file)?);
        return Some((function.receiver_type.clone()?, Some(imports)));
    }
    let (ResolvedName::Member {
        owner,
        member_index,
    }
    | ResolvedName::Extension {
        receiver: owner,
        member_index,
    }) = *name
    else {
        return None;
    };
    if let DeclOrigin::Local { file, .. } | DeclOrigin::Anonymous { file, .. } =
        owner.origin(ctx.db)
        && let Some(function) =
            vlie_hir_queries::local_or_anon_member_method(ctx.db, owner, member_index)
    {
        let imports = vlie_name_resolution::file_import_map(ctx.db, ctx.db.lookup_file(file)?);
        return Some((function.receiver_type?, Some(imports)));
    }
    Some((
        ctx.type_decl(owner).kotlin_receiver_type(member_index)?,
        None,
    ))
}

/// Whether the class `tid` declares a method named `name` itself.
pub fn declares_method_named(ctx: &InferenceContext<'_>, tid: TypeId<'_>, name: &str) -> bool {
    let name = vlie_item_tree::Name::new(name);
    ctx.type_decl(tid)
        .members_named_in(ctx.db, ctx.file_import_map.language, &name)
        .iter()
        .any(|m| {
            matches!(
                m.kind,
                vlie_declaration_types::MemberDeclKind::Method { .. }
            )
        })
}

/// Retain a selected use until every postponed variable it mentions settles.
pub fn defer_postponed_check<'db>(
    ctx: &mut InferenceContext<'db>,
    bindings: &[(InferVarId, Bound<'db>)],
    check: vlie_inference_context::context::DeferredAssignability<'db>,
) {
    let mut seen_ids = rustc_hash::FxHashSet::default();
    for &(id, _) in bindings {
        if seen_ids.insert(id) {
            vlie_inference_context::pcla::defer_check(ctx, id, check);
        }
    }
}

/// K10003: nothing at all — no argument, no expected-return-type context —
/// constrains this type parameter. Kotlin-only: Java's diamond/inference story
/// goes through `DiamondInferenceFailure`/generic-constructor inference
/// instead (see the Java EJ10 page's scope note), and changing Java's silent
/// fallback here is out of scope for this change.
pub fn detect_no_information_for_type_param<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    type_param_name: &str,
) {
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::KNoInformationForTypeParameter,
            ctx.expr_diagnostic_range(expr_id),
            [smol_str::SmolStr::new(type_param_name)],
        ));
}

/// A type safe to display in diagnostics: `ty` itself when it carries neither
/// an error type nor an inference variable, or its erased class type when its
/// base class is resolved and only a type argument or enclosing type carries
/// one. `None` when the top-level type itself is unresolved.
pub fn displayable_type_or_erased<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
) -> Option<Type<'db>> {
    if !ty.has_error(ctx.db) && !ty.has_infer_var(ctx.db) {
        return Some(ty);
    }
    match ty.kind(ctx.db) {
        TypeKind::Applied { base, .. } => {
            let erased = vlie_type_hierarchy::supertypes::erased_class_type(
                ctx.db,
                ctx.view,
                *base,
                ty.nullability(ctx.db),
            );
            (!erased.has_error(ctx.db) && !erased.has_infer_var(ctx.db)).then_some(erased)
        }
        _ => None,
    }
}

/// Every expression id reachable from `root` (inclusive), gathered via
/// [`vlie_hir_queries::each_child`]'s non-recursive child enumeration. Used to scope
/// the scan of unresolved receiver uses to a single builder lambda's body.
pub fn exprs_in_subtree<'db>(
    body: &vlie_hir_queries::Body<'db>,
    root: ExprId<'db>,
) -> Vec<ExprId<'db>> {
    use vlie_hir_queries::{HirNode, each_child};
    let mut out = vec![root];
    let mut stack = vec![HirNode::Expr(root)];
    while let Some(node) = stack.pop() {
        each_child(body, node, |child| {
            if let HirNode::Expr(id) = child {
                out.push(id);
            }
            stack.push(child);
        });
    }
    out
}

/// Whether a compiled top-level extension's receiver `recv` could apply to a
/// value of type `target_t`.
pub fn extension_receiver_matches<'db>(
    ctx: &InferenceContext<'db>,
    target_t: Type<'db>,
    recv: Type<'db>,
) -> bool {
    match recv.kind(ctx.db) {
        TypeKind::Applied {
            base: recv_base, ..
        } => {
            if SubtypeChecker::new(ctx.db, ctx.view).is_subtype(target_t, recv) {
                return true;
            }
            // Compiled top-level extensions with method type parameters (such as
            // `operator fun <T> MutableCollection<in T>.plusAssign(element: T)`)
            // leave `T` unresolved when resolved outside a call; check whether
            // `target_t`'s supertype closure reaches `recv_base`.
            matches!(target_t.kind(ctx.db), TypeKind::Applied { base, .. } if base == recv_base)
                || vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, target_t)
                    .iter()
                    .any(|t| {
                        matches!(t.kind(ctx.db), TypeKind::Applied { base, .. } if base == recv_base)
                    })
        }
        // A receiver this walk cannot pin down (a type parameter, an unresolved
        // type) must not be ruled out.
        _ => true,
    }
}

/// The package of the file under inference, dotted.
pub fn from_package(ctx: &InferenceContext<'_>) -> String {
    ctx.fim()
        .package
        .as_ref()
        .map(|p| {
            p.segments()
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(".")
        })
        .unwrap_or_default()
}

/// The built-in `invoke` of the function type `value`, with the parameters
/// `params`, as a candidate of a call.
pub fn function_invoke_candidate<'db>(
    ctx: &InferenceContext<'db>,
    value: Type<'db>,
    params: Vec<Type<'db>>,
    ret: Type<'db>,
) -> vlie_inference_context::state::Candidate<'db> {
    let owner =
        vlie_declaration_index::kotlin_builtin_type_id_in_view(ctx.db, ctx.view, "Function")
            .map_or_else(
                || ResolvedName::Package(vlie_item_tree::PackageName(Box::default())),
                ResolvedName::Type,
            );
    vlie_inference_context::state::Candidate {
        dispatch: None,
        extended: None,
        name: owner,
        method_name: smol_str::SmolStr::new_static(ConventionName::Invoke.as_str()),
        type_params: None,
        params,
        kotlin_mapping: None,
        result: vlie_inference_context::state::CandidateResult::declared(ret),
        varargs: false,
        polymorphic_signature: false,
        throws: Vec::new(),
        thrown: Vec::new(),
        accessible: true,
        is_abstract: false,
        cls_subst: None,
        type_arg_fit: vlie_inference_context::state::TypeArgFit::Fits,
        called_on: Some(value),
    }
}

/// `params`, the formal parameters of a member whose own type variables
/// `method_owner` owns, with `instantiation` substituted in place when it
/// solves that member's type variables.
pub fn instantiated_parameters<'db>(
    ctx: &InferenceContext<'db>,
    method_owner: Option<TypeId<'db>>,
    mut params: Vec<Type<'db>>,
    instantiation: Option<&(TypeId<'db>, Vec<Type<'db>>)>,
) -> Vec<Type<'db>> {
    if let Some((owner, solved)) = instantiation
        && Some(*owner) == method_owner
    {
        for param in &mut params {
            *param = substitute_type_params(ctx, *owner, *param, solved);
        }
    }
    params
}

/// Whether the Java invocation `expr_id`, as overload selection or constraint
/// reduction recorded it, applies only by an unchecked conversion.
pub fn invocation_is_unchecked<'db>(ctx: &InferenceContext<'db>, expr_id: ExprId<'db>) -> bool {
    ctx.unchecked_reduction_invocations.contains(&expr_id)
        || ctx
            .in_progress
            .invocations
            .get(&expr_id)
            .is_some_and(|i| i.is_unchecked())
}

/// Whether `class_type` is an anonymous class of a class file. No class may
/// extend it (J13028), and javac then types the superclass as erroneous
/// (`Attr.checkBase`), so it selects no constructor of it.
pub fn is_anonymous_class<'db>(ctx: &InferenceContext<'db>, class_type: Type<'db>) -> bool {
    matches!(class_type.kind(ctx.db), TypeKind::Applied { base, .. }
        if vlie_declaration_index::type_decl_in(ctx.db, ctx.view, *base).is_anonymous_class(ctx.db))
}

/// Whether the argument `arg` is a callback, a lambda or a method reference,
/// which Kotlin candidate completion attributes when its inputs are ready.
pub fn is_callback_argument<'db>(ctx: &InferenceContext<'db>, arg: ExprId<'db>) -> bool {
    matches!(
        ctx.bwsm.body.exprs[arg],
        Expr::Lambda { .. } | Expr::MethodRef { .. }
    )
}

/// Whether `ty` is an enum class.
pub fn is_enum<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> bool {
    matches!(ty.kind(ctx.db), TypeKind::Applied { base, .. }
        if ctx.type_decl(*base).kind(ctx.db) == vlie_declaration_types::DeclKind::Enum)
}

/// Whether `expr_id` is the `get` call that a Kotlin index expression with
/// several indices, `a[i, j]`, is lowered to.
pub fn is_index_call<'db>(ctx: &InferenceContext<'db>, expr_id: ExprId<'db>) -> bool {
    ctx.bwsm
        .source_map
        .expr_source(expr_id)
        .and_then(|opt| opt.as_ref())
        .is_some_and(|ptr| ptr.kind() == vlie_syntax_kind::SyntaxKind::KT_INDEX_EXPR)
}

/// Whether `expr_id`'s call syntax is a Kotlin infix expression (`a to2 b`)
/// rather than a plain dot-call. Infix calls desugar to the identical
/// `Expr::Call { receiver: Some(_), .. }` shape as a dot-call — the only
/// remaining trace of the original syntax is the CST node kind recorded in
/// the source map for this expression.
pub fn is_infix_call_expr<'db>(ctx: &InferenceContext<'db>, expr_id: ExprId<'db>) -> bool {
    ctx.bwsm
        .source_map
        .expr_source(expr_id)
        .and_then(|opt| opt.as_ref())
        .is_some_and(|ptr| ptr.kind() == vlie_syntax_kind::SyntaxKind::KT_INFIX_EXPR)
}

/// Whether `class` is an inner class, one an instance of its outer class
/// creates. A class declared in a body says so in that body alone.
pub fn is_kotlin_inner_class(ctx: &InferenceContext<'_>, class: TypeId<'_>) -> bool {
    match vlie_hir_queries::local_class_item(ctx.db, class) {
        Some(item) => item.modifiers.contains(vlie_item_tree::Modifiers::INNER),
        None => ctx.type_decl(class).is_inner_class(ctx.db),
    }
}

/// Whether the callable is a local function declaration, including one
/// captured from the body that declares the class.
pub fn is_local_function_declaration<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
) -> bool {
    match *name {
        ResolvedName::Local(binding) => ctx.bwsm.source_map.is_kotlin_local_function(binding),
        ResolvedName::Captured { owner, binding } => vlie_hir_queries::function_body(ctx.db, owner)
            .source_map
            .is_kotlin_local_function(binding),
        _ => false,
    }
}

/// Whether a conditional whose leaf operands have the types in `leaves` is a
/// reference conditional (JLS 15.25): its operands aren't all numeric, nor
/// all boolean.
pub fn is_reference_conditional<'db>(
    ctx: &InferenceContext<'db>,
    leaves: &[(ExprId<'db>, Type<'db>)],
) -> bool {
    let unboxed = |(_, t): &(ExprId<'db>, Type<'db>)| {
        vlie_inference_context::utils::unboxed_primitive(ctx.db, *t)
    };
    let boolean = vlie_type_model::PrimitiveType::Boolean;
    let numeric = leaves
        .iter()
        .all(|leaf| unboxed(leaf).is_some_and(|p| p != boolean));
    let booleans = leaves.iter().all(|leaf| unboxed(leaf) == Some(boolean));
    !numeric && !booleans
}

/// Whether `expr_id` is a synthetic `p.componentN()` call for *any* position
/// `N` of a destructuring declaration — zero-arg, named `componentN` for some
/// non-empty digit suffix, and carrying no CST pointer. Each component
/// selects its own convention function, including on nullable receivers.
pub fn is_synthetic_componentn_call<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    method_name: &str,
    args: &[ExprId<'db>],
) -> bool {
    args.is_empty()
        && ctx.expr_range(expr_id).is_empty()
        && vlie_name_resolution::is_component_name(method_name)
}

/// Whether `expr_id` is the synthetic `xs.iterator()` call a `for (x in xs)`
/// loop desugars to: zero-arg, named `iterator`, and carrying no CST pointer
/// (real, user-written `.iterator()` calls go through the ordinary
/// `check_unsafe_call` path instead).
pub fn is_synthetic_iterator_call<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    method_name: &str,
    args: &[ExprId<'db>],
) -> bool {
    method_name == ConventionName::Iterator.as_str()
        && args.is_empty()
        && ctx.expr_range(expr_id).is_empty()
}

/// Whether `expr_id` is the synthetic `iter.hasNext()`/`iter.next()` call a
/// `for (x : xs)`/`for (x in xs)` loop desugars to over its iterator: zero-arg,
/// named `name`, and carrying no CST pointer (mirrors
/// [`is_synthetic_iterator_call`]'s own shape check for the same reason: a
/// real, user-written call always has a CST pointer).
pub fn is_synthetic_iterator_step_call<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    method_name: &str,
    args: &[ExprId<'db>],
    step: ConventionName,
) -> bool {
    method_name == step.as_str() && args.is_empty() && ctx.expr_range(expr_id).is_empty()
}

/// Whether `expr_id` is a call the source writes through its receiver by
/// name, `r.f()`, `r?.f()` or `r f x`, or by an index, `r[i]`, and not one a
/// loop or a destructuring declaration desugars to: kotlinc reports a
/// receiver that no extension of the name takes at the first.
pub fn is_written_receiver_call<'db>(ctx: &InferenceContext<'db>, expr_id: ExprId<'db>) -> bool {
    use vlie_syntax_kind::SyntaxKind;
    // A safe call's own `Call` has no syntax of its own, the `SafeCall`
    // around it has, and both name the member they select.
    let source_map = &ctx.bwsm.source_map;
    source_map.member_name_in_body(&expr_id).is_some()
        || source_map
            .expr_source(expr_id)
            .and_then(|opt| opt.as_ref())
            .is_some_and(|ptr| {
                matches!(
                    ptr.kind(),
                    SyntaxKind::KT_CALL_EXPR
                        | SyntaxKind::KT_INFIX_EXPR
                        | SyntaxKind::KT_INDEX_EXPR
                )
            })
}

/// Which parameter the last argument of the Kotlin call `call` is passed to:
/// the last one for a lambda written after the parentheses.
pub fn last_argument_of<'db>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
) -> vlie_item_tree::LastArgument {
    if ctx.bwsm.source_map.has_trailing_lambda(&call) {
        vlie_item_tree::LastArgument::ToLastParameter
    } else {
        vlie_item_tree::LastArgument::InOrder
    }
}

/// The function literal of the local function `binding` names.
pub fn local_function<'db>(
    bws: &vlie_hir_queries::BodyWithSourceMap<'db>,
    binding: vlie_hir_queries::BindingId<'db>,
) -> Option<ExprId<'db>> {
    let body = &bws.body;
    let &stmt = body.local_declarations.get(binding)?;
    let vlie_hir_queries::Stmt::Let {
        initializer: Some(value),
        ..
    } = &body.stmts[stmt]
    else {
        return None;
    };
    bws.source_map
        .is_kotlin_local_function(binding)
        .then_some(*value)
}

/// Whether `call` (or any nested call joined inside it) carries a genuinely
/// erroneous or postponed argument of its own.
pub fn nested_call_has_error_arg<'db>(
    ctx: &InferenceContext<'db>,
    call: &vlie_inference_context::state::NestedCall<'db>,
) -> bool {
    let mut stack = vec![call];
    while let Some(cur) = stack.pop() {
        for (k, (_, arg)) in cur.pairs.iter().enumerate() {
            if let Some(j) = cur.joined.iter().find(|j| j.pair == k) {
                if let vlie_inference_context::state::JoinedKind::Call(inner) = &j.kind {
                    stack.push(inner);
                }
                continue;
            }
            if arg.has_error(ctx.db) || type_contains_any_postponed(ctx, *arg) {
                return true;
            }
        }
    }
    false
}

/// `supers`, a supertype chain, with each supertype that `declares` a member
/// moved after every later one that extends it and declares one too.
/// A method another supertype overrides is not inherited (JLS 8.4.8,
/// 9.4.1): `HttpClient extends Closeable, LifeCycle`, where
/// `LifeCycle.close()` overrides `Closeable.close()`, has `LifeCycle`'s,
/// which declares no `IOException`.
pub fn overriders_first<'db>(
    ctx: &InferenceContext<'db>,
    supers: &[Type<'db>],
    declares: &dyn Fn(TypeId<'db>) -> bool,
) -> Vec<Type<'db>> {
    let base = |t: Type<'db>| match t.kind(ctx.db) {
        TypeKind::Applied { base, .. } => Some(*base),
        _ => None,
    };
    let declaring: FxHashSet<Type<'db>> = supers
        .iter()
        .copied()
        .filter(|t| base(*t).is_some_and(declares))
        .collect();
    if declaring.len() < 2 {
        return supers.to_vec();
    }
    let super_bases: FxHashMap<Type<'db>, FxHashSet<TypeId<'db>>> = declaring
        .iter()
        .map(|&ty| {
            let bases =
                vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, ty)
                    .iter()
                    .filter_map(|s| base(*s))
                    .collect();
            (ty, bases)
        })
        .collect();
    let mut order = supers.to_vec();
    for _ in 0..order.len() {
        let mut moved = false;
        for i in 0..order.len() {
            if !declaring.contains(&order[i]) {
                continue;
            }
            let Some(b) = base(order[i]) else {
                continue;
            };
            let last_overrider = (i + 1..order.len()).rev().find(|&j| {
                super_bases
                    .get(&order[j])
                    .is_some_and(|bases| bases.contains(&b))
            });
            if let Some(j) = last_overrider {
                let ty = order.remove(i);
                order.insert(j, ty);
                moved = true;
                break;
            }
        }
        if !moved {
            break;
        }
    }
    order
}

/// The segments of the dotted name `receiver` spells, `a.b`, if it is one.
pub fn package_segments<'a, 'db>(
    ctx: &'a InferenceContext<'db>,
    receiver: ExprId<'db>,
) -> Option<Vec<&'a str>> {
    let mut segments: Vec<&str> = Vec::new();
    let mut at = receiver;
    loop {
        match &ctx.bwsm.body.exprs[at] {
            Expr::Path(path) => {
                segments.extend(path.segments.iter().rev().map(smol_str::SmolStr::as_str));
                break;
            }
            Expr::FieldAccess { receiver, name } => {
                segments.push(name.as_str());
                at = *receiver;
            }
            _ => return None,
        }
    }
    segments.reverse();
    Some(segments)
}

/// Record the effective parameter type of each argument, including for
/// function values that have no declaration to record as an invocation.
pub fn record_kotlin_argument_facts<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    candidate: &vlie_inference_context::state::Candidate<'db>,
    args: &[ExprId<'db>],
    params: &[Type<'db>],
    vararg_elem: Option<Type<'db>>,
) {
    let mut arg_pairs = Vec::with_capacity(args.len());
    if candidate.kotlin_mapping.is_some() {
        for (&arg_expr, &param) in args.iter().zip(params.iter()) {
            arg_pairs.push((arg_expr, param));
        }
    } else {
        let fixed = if candidate.varargs {
            params.len().saturating_sub(1)
        } else {
            params.len()
        };
        for (i, &arg_expr) in args.iter().enumerate() {
            let param = if i < fixed {
                params.get(i).copied()
            } else {
                vararg_elem
            };
            if let Some(param) = param {
                arg_pairs.push((arg_expr, param));
            }
        }
    }
    ctx.call_arg_targets.insert(expr_id, arg_pairs);
}

/// Replay deferred assignability checks now that the builder variable is
/// concrete. Each selected use owns its diagnostic at its source range.
pub fn replay_postponed_assignability<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    solved: &[Type<'db>],
) {
    let mut subs = vlie_inference_context::pcla::complete_body_variables(ctx);
    for (i, &ty) in solved.iter().enumerate() {
        if let Ok(idx) = u8::try_from(i)
            && !ty.has_solver_state(ctx.db)
            && !ty.has_error(ctx.db)
        {
            let id = ctx.pcla.variable(expr_id, u16::from(idx));
            subs.insert(id, ty);
        }
    }
    let mut checks = Vec::new();
    for id in subs.keys() {
        if let Some(pending) = vlie_inference_context::pcla::take_checks(ctx, *id) {
            checks.extend(pending);
        }
    }
    if checks.is_empty() {
        return;
    }
    let mut seen_exprs = rustc_hash::FxHashSet::default();
    for check in checks {
        let (stmt_expr, raw_actual, expected) = (check.expr, check.actual, check.expected);
        if seen_exprs.contains(&stmt_expr) {
            continue;
        }
        let substitute = |id: InferVarId, variable: Type<'db>| {
            let Some(&solution) = subs.get(&id) else {
                return variable;
            };
            match variable.nullability(ctx.db) {
                Nullability::Nullable => solution.or_null(ctx.db),
                Nullability::Unknown if solution.nullability(ctx.db) == Nullability::NotNull => {
                    solution.with_top_nullability(ctx.db, Nullability::Unknown)
                }
                _ => solution,
            }
        };
        let actual = replace_infer_vars(ctx.db, raw_actual, &substitute);
        let expected = replace_infer_vars(ctx.db, expected, &substitute);
        if actual.has_infer_var(ctx.db)
            || expected.has_infer_var(ctx.db)
            || actual.has_error(ctx.db)
            || expected.has_error(ctx.db)
        {
            continue;
        }
        seen_exprs.insert(stmt_expr);
        let mut checker = SubtypeChecker::new(ctx.db, ctx.view).with_sam_rule(ctx.sam_rule());
        if checker.is_assignable(actual, expected) {
            continue;
        }
        if let vlie_inference_context::context::DeferredAssignabilityKind::Argument(call) =
            check.kind
        {
            if let Expr::Call { method_name, .. } = &ctx.bwsm.body.exprs[call]
                && ctx.in_progress.reported_calls.insert(call)
            {
                ctx.in_progress
                    .diagnostics
                    .push(vlie_diagnostics::Diagnostic::with_args(
                        vlie_diagnostics::DiagnosticKind::KInapplicableCandidate,
                        ctx.expr_diagnostic_range(call),
                        [method_name.clone()],
                    ));
            }
            continue;
        }
        let nullability_only = {
            let a_nn = vlie_type_hierarchy::kotlin_nullability::non_null(ctx.db, ctx.view, actual);
            let e_nn = Type::new(ctx.db, expected.kind(ctx.db).clone(), Nullability::NotNull);
            SubtypeChecker::new(ctx.db, ctx.view)
                .with_sam_rule(ctx.sam_rule())
                .is_assignable(a_nn, e_nn)
        };
        let range = ctx.expr_diagnostic_range(stmt_expr);
        let printer = ctx.type_printer();
        let (found, want) = (printer.display_type(actual), printer.display_type(expected));
        if !nullability_only {
            ctx.in_progress
                .diagnostics
                .push(vlie_diagnostics::Diagnostic::with_args(
                    vlie_diagnostics::DiagnosticKind::KTypeMismatch,
                    range,
                    [
                        smol_str::SmolStr::new(&found),
                        smol_str::SmolStr::new(&want),
                    ],
                ));
        } else if actual.nullability(ctx.db) == Nullability::Nullable {
            ctx.in_progress
                .diagnostics
                .push(vlie_diagnostics::Diagnostic::with_args(
                    vlie_diagnostics::DiagnosticKind::KNullabilityMismatch,
                    range,
                    [
                        smol_str::SmolStr::new(&found),
                        smol_str::SmolStr::new(&want),
                    ],
                ));
        }
    }
    vlie_inference_context::pcla::remove_checked(ctx, &seen_exprs);
}

/// A call through `super` has no implementation when its selected method is
/// abstract (J07005 / K07005). Read the declaration of the selected member,
/// including inherited and binary members, and keep typing its signature.
pub fn report_abstract_super_call<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) {
    let (receiver, method_name, access) = match &ctx.bwsm.body.exprs[expr_id] {
        Expr::Call {
            receiver: Some(receiver),
            method_name,
            args,
            ..
        } => (
            *receiver,
            method_name,
            vlie_type_overrides::super_members::SuperAccess::Call {
                arguments: args.len(),
            },
        ),
        Expr::FieldAccess { receiver, name } if !vlie_inference_context::utils::is_java(ctx) => (
            *receiver,
            name,
            vlie_type_overrides::super_members::SuperAccess::Property,
        ),
        _ => return,
    };
    if !matches!(ctx.bwsm.body.exprs[receiver], Expr::Super { .. })
        || matches!(
            access,
            vlie_type_overrides::super_members::SuperAccess::Call { .. }
        ) && !ctx
            .method_modifiers(owner, member_index)
            .is_some_and(|modifiers| modifiers.contains(vlie_item_tree::Modifiers::ABSTRACT))
    {
        return;
    }
    let InferTy::Resolved(site) = ctx.receiver_ty(receiver) else {
        return;
    };
    let TypeKind::Applied { base, .. } = site.kind(ctx.db) else {
        return;
    };
    if vlie_type_overrides::super_members::super_member_implementation(
        ctx.db,
        ctx.view,
        ctx.func.file(ctx.db),
        *base,
        vlie_hir_queries::MemberId::new(owner, member_index),
        &vlie_item_tree::Name::new(method_name.as_str()),
        access,
    ) != Some(false)
    {
        return;
    }
    let kind = if vlie_inference_context::utils::is_java(ctx) {
        vlie_diagnostics::DiagnosticKind::AbstractMemberAccessedDirectly
    } else {
        vlie_diagnostics::DiagnosticKind::KAbstractMemberAccessedDirectly
    };
    let mut diagnostic = vlie_diagnostics::Diagnostic::with_args(
        kind,
        ctx.expr_diagnostic_range(expr_id),
        [smol_str::SmolStr::new(method_name.as_str())],
    );
    // javac reports at the selection dot, preserving a separate diagnostic
    // for a receiver used in a static context.
    if vlie_inference_context::utils::is_java(ctx) {
        diagnostic = diagnostic.with_reported_at(ctx.invocation_range(expr_id).start());
    }
    ctx.in_progress.diagnostics.push(diagnostic);
}

/// J90001 / K90001 at the invocation `expr_id` whose incorporation didn't
/// settle (`Solution::unsettled`): a fixpoint over a finite bound set that
/// never settles is a defect of the engine, reported once for the invocation
/// however often its inference runs.
pub fn report_unsettled_inference<'db>(ctx: &mut InferenceContext<'db>, expr_id: ExprId<'db>) {
    let range = ctx.expr_diagnostic_range(expr_id);
    let kind = if vlie_inference_context::utils::is_java(ctx) {
        vlie_diagnostics::DiagnosticKind::JInternalError
    } else {
        vlie_diagnostics::DiagnosticKind::KInternalError
    };
    if ctx
        .in_progress
        .diagnostics
        .iter()
        .any(|d| d.kind == kind && d.range == range)
    {
        return;
    }
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            kind,
            range,
            [
                smol_str::SmolStr::new("type inference"),
                smol_str::SmolStr::new("the bounds of this invocation didn't settle"),
            ],
        ));
}

/// Whether the Java call `arg` resolved to a method that declares no type
/// parameters of its own: no poly expression (JLS 15.12), so its type is
/// the same whatever candidate it is an argument of, and a candidate's type
/// variables read it as they read any standalone argument. `items()` beside
/// a generic `containsInAnyOrder(a)` then gives `assertThat`'s `T` its
/// `List<Item>` before the generic argument is re-typed.
pub fn resolves_to_non_generic_method<'db>(ctx: &InferenceContext<'db>, arg: ExprId<'db>) -> bool {
    if !vlie_inference_context::utils::is_java(ctx) {
        return false;
    }
    let Some((owner, member_index)) = ctx.in_progress.call_resolutions.get(arg).copied().flatten()
    else {
        return false;
    };
    vlie_type_relations::member_parameters::member_parameters(
        ctx.db,
        ctx.fim(),
        owner,
        owner,
        member_index,
    )
    .is_some_and(|read| !read.is_generic())
}

/// Reverse bound.
pub fn reverse_bound(relation: BoundKind) -> BoundKind {
    match relation {
        BoundKind::Lower => BoundKind::Upper,
        BoundKind::Upper => BoundKind::Lower,
        BoundKind::Equal => BoundKind::Equal,
    }
}

/// The modifiers of the top-level source function or property `name` names,
/// none for any other declaration.
pub fn source_modifiers<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
) -> vlie_item_tree::Modifiers {
    let (file, index) = match *name {
        ResolvedName::TopLevelFn { file, item_index } => (file, item_index),
        // A source file's facade numbers its members as the file's items.
        ResolvedName::Member {
            owner,
            member_index,
        } if ctx.type_decl(owner).is_kotlin_file_facade(ctx.db) => match owner.origin(ctx.db) {
            DeclOrigin::Source(file) => (file, member_index),
            _ => return vlie_item_tree::Modifiers::default(),
        },
        _ => return vlie_item_tree::Modifiers::default(),
    };
    let item = ctx
        .db
        .lookup_file(file)
        .and_then(|source| ctx.declarations(source).items.get(index as usize));
    match item {
        Some(vlie_item_tree::Item::Function(function)) => function.modifiers,
        Some(vlie_item_tree::Item::Property(property)) => property.modifiers,
        _ => vlie_item_tree::Modifiers::default(),
    }
}

/// Type arg inner.
pub fn type_arg_inner<'db>(arg: &TypeArg<'db>) -> Option<Type<'db>> {
    match arg {
        TypeArg::Invariant(t) | TypeArg::Covariant(t) | TypeArg::Contravariant(t) => Some(*t),
        TypeArg::Star => None,
    }
}

/// Whether `target_t`'s class, or any type in its supertype closure, declares a
/// member with the given operator convention name for an implicit invoke.
/// Conservative: any member with that name (regardless of the `operator`
/// modifier) counts, so a real operator is never mistaken for missing.
pub fn type_closure_declares_convention<'db>(
    ctx: &InferenceContext<'db>,
    target_t: Type<'db>,
    convention: ConventionName,
) -> bool {
    let name = vlie_item_tree::Name::new(convention.as_str());
    let declares = |t: Type<'db>| match t.kind(ctx.db) {
        TypeKind::Applied { base, .. } => !ctx
            .type_decl(*base)
            .members_named_in(ctx.db, ctx.file_import_map.language, &name)
            .is_empty(),
        _ => false,
    };
    if declares(target_t) {
        return true;
    }
    vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, target_t)
        .iter()
        .copied()
        .any(declares)
}

/// The class and interface types whose members the type variable `owner`'s
/// `index`-th has (JLS 4.4, 4.9): its own class bounds, and those of each
/// type variable it is bounded by, in turn, so `T extends E` with `E extends
/// CharSequence` has `length()`.
pub fn type_param_member_bounds<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    index: u16,
) -> Vec<Type<'db>> {
    let mut out = Vec::new();
    let mut seen = FxHashSet::default();
    let mut pending = vec![(owner, index)];
    while let Some((owner, index)) = pending.pop() {
        if !seen.insert((owner, index)) {
            continue;
        }
        out.extend(resolve_type_param_bound_types(ctx, owner, index));
        let written = vlie_type_hierarchy::declared_bounds::declared_bounds_as_written(
            ctx.db, ctx.view, owner, index,
        )
        .unwrap_or_default();
        for bound in written {
            let parts = match bound.kind(ctx.db) {
                TypeKind::Intersection(parts) => parts.to_vec(),
                _ => vec![bound],
            };
            for part in parts {
                if let TypeKind::TypeParam { owner, index } = part.kind(ctx.db) {
                    pending.push((*owner, *index));
                }
            }
        }
    }
    out
}

/// Read flexible bounds for structural matching, keeping the original leaf types.
pub fn unwrap_structural<'db>(
    db: &'db dyn vlie_salsa::Db,
    mut ty: Type<'db>,
    relation: BoundKind,
) -> Type<'db> {
    loop {
        match ty.kind(db) {
            TypeKind::Flexible { lower, upper } => {
                ty = match relation {
                    BoundKind::Lower | BoundKind::Equal => *lower,
                    BoundKind::Upper => *upper,
                };
            }
            _ => return ty,
        }
    }
}

/// The class of `ty` parameterized by its own type parameters, `HashSet<E>`
/// for any `HashSet<..>`: the type a diamond's constructor is read at with
/// those parameters open, as the generic method a diamond invokes declares
/// them (JLS 15.9.3).
pub fn with_own_type_params<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> Type<'db> {
    let TypeKind::Applied { base, outer, .. } = ty.kind(ctx.db) else {
        return ty;
    };
    let count = vlie_hir_queries::class_type_params(ctx.db, ctx.view, *base).len();
    let args: Box<[TypeArg<'db>]> = (0..count)
        .filter_map(|index| u16::try_from(index).ok())
        .map(|index| {
            TypeArg::Invariant(Type::new(
                ctx.db,
                TypeKind::TypeParam {
                    owner: *base,
                    index,
                },
                Nullability::NotNull,
            ))
        })
        .collect();
    Type::new(
        ctx.db,
        TypeKind::Applied {
            base: *base,
            args,
            outer: *outer,
        },
        ty.nullability(ctx.db),
    )
}
