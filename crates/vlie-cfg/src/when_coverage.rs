// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How far the branches of a Kotlin `when` cover its subject, which flow
//! analysis reads and K22006 reports.

use vlie_common::{KotlinVersion, KotlincChange, TargetVersions};
use vlie_hir::{
    Body, BodyWithSourceMap, DefKind, Expr, ExprId, InferenceResult, MemberId, Narrowing, Pat,
    TypeRefSource, WhenCase,
};
use vlie_infer::SubtypeChecker;
use vlie_salsa::{Db, WellKnownType};
use vlie_types::{Nullability, PrimitiveType, Type, TypeKind};

use crate::exhaustiveness::{base_type_id, has_default_pat, is_subtype_id};

/// How far the branches of a Kotlin `when` with a subject and no `else`
/// cover the values the subject can have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WhenCoverage {
    /// Every value has a branch, or data flow ruled it out.
    Exhaustive,
    /// A value has no branch. `finite` says that the subject is a
    /// `Boolean`, an enum or a sealed type, which kotlinc requires a `when`
    /// statement to cover too.
    Missing { finite: bool },
    /// A type involved didn't resolve or a hierarchy can't be read, so
    /// neither answer is proven.
    Unknown,
}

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
    let mut checker = SubtypeChecker::new(db, vlie_def::ClassViewKey::of_file(db, from));
    let required = required_origin(&vlie_salsa::resolve_target_versions(db, from));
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
            let ty = infer.expr_types.get(*scrutinee)?;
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
                    // A value that names no case covers none, as for
                    // kotlinc. One that didn't resolve could name any.
                    Pat::Literal(expr) => {
                        match when_literal_case(db, from, &bwsm.body, infer, *expr) {
                            Some(case) => conditions.push(WhenCondition::Value(case)),
                            None => {
                                unresolved |= infer
                                    .expr_types
                                    .get(*expr)
                                    .is_none_or(|ty| ty.has_error(db));
                            }
                        }
                    }
                    Pat::TypeTest { negated, .. } => {
                        match infer.type_ref_resolution(&TypeRefSource::Pattern { pat }) {
                            Some(ty) if !ty.has_error(db) => {
                                conditions.push(WhenCondition::Type {
                                    ty,
                                    negated: *negated,
                                });
                            }
                            _ => unresolved = true,
                        }
                    }
                    _ => {}
                }
            }
            for fact in infer.ruled_out(id) {
                match *fact {
                    Narrowing::IsNotType(ty) => {
                        conditions.push(WhenCondition::Type { ty, negated: false });
                    }
                    Narrowing::NotEqualTo(case) => conditions.push(WhenCondition::Value(case)),
                    Narrowing::IsType(_) | Narrowing::NotNull | Narrowing::Null => {}
                }
            }
            // A captured type is recorded as the bound that approximates it.
            let origin = if infer.is_captured_subject(*scrutinee) {
                Origin::Part
            } else {
                Origin::Own
            };
            let subject = subject_components(db, checker.view(), ty, origin);
            let coverage =
                match when_coverage(db, from, &mut checker, subject, required, &conditions) {
                    WhenCoverage::Missing { .. } if unresolved => WhenCoverage::Unknown,
                    coverage => coverage,
                };
            Some((id, coverage))
        })
        .collect()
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
                        .any(|&part| vlie_infer::type_excludes_null(db, view, part));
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
                    vlie_infer::type_parameter_upper_bounds(db, view, *owner, *index)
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
    let mut checker = vlie_infer::checker_for(db, view, parts.iter().copied());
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
        WhenCase::Null => return !negated && ty.nullability(db) == Nullability::Nullable,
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
    let mut pending = if decl.kind(db) == vlie_def::DeclKind::Enum {
        vec![root]
    } else {
        if decl.kind(db) == vlie_def::DeclKind::Error {
            return WhenDomain::Unreadable;
        }
        let Some(subclasses) = vlie_infer::kotlin_sealed_subtypes(db, from, root) else {
            return WhenDomain::Open;
        };
        if !subclasses.complete {
            return WhenDomain::Unreadable;
        }
        if subclasses.includes_self {
            cases.push(WhenCase::Class(root));
        }
        subclasses.types
    };
    let mut seen = rustc_hash::FxHashSet::default();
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
                    matches!(member.kind, vlie_def::MemberDeclKind::EnumConstant { .. })
                        .then_some(WhenCase::Enum(MemberId::new(id, member.member_index)))
                }));
            }
            _ => match vlie_infer::kotlin_sealed_subtypes(db, from, id) {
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
        .is_some_and(|ty| ty.is_nullable_nothing(db))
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
    vlie_infer::when_case(db, from, &body.exprs[expr], member, referenced)
}
