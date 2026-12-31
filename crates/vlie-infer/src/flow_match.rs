// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Type-dependent branch coverage of Java switches and Kotlin `when`s.

use crate::SubtypeChecker;
use crate::context::InferenceContext;
use vlie_common::{KotlinVersion, KotlincChange, TargetVersions};
use vlie_hir::flow::WhenCoverage;
use vlie_hir::{
    Body, BodyWithSourceMap, DefKind, Expr, ExprId, InferenceResult, MemberId, Narrowing, Pat,
    PatId, TypeRefSource, WhenCase,
};
use vlie_salsa::{Db, TypeId, WellKnownType};
use vlie_types::{Nullability, PrimitiveType, Type, TypeKind};

/// Where a component of a subject's type comes from, from the one that every
/// compiler reads to the one that none does. It decides whether a `when`
/// statement has to cover the component's cases.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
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

/// The coverage of each `when` of `bwsm` that has a subject and no `else`.
pub(crate) fn kotlin_when_coverage<'db>(
    db: &'db dyn Db,
    from: vlie_salsa::FileId,
    bwsm: &BodyWithSourceMap<'db>,
    infer: &InferenceResult<'db>,
) -> Vec<(ExprId<'db>, WhenCoverage)> {
    bwsm.body
        .exprs
        .iter()
        .filter_map(|(id, expr)| {
            let Expr::Match { scrutinee, .. } = expr else {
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
            coverage_at(db, from, bwsm, id, &inputs).map(|coverage| (id, coverage))
        })
        .collect()
}

/// The same coverage judgement at the join of an in-progress `when`.
pub(crate) fn in_progress_when_coverage<'db>(
    ctx: &InferenceContext<'db>,
    id: ExprId<'db>,
) -> Option<WhenCoverage> {
    let Expr::Match { scrutinee, .. } = &ctx.bwsm.body.exprs[id] else {
        return None;
    };
    let origin = if crate::walk::is_captured_when_subject(ctx, *scrutinee) {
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
        value_case: &|expr| crate::when_case::case_in_progress(ctx, expr),
        origin,
        ruled_out: if ctx.ruled_out_locals.contains_key(&id) {
            &[]
        } else {
            ctx.ruled_out.get(&id).map_or(&[], Box::as_ref)
        },
    };
    coverage_at(ctx.db, ctx.file, &ctx.bwsm, id, &inputs)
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
    id: ExprId<'db>,
    inputs: &WhenInputs<'_, 'db>,
) -> Option<WhenCoverage> {
    let Expr::Match {
        scrutinee, arms, ..
    } = &bwsm.body.exprs[id]
    else {
        return None;
    };
    if arms
        .iter()
        .any(|arm| arm.guard.is_none() && has_default_pat(&bwsm.body, arm.pat))
    {
        return None;
    }
    // The implicit true of a subjectless when is not a Boolean
    // subject. The read of a subject that the `when` declares has no
    // source either.
    if !matches!(bwsm.body.exprs[*scrutinee], Expr::LocalRef(_)) {
        bwsm.source_map.expr_source(*scrutinee)?.as_ref()?;
    }
    let ty = (inputs.expression_type)(*scrutinee)?;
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
                    unresolved |= (inputs.expression_type)(*expr).is_none_or(|ty| ty.has_error(db));
                }
            },
            Pat::TypeTest { negated, .. } => match (inputs.pattern_type)(pat) {
                Some(ty) if !ty.has_error(db) => conditions.push(WhenCondition::Type {
                    ty,
                    negated: *negated,
                }),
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
    let mut checker = SubtypeChecker::new(db, vlie_def::ClassViewKey::of_file(db, from));
    let subject = subject_components(db, checker.view(), ty, inputs.origin);
    let required = required_origin(&vlie_salsa::resolve_target_versions(db, from));
    Some(
        match when_coverage(db, from, &mut checker, subject, required, &conditions) {
            WhenCoverage::Missing { .. } if unresolved => WhenCoverage::Unknown,
            coverage => coverage,
        },
    )
}

/// Expand a compound subject without recursing through cyclic bounds. Each
/// bound keeps its own nullability. An actual non-null intersection, such
/// as `T & Any`, makes its components and their bounds non-null. `origin` is
/// that of the whole type.
fn subject_components<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    subject: Type<'db>,
    origin: Origin,
) -> Vec<(Type<'db>, Origin)> {
    let mut pending = vec![(subject, false, origin)];
    let mut seen = rustc_hash::FxHashSet::default();
    let mut components = Vec::new();
    while let Some((ty, nonnull, origin)) = pending.pop() {
        if !seen.insert((ty, nonnull, origin)) {
            continue;
        }
        let component = if nonnull {
            ty.with_top_nullability(db, Nullability::NotNull)
        } else {
            ty
        };
        match ty.kind(db) {
            TypeKind::Intersection(parts) => {
                let nonnull = nonnull
                    || parts
                        .iter()
                        .any(|&part| crate::type_excludes_null(db, view, part));
                let implied = implied_parts(db, view, parts, nonnull);
                let own = implied.iter().filter(|&&implied| !implied).count() == 1;
                pending.extend(parts.iter().zip(implied).map(|(&part, implied)| {
                    let part_origin = match (implied, own) {
                        (true, _) => Origin::Implied,
                        (false, true) => origin,
                        (false, false) => origin.max(Origin::Part),
                    };
                    (part, nonnull, part_origin)
                }));
            }
            TypeKind::Flexible { lower, .. } => pending.push((*lower, nonnull, origin)),
            TypeKind::Captured { .. } => {
                let origin = origin.max(Origin::Part);
                pending.extend(ty.captured_upper(db).map(|bound| (bound, nonnull, origin)));
            }
            TypeKind::Alias { expansion, .. } => pending.push((*expansion, nonnull, origin)),
            TypeKind::TypeParam { owner, index } => {
                components.push((component, origin));
                pending.extend(
                    crate::type_parameter_upper_bounds(db, view, *owner, *index)
                        .into_iter()
                        .map(|bound| (bound, nonnull, origin.max(Origin::Bound))),
                );
            }
            _ if !ty.has_error(db) => components.push((component, origin)),
            _ => {}
        }
    }
    components
}

/// Whether each of an intersection's `parts` is a supertype of another one.
/// Of parts that are subtypes of each other the first isn't.
fn implied_parts<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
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
    let mut checker = crate::checker_for(db, view, parts.iter().copied());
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

#[derive(Clone, Copy)]
enum WhenCondition<'db> {
    Value(WhenCase<'db>),
    Type { ty: Type<'db>, negated: bool },
}

/// The finite domain of a subject's component, or why it has none.
enum WhenDomain<'db> {
    Cases(Vec<WhenCase<'db>>),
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
    subject: Vec<(Type<'db>, Origin)>,
    required: Origin,
    conditions: &[WhenCondition<'db>],
) -> WhenCoverage {
    // A subject whose type didn't resolve has no component.
    let mut unknown = subject.is_empty();
    let mut finite = false;
    for (component, origin) in subject {
        let nonnull = component.with_top_nullability(db, Nullability::NotNull);
        // No branch covers an `expect` type, whose actual declaration can
        // add cases, whatever its own hierarchy lists.
        if let Some(base) = base_type_id(db, nonnull)
            && !base.fqn(db).is(WellKnownType::KotlinBoolean)
        {
            let decl = vlie_def::type_decl_in(db, checker.view(), base);
            let modifiers = decl.modifiers(db);
            if modifiers.contains(vlie_def::Modifiers::EXPECT) {
                finite |= origin <= required
                    && (modifiers.contains(vlie_def::Modifiers::SEALED)
                        || decl.kind(db) == vlie_def::DeclKind::Enum);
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
                    let base = vlie_def::canonical_in_view(db, checker.view(), base);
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
    let Some(base) = base_type_id(db, ty) else {
        return false;
    };
    let base = vlie_def::canonical_in_view(db, checker.view(), base);
    if negated {
        !is_subtype_id(db, checker, id, base) && !is_subtype_id(db, checker, base, id)
    } else {
        is_subtype_id(db, checker, id, base)
    }
}

fn when_cases<'db>(db: &'db dyn Db, from: vlie_salsa::FileId, ty: Type<'db>) -> WhenDomain<'db> {
    if matches!(ty.kind(db), TypeKind::Primitive(PrimitiveType::Boolean))
        || base_type_id(db, ty).is_some_and(|id| id.fqn(db).is(WellKnownType::KotlinBoolean))
    {
        return WhenDomain::Cases(vec![WhenCase::Boolean(false), WhenCase::Boolean(true)]);
    }
    let view = vlie_def::ClassViewKey::of_file(db, from);
    let Some(base) = base_type_id(db, ty) else {
        return WhenDomain::Open;
    };
    let root = vlie_def::canonical_in_view(db, view, base);
    let decl = vlie_def::type_decl_from(db, from, root);
    let mut cases = Vec::new();
    let mut seen = rustc_hash::FxHashSet::default();
    let mut pending = if decl.kind(db) == vlie_def::DeclKind::Enum {
        vec![root]
    } else {
        if decl.kind(db) == vlie_def::DeclKind::Error {
            return WhenDomain::Unreadable;
        }
        let Some(subclasses) = crate::kotlin_sealed_subtypes(db, from, root) else {
            return WhenDomain::Open;
        };
        if !subclasses.complete {
            return WhenDomain::Unreadable;
        }
        seen.insert(root);
        if subclasses.includes_self {
            cases.push(WhenCase::Class(root));
        }
        subclasses.types
    };
    while let Some(id) = pending.pop() {
        let id = vlie_def::canonical_in_view(db, view, id);
        if !seen.insert(id) {
            continue;
        }
        let decl = vlie_def::type_decl_from(db, from, id);
        match decl.kind(db) {
            vlie_def::DeclKind::Error => return WhenDomain::Unreadable,
            vlie_def::DeclKind::Enum => {
                cases.extend(decl.members(db).iter().filter_map(|member| {
                    matches!(member.kind, vlie_def::MemberDeclKind::EnumConstant)
                        .then_some(WhenCase::Enum(MemberId::new(id, member.member_index)))
                }));
            }
            _ => match crate::kotlin_sealed_subtypes(db, from, id) {
                Some(children) if !children.complete => return WhenDomain::Unreadable,
                Some(children) => {
                    if children.includes_self {
                        cases.push(WhenCase::Class(id));
                    }
                    pending.extend(children.types);
                }
                None => cases.push(WhenCase::Class(id)),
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
        .is_some_and(|ty| crate::refinements::is_null_only_type(db, ty))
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
    crate::when_case(db, from, &body.exprs[expr], member, referenced)
}

pub(crate) fn expected_exhaustive_switches<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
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
                        vlie_resolve::completion::selector_type_is_enhanced(
                            db,
                            view,
                            ty.capture_upper_bound(db),
                        )
                    })
            }
            _ => false,
        })
        .map(|(id, _)| id)
        .collect()
}

/// Whether a switch pattern or null label requires an enhanced switch.
pub fn has_pattern_or_null_label<'db>(body: &Body<'db>, pat: PatId<'db>) -> bool {
    let mut pending: smallvec::SmallVec<[PatId<'db>; 4]> = smallvec::smallvec![pat];
    while let Some(pat) = pending.pop() {
        match &body.pats[pat] {
            Pat::TypeTest { .. } | Pat::Destructure { .. } => return true,
            Pat::Literal(e) => {
                if matches!(
                    &body.exprs[*e],
                    Expr::Literal(lit) if matches!(lit.kind, vlie_hir::LiteralKind::Null)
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

/// Whether the pattern includes a default branch.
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

/// The base `TypeId` of a nominal (`Applied`) selector type.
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
            vlie_types::Nullability::NotNull,
        )
    };
    checker.is_subtype(mk(sub), mk(sup))
}

#[cfg(test)]
mod tests {
    use vlie_def::{ClassViewKey, resolve_type_id_in_view};
    use vlie_salsa::TestDb;

    use super::*;

    #[test]
    fn negated_non_null_type_test_does_not_cover_null_case() {
        let (mut db, sf) = TestDb::single_kotlin("sealed class Base\nclass Sub : Base()");
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::of_file(db, sf.file_id(db));
        let base_id = resolve_type_id_in_view(db, view, "", "Base").expect("Base");
        let non_null_base = Type::new(
            db,
            TypeKind::Applied {
                base: base_id,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let nullable_base = Type::new(
            db,
            TypeKind::Applied {
                base: base_id,
                args: Box::new([]),
                outer: None,
            },
            Nullability::Nullable,
        );
        let mut checker = SubtypeChecker::new(db, view);
        assert!(!covers(
            db,
            &mut checker,
            WhenCase::Null,
            WhenCondition::Type {
                ty: non_null_base,
                negated: true,
            },
        ));
        assert!(!covers(
            db,
            &mut checker,
            WhenCase::Null,
            WhenCondition::Type {
                ty: nullable_base,
                negated: true,
            },
        ));
        assert!(covers(
            db,
            &mut checker,
            WhenCase::Null,
            WhenCondition::Type {
                ty: nullable_base,
                negated: false,
            },
        ));
        assert!(!covers(
            db,
            &mut checker,
            WhenCase::Null,
            WhenCondition::Type {
                ty: non_null_base,
                negated: false,
            },
        ));
    }

    #[test]
    fn cyclic_sealed_hierarchy_does_not_duplicate_root() {
        let (mut db, sf) = TestDb::single_java(
            "sealed class A extends B permits B {}\nsealed class B extends A permits A {}",
        );
        db.seal_workspace();
        let db = db.db();
        let file = sf.file_id(db);
        let view = ClassViewKey::of_file(db, file);
        let a_id = resolve_type_id_in_view(db, view, "", "A").expect("A");
        let a_ty = Type::new(
            db,
            TypeKind::Applied {
                base: a_id,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let WhenDomain::Cases(cases) = when_cases(db, file, a_ty) else {
            panic!("expected finite sealed cases");
        };
        assert_eq!(
            cases
                .iter()
                .filter(|&&case| case == WhenCase::Class(a_id))
                .count(),
            1,
            "cyclic sealed hierarchy duplicated root in {cases:?}"
        );
    }

    #[test]
    fn deep_or_pattern_checks_without_stack_overflow() {
        let mut body = Body::default();
        let mut wild_or = body.pats.alloc(Pat::Wild);
        for _ in 0..20_000 {
            wild_or = body.pats.alloc(Pat::Or(Box::new([wild_or])));
        }
        assert!(has_default_pat(&body, wild_or));
        assert!(!has_pattern_or_null_label(&body, wild_or));

        let mut test_or = body.pats.alloc(Pat::TypeTest {
            type_ref: vlie_def::TypeRef::Error,
            binding: None,
            negated: false,
        });
        for _ in 0..20_000 {
            test_or = body.pats.alloc(Pat::Or(Box::new([test_or])));
        }
        assert!(has_pattern_or_null_label(&body, test_or));
        assert!(!has_default_pat(&body, test_or));
    }
}
