// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Type-dependent branch coverage of Java switches and Kotlin `when`s.

use vlie_core::{KotlinVersion, KotlincChange, TargetVersions};
use vlie_hir_queries::flow::WhenCoverage;
use vlie_hir_queries::{
    Body, BodyWithSourceMap, DefKind, Expr, ExprId, InferenceResult, MatchArm, MemberId, Narrowing,
    Pat, PatId, TypeRefSource, WhenCase,
};
use vlie_inference_context::context::InferenceContext;
use vlie_salsa::{Db, TypeId, WellKnownType};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeKind};
use vlie_type_relations::SubtypeChecker;

/// Where a component of a subject's type comes from, from the one that every
/// compiler reads to the one that none does. It decides whether a `when`
/// statement has to cover the component's cases.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Origin {
    /// The subject's own class.
    Own,
    /// One of several types of an intersection, or the bound of a captured
    /// type.
    Part,
    /// The bound of a type parameter.
    Bound,
    /// A supertype of another part of the same intersection, which kotlinc
    /// drops from it.
    Implied,
}

/// The last origin whose cases the compiler of `versions` requires a `when`
/// statement to cover.
fn required_origin(versions: &TargetVersions) -> Origin {
    if !versions.kotlinc_has(KotlincChange::WhenOverCompoundType) {
        Origin::Own
    } else if versions.kotlin < KotlinVersion::V2_1 {
        Origin::Part
    } else {
        Origin::Bound
    }
}

/// Computes coverage for each Kotlin `when` in `bwsm` that has a subject and
/// no unguarded `else` arm.
pub fn kotlin_when_coverage<'db>(
    db: &'db dyn Db,
    from: vlie_salsa::FileId,
    bwsm: &BodyWithSourceMap<'db>,
    infer: &InferenceResult<'db>,
) -> Vec<(ExprId<'db>, WhenCoverage)> {
    bwsm.body
        .exprs
        .iter()
        .filter_map(|(id, expr)| {
            let Expr::Match {
                scrutinee, arms, ..
            } = expr
            else {
                return None;
            };
            // A captured type is recorded as the bound that approximates it.
            let origin = if infer.is_captured_subject(*scrutinee) {
                Origin::Part
            } else {
                Origin::Own
            };
            let inputs = WhenInputs {
                expression_type: &|expr| infer.expr_types.get(expr),
                pattern_type: &|pat| infer.type_ref_resolution(&TypeRefSource::Pattern { pat }),
                value_case: &|expr| when_literal_case(db, from, &bwsm.body, infer, expr),
                ruled_out: infer.ruled_out(id),
                origin,
            };
            coverage_at(db, from, bwsm, *scrutinee, arms, &inputs).map(|coverage| (id, coverage))
        })
        .collect()
}

/// Evaluates branch coverage at the join of an in-progress Kotlin `when`.
pub fn in_progress_when_coverage<'db>(
    ctx: &InferenceContext<'db>,
    id: ExprId<'db>,
) -> Option<WhenCoverage> {
    let Expr::Match {
        scrutinee, arms, ..
    } = &ctx.bwsm.body.exprs[id]
    else {
        return None;
    };
    let origin = if vlie_inference_candidate_mapping::captured_type::is_captured_when_subject(
        ctx, *scrutinee,
    ) {
        Origin::Part
    } else {
        Origin::Own
    };
    let inputs = WhenInputs {
        expression_type: &|expr| {
            ctx.table
                .peek_resolved(&ctx.expr_ty(expr), ctx.db)
                .filter(|ty| !ty.has_solver_state(ctx.db))
        },
        pattern_type: &|pat| {
            ctx.in_progress
                .type_ref_resolutions
                .get(&TypeRefSource::Pattern { pat })
                .copied()
        },
        value_case: &|expr| vlie_inference_context::when_case::case_in_progress(ctx, expr),
        origin,
        ruled_out: if ctx.ruled_out_locals.contains_key(&id) {
            &[]
        } else {
            ctx.ruled_out.get(&id).map_or(&[], Box::as_ref)
        },
    };
    coverage_at(ctx.db, ctx.file, &ctx.bwsm, *scrutinee, arms, &inputs)
}

struct WhenInputs<'a, 'db> {
    expression_type: &'a dyn Fn(ExprId<'db>) -> Option<Type<'db>>,
    pattern_type: &'a dyn Fn(PatId<'db>) -> Option<Type<'db>>,
    value_case: &'a dyn Fn(ExprId<'db>) -> Option<WhenCase<'db>>,
    ruled_out: &'a [Narrowing<'db>],
    origin: Origin,
}

fn coverage_at<'db>(
    db: &'db dyn Db,
    from: vlie_salsa::FileId,
    bwsm: &BodyWithSourceMap<'db>,
    scrutinee: ExprId<'db>,
    arms: &[MatchArm<'db>],
    inputs: &WhenInputs<'_, 'db>,
) -> Option<WhenCoverage> {
    if arms
        .iter()
        .any(|arm| arm.guard.is_none() && has_default_pat(&bwsm.body, arm.pat))
    {
        return None;
    }
    // The implicit true of a subjectless when is not a Boolean
    // subject. The read of a subject that the `when` declares has no
    // source either.
    if !matches!(bwsm.body.exprs[scrutinee], Expr::LocalRef(_)) {
        bwsm.source_map.expr_source(scrutinee)?.as_ref()?;
    }
    let ty = (inputs.expression_type)(scrutinee)?;
    let mut patterns: Vec<_> = arms
        .iter()
        .filter(|arm| arm.guard.is_none())
        .map(|arm| arm.pat)
        .collect();
    let mut conditions = Vec::new();
    let mut unresolved = false;
    while let Some(pat) = patterns.pop() {
        match &bwsm.body.pats[pat] {
            Pat::Or(parts) => patterns.extend(parts.iter().copied()),
            Pat::Literal(expr) => match (inputs.value_case)(*expr) {
                Some(case) => conditions.push(WhenCondition::Value(case)),
                None => {
                    unresolved |= !(inputs.expression_type)(*expr).is_some_and(|ty| {
                        vlie_type_views::kotlin_view::type_is_known_for_comparison(db, ty)
                    });
                }
            },
            Pat::TypeTest { negated, .. } => match (inputs.pattern_type)(pat) {
                Some(ty) if vlie_type_views::kotlin_view::type_is_known_for_comparison(db, ty) => {
                    conditions.push(WhenCondition::Type {
                        ty,
                        negated: *negated,
                    });
                }
                _ => unresolved = true,
            },
            _ => {}
        }
    }
    for fact in inputs.ruled_out {
        match *fact {
            Narrowing::IsNotType(ty) => conditions.push(WhenCondition::Type { ty, negated: false }),
            Narrowing::NotEqualTo(case) => conditions.push(WhenCondition::Value(case)),
            Narrowing::IsType(_) | Narrowing::NotNull | Narrowing::Null => {}
        }
    }
    let mut checker =
        SubtypeChecker::new(db, vlie_declaration_index::ClassViewKey::of_file(db, from));
    let subject = subject_components(db, checker.view(), ty, inputs.origin);
    let required = required_origin(&vlie_salsa::resolve_target_versions(db, from));
    Some(
        match when_coverage(db, from, &mut checker, subject, required, &conditions) {
            WhenCoverage::Missing { .. } if unresolved => WhenCoverage::Unknown,
            coverage => coverage,
        },
    )
}

/// Expanded components of a Kotlin `when` subject together with whether any
/// branch of the expansion encountered an unresolved or corrupt type.
struct SubjectComponents<'db> {
    components: Vec<(Type<'db>, Origin)>,
    incomplete: bool,
}

/// Expand a compound subject without recursing through cyclic bounds. Each
/// declared type-parameter bound keeps its own nullability (matching kotlinc's
/// `unwrapTypeParameterAndIntersectionTypes`), while a nullable captured type
/// carries its nullability onto its upper bound when not overridden by a
/// non-null intersection such as `T & Any`. `origin` is that of the whole
/// type.
fn subject_components<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    subject: Type<'db>,
    origin: Origin,
) -> SubjectComponents<'db> {
    #[derive(Copy, Clone, PartialEq, Eq)]
    enum Visit {
        Active,
        Done,
    }
    enum Step<'db> {
        Enter((Type<'db>, bool, Origin)),
        Leave((Type<'db>, bool, Origin)),
    }

    let mut stack = vec![Step::Enter((subject, false, origin))];
    let mut state: rustc_hash::FxHashMap<(Type<'db>, bool, Origin), Visit> =
        rustc_hash::FxHashMap::default();
    let mut components = Vec::new();
    let mut incomplete = false;
    while let Some(step) = stack.pop() {
        let key = match step {
            Step::Leave(done) => {
                state.insert(done, Visit::Done);
                continue;
            }
            Step::Enter(key) => key,
        };
        let (ty, nonnull, origin) = key;
        match state.get(&key) {
            Some(Visit::Active) => {
                if matches!(ty.kind(db), TypeKind::Captured { .. }) {
                    incomplete = true;
                }
                continue;
            }
            Some(Visit::Done) => continue,
            None => {}
        }
        state.insert(key, Visit::Active);
        stack.push(Step::Leave(key));
        let component = if nonnull {
            ty.with_top_nullability(db, Nullability::NotNull)
        } else {
            ty
        };
        match ty.kind(db) {
            TypeKind::Intersection(parts) => {
                if parts.is_empty() {
                    incomplete = true;
                    continue;
                }
                let nonnull = nonnull
                    || parts.iter().any(|&part| {
                        vlie_inference_flow_facts::facts::type_excludes_null(db, view, part)
                    });
                let implied = implied_parts(db, view, parts, nonnull);
                let own = implied.iter().filter(|&&implied| !implied).count() == 1;
                stack.extend(parts.iter().zip(implied).map(|(&part, implied)| {
                    let part_origin = match (implied, own) {
                        (true, _) => Origin::Implied,
                        (false, true) => origin,
                        (false, false) => origin.max(Origin::Part),
                    };
                    Step::Enter((part, nonnull, part_origin))
                }));
            }
            TypeKind::Flexible { lower, .. } => stack.push(Step::Enter((*lower, nonnull, origin))),
            TypeKind::Captured { .. } => {
                let origin = origin.max(Origin::Part);
                match ty.captured_upper(db) {
                    Some(bound) => {
                        let bound = if !nonnull && ty.nullability(db) == Nullability::Nullable {
                            bound.with_top_nullability(db, Nullability::Nullable)
                        } else {
                            bound
                        };
                        stack.push(Step::Enter((bound, nonnull, origin)));
                    }
                    None => incomplete = true,
                }
            }
            TypeKind::TypeParam { owner, index } => {
                if Type::decode_capture_placeholder(*index).is_some() {
                    incomplete = true;
                    continue;
                }
                let Some(bounds) = vlie_type_hierarchy::declared_bounds::declared_bounds_as_written(
                    db, view, *owner, *index,
                ) else {
                    incomplete = true;
                    continue;
                };
                components.push((component, origin));
                let bound_origin = origin.max(Origin::Bound);
                if bounds.is_empty() {
                    let default_bound = vlie_type_views::kotlin_view::builtin(db, view, "Any")
                        .with_top_nullability(db, Nullability::Nullable);
                    stack.push(Step::Enter((default_bound, nonnull, bound_origin)));
                } else {
                    stack.extend(
                        bounds
                            .into_iter()
                            .map(|bound| Step::Enter((bound, nonnull, bound_origin))),
                    );
                }
            }
            _ if vlie_type_views::kotlin_view::type_is_known_for_comparison(db, ty) => {
                components.push((component, origin));
            }
            _ => {
                incomplete = true;
            }
        }
    }
    SubjectComponents {
        components,
        incomplete,
    }
}

/// Whether each of an intersection's `parts` is a supertype of another one.
/// Of parts that are subtypes of each other the first isn't.
fn implied_parts<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    parts: &[Type<'db>],
    nonnull: bool,
) -> Vec<bool> {
    let parts: Vec<_> = parts
        .iter()
        .map(|part| match nonnull {
            true => part.with_top_nullability(db, Nullability::NotNull),
            false => *part,
        })
        .collect();
    let mut checker = vlie_inference_flow_facts::checker_for(db, view, parts.iter().copied());
    let mut implied = Vec::with_capacity(parts.len());
    for (index, &part) in parts.iter().enumerate() {
        implied.push(parts.iter().enumerate().any(|(other, &sub)| {
            other != index
                && checker.is_subtype(sub, part)
                && (other < index || !checker.is_subtype(part, sub))
        }));
    }
    implied
}

#[derive(Copy, Clone)]
enum WhenCondition<'db> {
    Value(WhenCase<'db>),
    Type { ty: Type<'db>, negated: bool },
}

/// The finite domain of a subject's component, or why it has none.
enum WhenDomain<'db> {
    Cases(rustc_hash::FxHashSet<WhenCase<'db>>),
    /// An open type, which only a test of the type or a supertype covers.
    Open,
    /// An enum or sealed hierarchy that can't be read whole.
    Unreadable,
}

/// A subject is covered when one of its components is. A statement has to cover
/// the cases of a component up to the origin `required`.
fn when_coverage<'db>(
    db: &'db dyn Db,
    from: vlie_salsa::FileId,
    checker: &mut SubtypeChecker<'db>,
    subject: SubjectComponents<'db>,
    required: Origin,
    conditions: &[WhenCondition<'db>],
) -> WhenCoverage {
    // A subject whose type didn't resolve, or any incomplete branch of a
    // compound subject, keeps coverage Unknown unless another component proves
    // exhaustiveness.
    let mut unknown = subject.components.is_empty() || subject.incomplete;
    let mut finite = false;
    for (component, origin) in subject.components {
        let nonnull = component.with_top_nullability(db, Nullability::NotNull);
        // No branch covers an `expect` type, whose actual declaration can
        // add cases, whatever its own hierarchy lists.
        if let Some(base) = base_type_id(db, nonnull)
            && !base.fqn(db).is(WellKnownType::KotlinBoolean)
        {
            let decl = vlie_declaration_index::type_decl_in(db, checker.view(), base);
            let modifiers = decl.modifiers(db);
            if modifiers.contains(vlie_item_tree::Modifiers::EXPECT) {
                finite |= origin <= required
                    && (modifiers.contains(vlie_item_tree::Modifiers::SEALED)
                        || decl.kind(db) == vlie_declaration_types::DeclKind::Enum);
                continue;
            }
        }
        let domain = when_cases(db, from, nonnull);
        finite |= origin <= required && matches!(domain, WhenDomain::Cases(_));
        // No branch but a `null` one covers `null`.
        if component.nullability(db) == Nullability::Nullable
            && !conditions
                .iter()
                .any(|&condition| covers(db, checker, WhenCase::Null, condition))
        {
            unknown |= matches!(domain, WhenDomain::Unreadable);
            continue;
        }
        // Nothing has no non-null values to cover.
        if nonnull.is_nothing(db) {
            return WhenCoverage::Exhaustive;
        }
        // The compiler's self/supertype check works even for an open domain,
        // including Boolean's nominal supertypes.
        if conditions.iter().any(|condition| match *condition {
            WhenCondition::Type { ty, negated: false } => {
                if matches!(ty.kind(db), TypeKind::TypeParam { .. }) {
                    nonnull == ty.with_top_nullability(db, Nullability::NotNull)
                } else {
                    checker.is_subtype(nonnull, ty)
                }
            }
            WhenCondition::Value(WhenCase::Class(id)) => {
                base_type_id(db, nonnull).is_some_and(|base| {
                    let base = vlie_declaration_index::canonical_in_view(db, checker.view(), base);
                    is_subtype_id(db, checker, base, id)
                })
            }
            _ => false,
        }) {
            return WhenCoverage::Exhaustive;
        }
        match domain {
            WhenDomain::Cases(cases) => {
                if cases.iter().all(|&case| {
                    conditions
                        .iter()
                        .any(|&condition| covers(db, checker, case, condition))
                }) {
                    return WhenCoverage::Exhaustive;
                }
            }
            WhenDomain::Open => {}
            WhenDomain::Unreadable => unknown = true,
        }
    }
    if unknown {
        WhenCoverage::Unknown
    } else {
        WhenCoverage::Missing { finite }
    }
}

fn covers<'db>(
    db: &'db dyn Db,
    checker: &mut SubtypeChecker<'db>,
    case: WhenCase<'db>,
    condition: WhenCondition<'db>,
) -> bool {
    let WhenCondition::Type { ty, negated } = condition else {
        return matches!(condition, WhenCondition::Value(value) if value == case);
    };
    let id = match case {
        WhenCase::Null => {
            return !negated && ty.nullability(db) == Nullability::Nullable;
        }
        WhenCase::Boolean(_) => return false,
        WhenCase::Class(id) => id,
        WhenCase::Enum(member) => member.owner,
    };
    let Some(base) = condition_type_id(db, checker.view(), ty) else {
        return false;
    };
    if negated {
        !is_subtype_id(db, checker, id, base) && !is_subtype_id(db, checker, base, id)
    } else {
        is_subtype_id(db, checker, id, base)
    }
}

fn condition_type_id<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    mut ty: Type<'db>,
) -> Option<TypeId<'db>> {
    while let TypeKind::Flexible { lower, .. } = ty.kind(db) {
        ty = *lower;
    }
    if matches!(ty.kind(db), TypeKind::Function { .. }) {
        ty = vlie_type_views::function_class::function_class(db, view, ty)?;
    }
    let base = base_type_id(db, ty)?;
    Some(vlie_declaration_index::canonical_in_view(db, view, base))
}

fn when_cases<'db>(db: &'db dyn Db, from: vlie_salsa::FileId, ty: Type<'db>) -> WhenDomain<'db> {
    if matches!(ty.kind(db), TypeKind::Primitive(PrimitiveType::Boolean))
        || base_type_id(db, ty).is_some_and(|id| id.fqn(db).is(WellKnownType::KotlinBoolean))
    {
        return WhenDomain::Cases(
            [WhenCase::Boolean(false), WhenCase::Boolean(true)]
                .into_iter()
                .collect(),
        );
    }
    let view = vlie_declaration_index::ClassViewKey::of_file(db, from);
    let Some(base) = base_type_id(db, ty) else {
        return WhenDomain::Open;
    };
    let root = vlie_declaration_index::canonical_in_view(db, view, base);
    let mut cases = rustc_hash::FxHashSet::default();
    let mut seen = rustc_hash::FxHashSet::default();
    let mut pending = vec![root];
    while let Some(id) = pending.pop() {
        let id = vlie_declaration_index::canonical_in_view(db, view, id);
        if !seen.insert(id) {
            continue;
        }
        let decl = vlie_declaration_index::type_decl_from(db, from, id);
        match decl.kind(db) {
            vlie_declaration_types::DeclKind::Error => return WhenDomain::Unreadable,
            vlie_declaration_types::DeclKind::Enum => {
                cases.extend(decl.members(db).iter().filter_map(|member| {
                    matches!(
                        member.kind,
                        vlie_declaration_types::MemberDeclKind::EnumConstant
                    )
                    .then_some(WhenCase::Enum(MemberId::new(id, member.member_index)))
                }));
            }
            _ => match vlie_type_hierarchy::subtypes::kotlin_sealed_subtypes(db, from, id) {
                Some(children) if !children.complete => return WhenDomain::Unreadable,
                Some(children) => {
                    if children.includes_self {
                        cases.insert(WhenCase::Class(id));
                    }
                    pending.extend(children.types);
                }
                None if id == root => return WhenDomain::Open,
                None => {
                    cases.insert(WhenCase::Class(id));
                }
            },
        }
    }
    if cases.is_empty() {
        WhenDomain::Unreadable
    } else {
        WhenDomain::Cases(cases)
    }
}

fn when_literal_case<'db>(
    db: &'db dyn Db,
    from: vlie_salsa::FileId,
    body: &Body<'db>,
    infer: &InferenceResult<'db>,
    expr: ExprId<'db>,
) -> Option<WhenCase<'db>> {
    // Any expression of the type `Nothing?` names `null`.
    if infer
        .expr_types
        .get(expr)
        .is_some_and(|ty| vlie_inference_flow_facts::is_null_only_type(db, ty))
    {
        return Some(WhenCase::Null);
    }
    let resolution = infer
        .path_resolutions
        .get(expr)
        .or_else(|| infer.field_resolutions.get(expr));
    let member = match resolution.map(|def| def.kind) {
        Some(DefKind::Field(member) | DefKind::Property(member)) => {
            Some((member.owner, member.index))
        }
        _ => None,
    };
    let referenced = infer.named_type(expr).or_else(|| match resolution?.kind {
        DefKind::Type(id) => infer
            .expr_types
            .get(expr)
            .and_then(|ty| base_type_id(db, ty))
            .or(Some(id)),
        _ => None,
    });
    vlie_inference_context::when_case::when_case(db, from, &body.exprs[expr], member, referenced)
}

/// Identifies the Java `switch` expressions and enhanced `switch` statements
/// in `body` that require exhaustiveness checking.
pub fn expected_exhaustive_switches<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    body: &Body<'db>,
    infer: &InferenceResult<'db>,
) -> Vec<ExprId<'db>> {
    body.exprs
        .iter()
        .filter(|(_, expr)| match expr {
            Expr::Match {
                scrutinee,
                arms,
                is_expression,
            } => {
                *is_expression
                    || arms.iter().any(|a| has_pattern_or_null_label(body, a.pat))
                    || infer.expr_types.get(*scrutinee).is_some_and(|ty| {
                        vlie_inference_context::resolution_facts::selector_type_is_enhanced(
                            db, view, ty,
                        )
                    })
            }
            _ => false,
        })
        .map(|(id, _)| id)
        .collect()
}

/// Reports whether `pat` contains a type-test pattern, destructuring record
/// pattern, or `null` literal label that makes a Java `switch` enhanced.
pub fn has_pattern_or_null_label<'db>(body: &Body<'db>, pat: PatId<'db>) -> bool {
    let mut pending: smallvec::SmallVec<[PatId<'db>; 4]> = smallvec::smallvec![pat];
    while let Some(pat) = pending.pop() {
        match &body.pats[pat] {
            Pat::TypeTest { .. } | Pat::Destructure { .. } => return true,
            Pat::Literal(e) => {
                if matches!(
                    &body.exprs[*e],
                    Expr::Literal(lit) if matches!(lit.kind, vlie_hir_queries::LiteralKind::Null)
                ) {
                    return true;
                }
            }
            Pat::Or(pats) => pending.extend(pats.iter().copied()),
            _ => {}
        }
    }
    false
}

/// Reports whether `pat` includes an unconditional wildcard (`default` or
/// `else`) branch.
pub fn has_default_pat(body: &Body<'_>, pat: PatId<'_>) -> bool {
    let mut pending: smallvec::SmallVec<[PatId<'_>; 4]> = smallvec::smallvec![pat];
    while let Some(pat) = pending.pop() {
        match &body.pats[pat] {
            Pat::Wild => return true,
            Pat::Or(pats) => pending.extend(pats.iter().copied()),
            _ => {}
        }
    }
    false
}

/// Extracts the nominal `TypeId` of an `Applied` type, returning `None` for
/// primitives, arrays, type variables, and compound types.
pub fn base_type_id<'db>(db: &'db dyn Db, ty: Type<'db>) -> Option<TypeId<'db>> {
    match ty.kind(db) {
        TypeKind::Applied { base, .. } => Some(*base),
        _ => None,
    }
}

/// Whether `sub` is a subtype of `sup`, comparing bare nominal types by `TypeId`.
fn is_subtype_id<'db>(
    db: &'db dyn Db,
    checker: &mut SubtypeChecker<'db>,
    sub: TypeId<'db>,
    sup: TypeId<'db>,
) -> bool {
    if sub == sup {
        return true;
    }
    let mk = |t: TypeId<'db>| {
        Type::new(
            db,
            TypeKind::Applied {
                base: t,
                args: Box::new([]),
                outer: None,
            },
            vlie_type_model::Nullability::NotNull,
        )
    };
    checker.is_subtype(mk(sub), mk(sup))
}
