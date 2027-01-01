// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Collects argument shapes and visibility verdicts for overload applicability.

use smol_str::SmolStr;
use vlie_hir_queries::ExprId;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_type_model::{CaptureSite, InferTy, Nullability, Type, TypeArg, TypeKind};

use vlie_inference_context::context::InferenceContext;
use vlie_type_relations::SubtypeChecker;

use vlie_inference_context::state::{Candidate, OwnTypeParams};

// ── Overload resolution (JLS §15.12.2 / G1) ──────────────────────────────

/// One overload selection at a call site (JLS 15.12.2): the candidates, the
/// ones selection chose among, which arguments are pertinent, the first
/// phase with an applicable candidate and the most specific of those. The
/// call's typing and its diagnosis both read it, so the selection runs once
/// per call site: a bare call's and a constructor call's in place, and a
/// Java call through a receiver's over the methods of the name its type has,
/// a local or anonymous class's read from its body (`ReceiverSelection`).
/// A call no method applies to is typed through the candidate
/// `CallSelection::typed_candidate` takes from the same selection. A
/// diamond creation's is made among its constructors read as generic
/// methods ([`vlie_inference_context::state::DiamondSelection`]), which its inference and its
/// diagnosis read.
use vlie_inference_context::state::Phase;

/// What javac reports of the candidates of a call that can use none of
/// those that apply.
pub enum AccessVerdict<'db> {
    /// None applies: javac checks access only of an applicable method, so
    /// the call is reported by its arguments alone.
    NoneApplies,
    /// A lone applicable candidate keeps its access error,
    /// `report.access` (J04001).
    Lone,
    /// `Resolve.selectBest` folds each access error into the set of
    /// inapplicable candidates it reports as `cant.apply.symbols`
    /// (JDK-8255968), as these argument types name the call.
    Folded(Vec<Type<'db>>),
}

/// A class instance creation that can access no constructor of its class.
pub struct InaccessibleCreation<'db> {
    pub class: TypeId<'db>,
    pub class_name: smol_str::SmolStr,
    /// The visibility a lone applicable constructor's access error names.
    pub visibility: vlie_item_tree::Visibility,
    pub diamond: bool,
}

/// How one argument, or one result of a conditional or `switch` argument,
/// meets a candidate's formal parameter while applicability is decided.
pub enum Meets<'db> {
    /// It meets the formal, or isn't pertinent to applicability and adds
    /// nothing beyond its shape (JLS 15.12.2.2).
    Yes,
    /// It can't meet the formal.
    No,
    /// It adds constraints over the candidate's own type parameters, which
    /// the candidate's bound set solves with the rest: what it brings, and
    /// the type its pair carries beside it.
    Jointly(vlie_inference_context::state::JoinedKind<'db>, Type<'db>),
    /// It is a standalone expression of this type.
    ByType(Type<'db>),
}

/// Phases.
pub const PHASES: [Phase; 3] = [Phase::Strict, Phase::Loose, Phase::Variable];

/// Whether a candidate's functional arguments can meet its parameters, by
/// how it is invoked (§15.12.2.1).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Potential {
    /// With its parameters as declared: the strict and loose phases.
    pub fixed: bool,
    /// With a variable-arity candidate's parameters expanded to the
    /// arguments' number: the variable-arity phase.
    pub variable: bool,
}

impl Potential {
    /// Whether the candidate is potentially applicable in `phase`.
    pub fn in_phase(self, phase: Phase) -> bool {
        if phase == Phase::Variable {
            self.variable
        } else {
            self.fixed
        }
    }
}

/// How `merge_abstracts` compares two return types, javac's
/// `Types.MostSpecificReturnCheck`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ReturnCheck {
    /// The same type, or two reference types of which the first is a
    /// subtype of the second.
    Subtype,
    /// Return-type-substitutable (JLS 8.4.5): the same type, or two
    /// reference types the first assignable to the second, against the
    /// second's erasure when the signatures differ.
    Substitutable,
}

/// Which of two maximally specific Java candidates JLS 15.12.2.5 picks.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Tie {
    /// The first.
    First,
    /// The second.
    Second,
    /// Neither: the call is ambiguous between them.
    Neither,
}

/// The candidates of `lists` a Java call may use, when some of them are
/// members it may not use and some are: `None` otherwise, as for Kotlin,
/// whose visibility rules are its own.
pub fn accessible_sigs<'db>(
    ctx: &InferenceContext<'db>,
    lists: &[Candidate<'db>],
) -> Option<Vec<Candidate<'db>>> {
    if !vlie_inference_context::utils::is_java(ctx) {
        return None;
    }
    let accessible: Vec<Candidate<'db>> =
        lists.iter().filter(|sig| sig.accessible).cloned().collect();
    (!accessible.is_empty() && accessible.len() < lists.len()).then_some(accessible)
}

/// Resolve an `InferTy` to a concrete `Type` for applicability checks and
/// display — literals take their default type, unsolved variables become
/// `Error`.
pub fn arg_type<'db>(ctx: &InferenceContext<'db>, t: &InferTy<'db>) -> Type<'db> {
    match t {
        InferTy::Resolved(ty) => *ty,
        InferTy::IntLiteral => ctx.value_type(vlie_type_model::PrimitiveType::Int),
        InferTy::LongLiteral => ctx.value_type(vlie_type_model::PrimitiveType::Long),
        InferTy::FloatLiteral => ctx.value_type(vlie_type_model::PrimitiveType::Float),
        InferTy::DoubleLiteral => ctx.value_type(vlie_type_model::PrimitiveType::Double),
        InferTy::Var(_) => Type::new_error(ctx.db),
    }
}

/// Whether the arguments of `candidate` are met uncaptured: a constructor
/// of a generic class, whose parameters a diamond's selection reads with
/// each class type parameter replaced by its bound where javac's
/// applicability inference solves it (ADR-0537). A capture compared with
/// such a stand-in fails where the variable it replaces would take the
/// capture, so `new AsyncExpiry<>(expiry)` with an `Expiry<? super K, ?
/// super V>` argument stays applicable; an explicitly parameterized
/// creation is left uncaptured with it, which can miss a mismatch but never
/// reports one javac doesn't.
pub fn arguments_stay_uncaptured<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &ResolvedName<'db>,
) -> bool {
    let ResolvedName::Member {
        owner,
        member_index,
    } = candidate
    else {
        return false;
    };
    !vlie_hir_queries::class_type_params(ctx.db, ctx.view, *owner).is_empty()
        && ctx
            .type_decl(*owner)
            .member(ctx.db, *member_index)
            .is_some_and(|m| {
                matches!(
                    m.kind,
                    vlie_declaration_types::MemberDeclKind::Constructor { .. }
                )
            })
}

/// JLS 15.27.2 uses the same normal completion rules as statement
/// reachability, including switch fall-through and reachable breaks.
pub fn block_cannot_complete_normally<'db>(ctx: &InferenceContext<'db>, body: ExprId<'db>) -> bool {
    !vlie_name_resolution::completion::can_complete_normally(
        ctx.db,
        ctx.fim(),
        ctx.func,
        &ctx.bwsm,
        body,
    )
}

/// A candidate's own type parameters as they stand in its parameter types —
/// their owner and declared bounds, the declaring class's type variables in
/// a bound taking the site's arguments as the parameters' do — or `None`
/// when neither a parameter nor an extension's receiver names one, as after
/// explicit type arguments took their place.
pub fn candidate_generics<'db>(
    ctx: &InferenceContext<'db>,
    sig: &Candidate<'db>,
) -> Option<(TypeId<'db>, Vec<Vec<Type<'db>>>)> {
    let own = sig.type_params.as_ref()?;
    sig.params
        .iter()
        .chain(&sig.extended)
        .any(|p| p.mentions_type_param_of(ctx.db, own.owner))
        .then(|| (own.owner, own.bounds.clone()))
}

/// A Java argument's type as an invocation's applicability check reads it:
/// capture-converted with the site of its position (JLS 6.5.6.1, 15.12.2.2),
/// as javac's `Attr` types each argument expression with `Types.capture`,
/// so `any.addAll(any)` on a `List<?>` meets the receiver's capture with
/// the argument's own one and fails (ADR-0541). An argument that is itself
/// a capture is checked as its upper bound unless the parameter is that
/// capture (javac's `Resolve.MethodResultInfo.U`, `Types.cvarUpperBound`),
/// so `box(numbers.get(0))` on a `List<? extends Number>` infers
/// `Box<Number>` (ADR-0610). Kotlin arguments are captured separately via
/// `capture_kotlin_type` when entering a Kotlin constraint session.
pub fn captured_argument<'db>(
    ctx: &InferenceContext<'db>,
    arg: Type<'db>,
    param: Type<'db>,
    index: usize,
) -> Type<'db> {
    if !vlie_inference_context::utils::is_java(ctx) || arg == param {
        return arg;
    }
    let site = vlie_type_model::CaptureSite::Argument(u16::try_from(index).unwrap_or(u16::MAX));
    vlie_inference_context::utils::capture_java_type(ctx, arg.capture_upper_bound(ctx.db), site)
}

/// The `InexactVarargsArgument` warning: a variable-arity method applied by
/// fixed arity (JLS 15.12.2.2, 15.12.2.3), whose last argument is `null` or
/// an array other than the varargs parameter's own array type that is also a
/// subtype of the parameter's element type, so the reader can't tell whether
/// it is the array or one element of it (JLS 15.12.4.2). javac reports it
/// with no lint category.
///
/// Only an element type of `Object`, `Cloneable` or `Serializable` takes an
/// array as one element, and `null` is one of any class element type,
/// `Class<?>` included; a parameter whose element type is a type variable is
/// left alone, because its instantiation isn't known here.
pub fn check_inexact_varargs<'db>(
    ctx: &mut InferenceContext<'db>,
    sig: &Candidate<'db>,
    args: &[ExprId<'db>],
    arg_types: &[Type<'db>],
) {
    let db = ctx.db;
    let params = &sig.params;
    if !sig.varargs || params.len() != args.len() {
        return;
    }
    let (Some(&last_param), Some(&last_arg), Some(&last_expr)) =
        (params.last(), arg_types.last(), args.last())
    else {
        return;
    };
    let TypeKind::Array(elem) = last_param.kind(db) else {
        return;
    };
    // The class the element type names, and whether it has no type
    // arguments; `null` is an element of a parameterized element type too,
    // as javac's `Check.checkMethod` reads `isSubtypeUnchecked`.
    let elem_base = match elem.kind(db) {
        TypeKind::Applied { base, args, .. } => Some((*base, args.is_empty())),
        _ => None,
    };
    let inexact = match last_arg.kind(db) {
        TypeKind::Never => last_arg.nullability(db) != Nullability::NotNull && elem_base.is_some(),
        TypeKind::Array(arg_elem) => {
            let Some((elem_base, true)) = elem_base else {
                return;
            };
            let takes_an_array =
                vlie_type_relations::castability::is_array_supertype(db, elem_base);
            // The arrays' erasures must differ; an element that is a type
            // variable erases to its bound, which may be the parameter's
            // own element type, so only a class element is compared.
            let other_class = match arg_elem.kind(db) {
                TypeKind::Applied { base, .. } => *base != elem_base,
                TypeKind::Array(_) => true,
                _ => false,
            };
            takes_an_array && other_class
        }
        _ => false,
    };
    if !inexact {
        return;
    }
    let kind = vlie_diagnostics::DiagnosticKind::InexactVarargsArgument;
    if !ctx.check_enabled(kind) {
        return;
    }
    vlie_runtime::counters::record_check(kind);
    let Some((elem_base, _)) = elem_base else {
        return;
    };
    let elem_name = elem_base
        .fqn(db)
        .class_path
        .last()
        .map(|n| smol_str::SmolStr::new(n.as_str()))
        .unwrap_or_default();
    let range = ctx.expr_diagnostic_range(last_expr);
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            kind,
            range,
            [
                elem_name.clone(),
                smol_str::SmolStr::from(format!("{elem_name}[]")),
            ],
        ));
}

/// Whether `result`'s class is a subclass of `target`'s, as raw types. Only a
/// class target decides: a type variable or wildcard target can take any
/// class, so it never rules a candidate out.
pub fn classes_related<'db>(
    ctx: &InferenceContext<'db>,
    result: Type<'db>,
    target: Type<'db>,
) -> bool {
    let db = ctx.db;
    match (result.kind(db), target.kind(db)) {
        // JLS 4.10.3: no class/interface or primitive is compatible with an
        // array return, and an array is only compatible with Object,
        // Cloneable, Serializable, or a compatible array type (BUG-1014).
        (TypeKind::Applied { .. } | TypeKind::Primitive(_), TypeKind::Array(_))
        | (TypeKind::Array(_), TypeKind::Primitive(_)) => false,
        (TypeKind::Array(_), TypeKind::Applied { base, .. }) => {
            vlie_type_relations::castability::is_array_supertype(db, *base)
        }
        (TypeKind::Array(a), TypeKind::Array(b)) => match (a.kind(db), b.kind(db)) {
            (TypeKind::Primitive(pa), TypeKind::Primitive(pb)) => pa == pb,
            (TypeKind::Primitive(_), _) | (_, TypeKind::Primitive(_)) => false,
            _ => classes_related(ctx, *a, *b),
        },
        (TypeKind::Applied { base: rb, .. }, TypeKind::Applied { base: tb, .. }) => {
            let raw = |base: TypeId<'db>| {
                Type::new(
                    db,
                    TypeKind::Applied {
                        base,
                        args: Box::new([]),
                        outer: None,
                    },
                    vlie_type_model::Nullability::Unknown,
                )
            };
            SubtypeChecker::new(db, ctx.view).is_subtype(raw(*rb), raw(*tb))
        }
        _ => true,
    }
}

/// Every `return` reachable from `root` without crossing into a nested
/// lambda's own body (its `return`s belong to *that* lambda, not the one
/// being classified here) — records whether any has a value, and whether
/// any doesn't, into `has_value`/`has_void`.
pub fn collect_reachable_returns<'db>(
    ctx: &InferenceContext<'db>,
    root: ExprId<'db>,
    has_value: &mut bool,
    has_void: &mut bool,
) {
    use vlie_hir_queries::{HirNode, each_child};
    let mut stack = vec![HirNode::Expr(root)];
    while let Some(node) = stack.pop() {
        if let HirNode::Expr(id) = node {
            match &ctx.bwsm.body.exprs[id] {
                vlie_hir_queries::Expr::Return { value, .. } => {
                    if value.is_some() {
                        *has_value = true;
                    } else {
                        *has_void = true;
                    }
                    continue;
                }
                vlie_hir_queries::Expr::Lambda { .. } => continue,
                _ => {}
            }
        }
        each_child(&ctx.bwsm.body, node, |child| stack.push(child));
    }
}

/// The values of the `return`s reachable from `root` without entering a
/// nested lambda.
pub fn collect_returned_values<'db>(
    ctx: &InferenceContext<'db>,
    root: ExprId<'db>,
    out: &mut Vec<ExprId<'db>>,
) {
    use vlie_hir_queries::{HirNode, each_child};
    let mut stack = vec![HirNode::Expr(root)];
    while let Some(node) = stack.pop() {
        if let HirNode::Expr(id) = node {
            match &ctx.bwsm.body.exprs[id] {
                vlie_hir_queries::Expr::Return { value, .. } => {
                    out.extend(*value);
                    continue;
                }
                vlie_hir_queries::Expr::Lambda { .. } => continue,
                _ => {}
            }
        }
        each_child(&ctx.bwsm.body, node, |child| stack.push(child));
    }
}

/// Whether the compilation of the body gives method diagnostics in javac's
/// compact form (`vlie_salsa::JavacOptions::compact_method_diags`).
pub fn compact_method_diags(ctx: &InferenceContext<'_>) -> bool {
    vlie_salsa::javac_options_of(ctx.db, ctx.func.file(ctx.db)).compact_method_diags()
}

/// Both candidates' parameter types as §15.12.2.5 / javac's
/// `Resolve.mostSpecific` compares them in `phase`: as declared in the
/// fixed-arity phases, where both take the call's `k` arguments; in the
/// variable-arity phase, both candidates expanded symmetrically to
/// `max(k, a.params.len(), b.params.len())` with each tail unwrapped to its
/// element type — so two tails of the same declared length compare element to
/// element (`byte` widens to `short` even though `byte[]` is not a `short[]`),
/// and asymmetric declared lengths (`combine(Collection<? extends T>...)` vs
/// `combine(Collection<? extends T>, T...)` for `k = 1`, or `m(int...)` vs
/// `m(long, long, int...)` for `k = 2`) compare the same length in both
/// directions.
pub fn compared_params<'db>(
    db: &'db dyn vlie_salsa::Db,
    a: &Candidate<'db>,
    b: &Candidate<'db>,
    phase: Phase,
    arity: Option<usize>,
) -> Option<(Vec<Type<'db>>, Vec<Type<'db>>)> {
    if phase != Phase::Variable {
        return (a.params.len() == b.params.len()).then(|| (a.params.clone(), b.params.clone()));
    }
    let target_len = match arity {
        Some(k) if a.varargs && b.varargs => k.max(a.params.len()).max(b.params.len()),
        Some(k) => k,
        None => a.params.len().max(b.params.len()),
    };
    let expand = |sig: &Candidate<'db>| -> Option<Vec<Type<'db>>> {
        if !sig.varargs {
            return (sig.params.len() == target_len).then(|| sig.params.clone());
        }
        let (last, fixed) = sig.params.split_last()?;
        let elem = match last.kind(db) {
            TypeKind::Array(elem) => *elem,
            _ => *last,
        };
        if target_len < fixed.len() {
            return None;
        }
        let mut expanded = fixed.to_vec();
        expanded.resize(target_len, elem);
        Some(expanded)
    };
    Some((expand(a)?, expand(b)?))
}

/// Enforces JLS §18.5.4 parameter-type equality `‹pa = pb›` (nullability-stripped)
/// between a functional interface parameter `pa` of candidate `a` and `pb` of
/// candidate `b`, recording equality instantiations for `b_owner`'s inference
/// variables into `exact`.
pub fn constrain_same_type<'db>(
    db: &'db dyn vlie_salsa::Db,
    b_owner: TypeId<'db>,
    pa: Type<'db>,
    pb: Type<'db>,
    exact: &mut Vec<(u16, Type<'db>)>,
    depth: u8,
) -> bool {
    const MAX_DEPTH: u8 = 32;
    if pa.has_error(db) || pb.has_error(db) {
        return true;
    }
    let pa = pa.with_nullability_stripped(db);
    let pb = pb.with_nullability_stripped(db);
    if !pb.mentions_type_param_of(db, b_owner) {
        return pa == pb;
    }
    if depth >= MAX_DEPTH {
        return false;
    }
    match (pa.kind(db), pb.kind(db)) {
        (_, TypeKind::TypeParam { owner, index }) if *owner == b_owner => {
            exact.push((*index, pa));
            true
        }
        (TypeKind::Array(ea), TypeKind::Array(eb)) => {
            constrain_same_type(db, b_owner, *ea, *eb, exact, depth + 1)
        }
        (
            TypeKind::Applied {
                base: ba,
                args: aa,
                outer: oa,
            },
            TypeKind::Applied {
                base: bb,
                args: ab,
                outer: ob,
            },
        ) if ba == bb && aa.len() == ab.len() => {
            let outer_ok = match (oa, ob) {
                (None, None) => true,
                (Some(oa), Some(ob)) => {
                    constrain_same_type(db, b_owner, *oa, *ob, exact, depth + 1)
                }
                _ => false,
            };
            outer_ok
                && aa.iter().zip(ab.iter()).all(|(xa, xb)| match (xa, xb) {
                    (
                        vlie_type_model::TypeArg::Invariant(ta),
                        vlie_type_model::TypeArg::Invariant(tb),
                    )
                    | (
                        vlie_type_model::TypeArg::Covariant(ta),
                        vlie_type_model::TypeArg::Covariant(tb),
                    )
                    | (
                        vlie_type_model::TypeArg::Contravariant(ta),
                        vlie_type_model::TypeArg::Contravariant(tb),
                    ) => constrain_same_type(db, b_owner, *ta, *tb, exact, depth + 1),
                    (vlie_type_model::TypeArg::Star, vlie_type_model::TypeArg::Star) => true,
                    _ => false,
                })
        }
        _ => false,
    }
}

/// `erasure`, with `depth` type-variable bounds already followed: a
/// cyclic bound (`<A extends B, B extends A>`, an error javac reports
/// itself) erases to `Object` once the chain outgrows every declared type
/// variable.
pub fn erasure_within<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>, depth: u8) -> Type<'db> {
    const MAX_BOUND_CHAIN: u8 = 32;
    match ty.kind(ctx.db) {
        TypeKind::Applied { base, .. } => vlie_type_hierarchy::supertypes::erased_class_type(
            ctx.db,
            ctx.view,
            *base,
            ty.nullability(ctx.db),
        ),
        TypeKind::Array(elem) => Type::new(
            ctx.db,
            TypeKind::Array(erasure_within(ctx, *elem, depth)),
            ty.nullability(ctx.db),
        ),
        TypeKind::TypeParam { owner, index } => {
            let bound = vlie_type_hierarchy::declared_bounds::leftmost_declared_bound(
                ctx.db, ctx.view, *owner, *index,
            )
            .or_else(|| {
                vlie_inference_context::utils::resolve_type_param_bound_types(ctx, *owner, *index)
                    .first()
                    .copied()
            })
            .filter(|_| depth < MAX_BOUND_CHAIN);
            let erased = match bound {
                Some(bound) => erasure_within(ctx, bound, depth + 1),
                None => vlie_inference_context::utils::object_type(ctx.db, ctx.view),
            };
            // A bound that didn't resolve erases to `Error`, which stays
            // not-null whatever the variable's own nullability.
            erased.with_top_nullability(ctx.db, ty.nullability(ctx.db))
        }
        // A capture erases as the type variable it stands for, through its
        // upper bound, and an intersection to its leftmost component.
        TypeKind::Captured { upper, .. } => {
            if depth < MAX_BOUND_CHAIN {
                let upper = ty.captured_upper(ctx.db).unwrap_or(*upper);
                erasure_within(ctx, upper, depth + 1)
            } else {
                vlie_inference_context::utils::object_type(ctx.db, ctx.view)
                    .with_top_nullability(ctx.db, ty.nullability(ctx.db))
            }
        }
        TypeKind::Intersection(parts) => {
            if depth < MAX_BOUND_CHAIN {
                match parts.first() {
                    Some(first) => erasure_within(ctx, *first, depth + 1),
                    None => vlie_inference_context::utils::object_type(ctx.db, ctx.view),
                }
            } else {
                vlie_inference_context::utils::object_type(ctx.db, ctx.view)
                    .with_top_nullability(ctx.db, ty.nullability(ctx.db))
            }
        }
        TypeKind::Flexible { lower, .. } => {
            if depth < MAX_BOUND_CHAIN {
                erasure_within(ctx, *lower, depth + 1)
            } else {
                vlie_inference_context::utils::object_type(ctx.db, ctx.view)
            }
        }
        TypeKind::Function {
            receiver,
            params,
            ret,
            suspend,
        } => {
            if let Some(class) =
                vlie_type_views::function_class::function_class(ctx.db, ctx.view, ty)
            {
                erasure_within(ctx, class, depth)
            } else {
                Type::new(
                    ctx.db,
                    TypeKind::Function {
                        receiver: receiver.map(|r| erasure_within(ctx, r, depth)),
                        params: params
                            .iter()
                            .map(|p| erasure_within(ctx, *p, depth))
                            .collect(),
                        ret: erasure_within(ctx, *ret, depth),
                        suspend: *suspend,
                    },
                    ty.nullability(ctx.db),
                )
            }
        }
        _ => ty,
    }
}

/// A variable-arity candidate's parameters with the trailing array spread
/// into its element type until there are `arity` of them.
pub fn expanded_params<'db>(
    ctx: &InferenceContext<'db>,
    params: &[Type<'db>],
    arity: usize,
) -> Option<Vec<Type<'db>>> {
    let (last, fixed) = params.split_last()?;
    let TypeKind::Array(element) = last.kind(ctx.db) else {
        return None;
    };
    let mut expanded = fixed.to_vec();
    expanded.resize(arity.max(fixed.len()), *element);
    Some(expanded)
}

/// Whether a lambda with `params` declared as `param_types` is explicitly
/// typed (JLS 15.27.1): it has no parameters, or each declares a type other
/// than `var`.
pub fn explicitly_typed(
    params: &[vlie_hir_queries::PatId<'_>],
    param_types: &[Option<vlie_item_tree::TypeRef>],
) -> bool {
    params.is_empty()
        || (param_types.len() == params.len()
            && param_types
                .iter()
                .all(|t| t.as_ref().is_some_and(|t| !t.is_var())))
}

/// Whether an argument is missing from the source. The parser reports it, and
/// neither the list's count nor its types say which method was meant.
pub fn has_missing_argument<'db>(ctx: &InferenceContext<'db>, args: &[ExprId<'db>]) -> bool {
    args.iter()
        .any(|&arg| matches!(ctx.bwsm.body.exprs[arg], vlie_hir_queries::Expr::Missing))
}

/// A Kotlin `_` at an invocation's type argument position leaves that
/// parameter for inference. Its resolved `Error` is not a written witness.
pub fn inferred_type_witness(ty: &vlie_item_tree::TypeRef) -> bool {
    matches!(ty.unannotated(), vlie_item_tree::TypeRef::Named { qualifier, name, type_args, .. }
        if qualifier.is_empty() && name.as_str() == "_" && type_args.is_empty())
}

/// The `(parameter, argument)` pairs of invoking a candidate with `args` in
/// `phase`, or `None` when its arity rules it out.
///
/// By fixed arity a `T...` parameter is taken whole, as `T[]`: `of(arr)` is a
/// phase-1 invocation of `of(T...)` as much as of `of(T)`. A Kotlin `vararg`
/// parameter stores its element type rather than an array type; it takes an
/// array only through a spread, so it has no fixed-arity invocation, and its
/// expanded tail is left to the Kotlin argument-mapping diagnostics rather
/// than checked element-wise here.
pub fn invocation_pairs<'db>(
    db: &'db dyn vlie_salsa::Db,
    params: &[Type<'db>],
    is_vararg: bool,
    args: &[Type<'db>],
    phase: Phase,
) -> Option<Vec<(Type<'db>, Type<'db>)>> {
    let array_tail = params
        .last()
        .is_some_and(|p| matches!(p.kind(db), TypeKind::Array(_)));
    match phase {
        Phase::Strict | Phase::Loose => {
            if args.len() != params.len() || (is_vararg && !array_tail) {
                return None;
            }
            Some(params.iter().copied().zip(args.iter().copied()).collect())
        }
        Phase::Variable => {
            let (last, fixed) = params.split_last()?;
            if !is_vararg || args.len() < fixed.len() {
                return None;
            }
            let mut pairs: Vec<(Type<'db>, Type<'db>)> =
                fixed.iter().copied().zip(args.iter().copied()).collect();
            if let TypeKind::Array(elem) = last.kind(db) {
                pairs.extend(args[fixed.len()..].iter().map(|a| (*elem, *a)));
            }
            Some(pairs)
        }
    }
}

/// Whether the candidate is an abstract method: declared `abstract`, or an
/// interface method with no `default`, `static` or `private` body.
pub fn is_abstract_member<'db>(ctx: &InferenceContext<'db>, candidate: &ResolvedName<'db>) -> bool {
    let ResolvedName::Member {
        owner,
        member_index,
    } = candidate
    else {
        return false;
    };
    let decl = ctx.type_decl(*owner);
    let Some(member) = decl.member(ctx.db, *member_index) else {
        return false;
    };
    if matches!(
        member.kind,
        vlie_declaration_types::MemberDeclKind::Method {
            is_default: true,
            ..
        }
    ) {
        return false;
    }
    let m = member.modifiers;
    m.contains(vlie_item_tree::Modifiers::ABSTRACT)
        || (decl.kind(ctx.db).is_interface_like()
            && !m.contains(vlie_item_tree::Modifiers::DEFAULT)
            && !m.contains(vlie_item_tree::Modifiers::STATIC)
            && member.visibility != vlie_item_tree::Visibility::Private)
}

/// Whether `owner` is an interface or an annotation interface.
pub fn is_interface<'db>(ctx: &InferenceContext<'db>, owner: TypeId<'db>) -> bool {
    matches!(
        ctx.type_decl(owner).kind(ctx.db),
        vlie_declaration_types::DeclKind::Interface
            | vlie_declaration_types::DeclKind::FunInterface
            | vlie_declaration_types::DeclKind::AnnotationDecl
    )
}

/// Whether the candidate is a static member, whose type a raw type leaves as
/// declared (JLS 4.8): `HashMap.ofEntries(entries)` names no raw type.
pub fn is_static_member<'db>(ctx: &InferenceContext<'db>, candidate: &ResolvedName<'db>) -> bool {
    let ResolvedName::Member {
        owner,
        member_index,
    } = candidate
    else {
        return false;
    };
    ctx.type_decl(*owner)
        .member(ctx.db, *member_index)
        .is_some_and(|m| m.modifiers.contains(vlie_item_tree::Modifiers::STATIC))
}

/// Whether a member of the class `owner`, reached from a value of type
/// `site`, has the erasure of its declared type (JLS 4.8): `owner` is
/// generic, its own type parameters or an enclosing instance class's
/// counted, and `site` is raw or reaches `owner` through a supertype some
/// class on the way names raw, as `class RawList extends ArrayList` names
/// `ArrayList`.
pub fn member_of_raw_type<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    site: Type<'db>,
) -> bool {
    vlie_type_hierarchy::supertypes::is_generic_class(ctx.db, ctx.view, owner)
        && vlie_type_relations::override_return::reaches_through_raw_type(
            ctx.db, ctx.view, site, owner,
        )
}

/// The owner of a member candidate's own type parameters and how many it
/// declares, from its source or class-file declaration alike.
pub fn method_type_params<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &ResolvedName<'db>,
) -> Option<(TypeId<'db>, usize)> {
    let (owner, member_index) = match candidate {
        ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => (*owner, *member_index),
        _ => return None,
    };
    if !matches!(
        owner.origin(ctx.db),
        DeclOrigin::Source(_) | DeclOrigin::Bytecode
    ) {
        return None;
    }
    let method_owner =
        vlie_hir_queries::method_type_param_owner(ctx.db, ctx.file, owner, member_index)?;
    let count = ctx.type_decl(method_owner).type_params(ctx.db).len();
    Some((method_owner, count))
}

/// Whether exactly one of `param` and `arg` is primitive — a boxing or
/// unboxing conversion, which strict invocation does not allow
/// (§15.12.2.2). An unknown type decides nothing.
pub fn needs_boxing<'db>(db: &'db dyn vlie_salsa::Db, param: Type<'db>, arg: Type<'db>) -> bool {
    let primitive = |t: Type<'db>| matches!(t.kind(db), TypeKind::Primitive(_));
    let unknown = |t: Type<'db>| matches!(t.kind(db), TypeKind::Error);
    !unknown(param) && !unknown(arg) && primitive(param) != primitive(arg)
}

/// The declaring package of `tid`, falling back to the declaring source file's
/// package for local and anonymous classes (including enum constant bodies),
/// whose synthetic [`vlie_salsa::FqName`] is empty.
pub fn package_of_type(ctx: &InferenceContext<'_>, tid: TypeId<'_>) -> smol_str::SmolStr {
    match tid.origin(ctx.db) {
        vlie_salsa::DeclOrigin::Anonymous { file, .. }
        | vlie_salsa::DeclOrigin::Local { file, .. } => ctx
            .db
            .lookup_file(file)
            .and_then(|sf| ctx.declarations(sf).package.as_ref())
            .map(|pkg| {
                smol_str::SmolStr::new(
                    pkg.0
                        .iter()
                        .map(vlie_item_tree::Name::as_str)
                        .collect::<Vec<_>>()
                        .join("."),
                )
            })
            .unwrap_or_default(),
        _ => tid.fqn(ctx.db).package,
    }
}

/// JLS 5.1.9 permits a raw type to convert to any parameterization of
/// that declaration, including a reifiable one such as Comparable<?>.
pub fn permits_unchecked_conversion<'db>(
    ctx: &InferenceContext<'db>,
    from: Type<'db>,
    to: Type<'db>,
) -> bool {
    vlie_type_relations::override_return::raw_unchecked_conversion(ctx.db, ctx.view, from, to)
}

/// Whether the expression `leaf` is a lambda, a method reference or an open
/// nested generic invocation, whose form decides what it fits (JLS
/// 15.12.2.2).
pub fn read_by_form<'db>(ctx: &InferenceContext<'db>, leaf: ExprId<'db>) -> bool {
    matches!(
        ctx.bwsm.body.exprs[leaf],
        vlie_hir_queries::Expr::Lambda { .. } | vlie_hir_queries::Expr::MethodRef { .. }
    ) || ctx.nested_calls.contains_key(&leaf)
}

/// The candidate a call no candidate applies to is typed through, among
/// `candidates` as the call's explicit type arguments make them
/// ([`with_type_args_applied`]): the first that takes `arg_count`
/// arguments, an accessible one preferred and then one those type
/// arguments fit, so the call is typed through neither a method it can't
/// access nor one its type arguments put outside its bounds while another
/// stands, either of which would report what the call's diagnosis already
/// does. Its arity is the one fact about the call selection already knows,
/// so a candidate of another arity never solves the call's arguments
/// against parameters they don't meet (JLS 15.12.2.1).
pub fn recovery_candidate<'a, 'db>(
    candidates: &'a [Candidate<'db>],
    arg_count: usize,
) -> Option<&'a Candidate<'db>> {
    candidates
        .iter()
        .filter(|c| c.takes_arity(arg_count))
        .min_by_key(|c| (!c.accessible, !c.type_args_fit()))
}

/// Whether one of `a` and `b` names the other's class among its supertypes,
/// type arguments aside.
pub fn related_interfaces<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    a: Type<'db>,
    b: Type<'db>,
) -> bool {
    let (TypeKind::Applied { base: base_a, .. }, TypeKind::Applied { base: base_b, .. }) =
        (a.kind(db), b.kind(db))
    else {
        return true;
    };
    let reaches = |from: Type<'db>, to: TypeId<'db>| {
        vlie_type_hierarchy::supertypes::parameterized_supertypes(db, view, from)
            .iter()
            .any(|s| matches!(s.kind(db), TypeKind::Applied { base, .. } if *base == to))
    };
    base_a == base_b || reaches(a, *base_b) || reaches(b, *base_a)
}

/// `t`, a type of the candidate `from`, with `from`'s own type parameters
/// renamed to those of `to` by position; `t` itself unless both are generic
/// with as many type parameters.
pub fn rename_type_params<'db>(
    ctx: &InferenceContext<'db>,
    from: &Candidate<'db>,
    to: &Candidate<'db>,
    t: Type<'db>,
) -> Type<'db> {
    match (&from.type_params, &to.type_params) {
        (Some(f), Some(o)) if f.names.len() == o.names.len() => {
            vlie_inference_context::context::rename_owner_type_params(
                ctx.db,
                f.owner,
                o.owner,
                o.names.len(),
                t,
                Some(Type::new_error(ctx.db)),
            )
        }
        _ => t,
    }
}

/// Report varargs mismatch.
pub fn report_varargs_mismatch<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    method_name: &str,
    i: usize,
    want: String,
    got: String,
) {
    let range = ctx.invocation_range(expr_id);
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::VarargsArgumentMismatch,
            range,
            [
                SmolStr::new((i + 1).to_string()),
                SmolStr::new(method_name),
                SmolStr::new(want),
                SmolStr::new(got),
            ],
        ));
}

/// The result expressions `arg` stands for in an invocation context: each
/// leaf operand of a conditional expression (JLS 15.25.3), each result of a
/// `switch` expression (JLS 15.28.1), or `arg` itself, as javac's
/// `ArgumentAttr` checks a conditional's and a switch's results one by one.
pub fn result_leaves<'db>(ctx: &InferenceContext<'db>, arg: ExprId<'db>) -> Vec<ExprId<'db>> {
    let mut leaves = Vec::new();
    let mut work = vec![arg];
    while let Some(e) = work.pop() {
        match &ctx.bwsm.body.exprs[e] {
            vlie_hir_queries::Expr::If {
                then_branch,
                else_branch: Some(else_branch),
                ..
            } => {
                // JLS 15.25.2: a numeric conditional expression (both operands
                // primitive numeric, a literal still at its default type
                // included, or unboxable numeric wrappers) is a standalone
                // expression whose type is binary numeric promotion of its
                // branches, never a poly conditional split per branch. A
                // Kotlin `if` promotes nothing, so each branch stays a result.
                let numeric_branch = |b: ExprId<'db>| {
                    vlie_inference_context::utils::unboxed_primitive_infer(ctx.db, &ctx.expr_ty(b))
                        .is_some_and(|p| p != vlie_type_model::PrimitiveType::Boolean)
                };
                if vlie_inference_context::utils::is_java(ctx)
                    && numeric_branch(*then_branch)
                    && numeric_branch(*else_branch)
                {
                    leaves.push(e);
                } else {
                    work.push(*else_branch);
                    work.push(*then_branch);
                }
            }
            vlie_hir_queries::Expr::Match {
                arms,
                is_expression: true,
                ..
            } => {
                let results = vlie_inference_context::context::switch_results(&ctx.bwsm.body, arms);
                work.extend(results.into_iter().rev());
            }
            _ => leaves.push(e),
        }
    }
    leaves
}

/// The candidate that isn't a function, a local, a type or a package: the
/// name's one meaning, which needs no overload choice. A top-level function
/// is chosen among its overloads as a member is.
pub fn sole_meaning<'a, 'db>(candidates: &'a [ResolvedName<'db>]) -> Option<&'a ResolvedName<'db>> {
    candidates.iter().find(|candidate| {
        matches!(
            candidate,
            ResolvedName::Local(_)
                | ResolvedName::Captured { .. }
                | ResolvedName::Type(_)
                | ResolvedName::Package(_)
        )
    })
}

/// Whether the lambda result `value` is a standalone expression of a
/// primitive type (`Some(true)`) or a standalone expression of a reference
/// type or a poly expression (`Some(false)`), as JLS 15.12.2.5 reads a
/// lambda's results; `None` when its type isn't known. A poly expression's
/// type is never primitive: a generic method's result is a reference, and a
/// conditional of primitive operands is a standalone one (JLS 15.25).
pub fn standalone_primitive_result<'db>(
    ctx: &InferenceContext<'db>,
    value: ExprId<'db>,
) -> Option<bool> {
    if matches!(
        ctx.bwsm.body.exprs[value],
        vlie_hir_queries::Expr::Lambda { .. } | vlie_hir_queries::Expr::MethodRef { .. }
    ) {
        return Some(false);
    }
    match ctx.expr_ty(value) {
        InferTy::IntLiteral
        | InferTy::LongLiteral
        | InferTy::FloatLiteral
        | InferTy::DoubleLiteral => Some(true),
        InferTy::Var(_) => None,
        InferTy::Resolved(ty) => match ty.kind(ctx.db) {
            TypeKind::Primitive(_) => Some(true),
            TypeKind::Error | TypeKind::Unit => None,
            _ => Some(false),
        },
    }
}

/// The candidate `sig` as the call's explicit type arguments `witnesses`
/// make it (JLS 15.12.2.1), when its own type parameters `own` are as many:
/// the arguments take the type parameters' place before applicability is
/// tested, so `C.<Class<?>>is(Void.class)` meets `is(T)` as `is(Class<?>)`
/// and `is(Class<T>)` as `is(Class<Class<?>>)`. Each language's rule for a
/// candidate the arguments don't fit is its own
/// (`vlie_inference_functional::java_poly_arguments::with_explicit_type_args`,
/// `vlie_inference_candidate_mapping::kotlin_candidate_members::with_explicit_type_args`).
pub fn with_type_args_applied<'db>(
    ctx: &InferenceContext<'db>,
    sig: &Candidate<'db>,
    own: &OwnTypeParams<'db>,
    witnesses: &[Type<'db>],
) -> Candidate<'db> {
    let mut applied = sig.clone();
    for p in &mut applied.params {
        *p = vlie_inference_context::utils::substitute_type_params(ctx, own.owner, *p, witnesses);
    }
    applied.result = applied.result.map(|t| {
        vlie_inference_context::utils::substitute_type_params(ctx, own.owner, t, witnesses)
    });
    applied
}

/// With unknown parts within.
pub fn with_unknown_parts_within<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
    made: &mut u16,
    depth: u8,
) -> Type<'db> {
    const MAX_DEPTH: u8 = 32;
    let db = ctx.db;
    if !ty.has_error(db) {
        return ty;
    }
    let kind = match ty.kind(db) {
        TypeKind::Array(elem) if depth < MAX_DEPTH => {
            TypeKind::Array(with_unknown_parts_within(ctx, *elem, made, depth + 1))
        }
        TypeKind::Applied { base, args, outer }
            if depth < MAX_DEPTH && !matches!(base.origin(db), DeclOrigin::Error) =>
        {
            TypeKind::Applied {
                base: *base,
                args: args
                    .iter()
                    .map(|arg| match arg {
                        TypeArg::Invariant(t) => {
                            TypeArg::Invariant(with_unknown_parts_within(ctx, *t, made, depth + 1))
                        }
                        TypeArg::Covariant(t) => {
                            TypeArg::Covariant(with_unknown_parts_within(ctx, *t, made, depth + 1))
                        }
                        TypeArg::Contravariant(t) => TypeArg::Contravariant(
                            with_unknown_parts_within(ctx, *t, made, depth + 1),
                        ),
                        TypeArg::Star => TypeArg::Star,
                    })
                    .collect(),
                outer: outer.map(|o| with_unknown_parts_within(ctx, o, made, depth + 1)),
            }
        }
        _ => {
            let index = *made;
            *made = made.saturating_add(1);
            TypeKind::Captured {
                owner: TypeId::new(
                    db,
                    DeclOrigin::Error,
                    FqName::from_segments("<unresolved>", &[]),
                ),
                index,
                upper: vlie_inference_context::utils::object_type(db, ctx.view),
                lower: None,
                site: CaptureSite::Receiver,
                siblings: Box::default(),
            }
        }
    };
    Type::new(db, kind, ty.nullability(db))
}

/// The explicit type arguments written at the invocation `expr_id`: a
/// method call's, `this(..)` and `super(..)` included, `C.<String>m(..)`,
/// and a class instance creation's constructor type arguments,
/// `new <String>C(..)` and `new <String>C(..) { }` (JLS 15.9). Empty for
/// any other expression.
pub fn written_type_args<'a, 'db>(
    ctx: &'a InferenceContext<'db>,
    expr_id: ExprId<'db>,
) -> &'a [vlie_item_tree::TypeRef] {
    match &ctx.bwsm.body.exprs[expr_id] {
        vlie_hir_queries::Expr::Call { type_args, .. }
        | vlie_hir_queries::Expr::New { type_args, .. }
        | vlie_hir_queries::Expr::NewAnonymous { type_args, .. } => type_args,
        _ => &[],
    }
}
