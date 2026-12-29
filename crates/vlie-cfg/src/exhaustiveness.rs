// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java switch exhaustiveness diagnostics and Kotlin `when` CFG coverage.
//!
//! Java diagnostic coverage uses the HIR patterns and inferred types of
//! `Expr::Match`. Kotlin tests `when` conditions against its subject domain.

mod java;

use vlie_common::{Diagnostic, DiagnosticKind};
use vlie_hir::{
    Body, BodySourceMap, BodyWithSourceMap, DefKind, Expr, ExprId, InferenceResult, LiteralKind,
    MemberId, Pat, PatId, TypeRefSource,
};
use vlie_infer::SubtypeChecker;
use vlie_resolve::import_map::file_import_map;
use vlie_salsa::{Db, TypeId, WellKnownType};
use vlie_types::{Nullability, PrimitiveType, Type, TypeKind};

/// Emit `J22001` and `J22002` for Java switches with a known uncovered
/// selector value.
pub(crate) fn collect_exhaustiveness<'db>(
    db: &'db dyn Db,
    func: vlie_hir::FunctionLoc<'db>,
    body: &Body<'db>,
    source_map: &BodySourceMap<'db>,
    infer: &InferenceResult<'db>,
    expected_exhaustive: &rustc_hash::FxHashSet<ExprId<'db>>,
    out: &mut Vec<Diagnostic>,
) {
    let Some(file) = db.lookup_file(func.file(db)) else {
        return;
    };
    let fim = file_import_map(db, file);
    let coverage = java::Coverage::new(db, func, &fim, body, infer, file.file_id(db));
    for (expr_id, expr) in body.exprs.iter() {
        let Expr::Match {
            scrutinee,
            arms,
            is_expression,
        } = expr
        else {
            continue;
        };
        let kind = if *is_expression {
            DiagnosticKind::NonExhaustiveSwitchExpression
        } else if expected_exhaustive.contains(&expr_id) {
            DiagnosticKind::NonExhaustiveSwitchStatement
        } else {
            // Legacy constant switch statements need not be exhaustive.
            continue;
        };
        let Some(ty) = infer.expr_types.get(*scrutinee) else {
            continue;
        };
        if coverage.covers(ty.capture_upper_bound(db), arms) != Some(false) {
            continue;
        }
        if let Some(ptr) = source_map
            .expr_map_back
            .get(expr_id)
            .and_then(|p| p.as_ref())
        {
            out.push(Diagnostic::new(kind, ptr.range));
        }
    }
}

/// The Java switches that must be exhaustive, and so complete normally only
/// through their arms (JLS 14.11.1.1, 14.22): every switch expression, and an
/// enhanced switch statement (JLS 14.11.2), which has a pattern or `null`
/// label or a selector type that is none of `char`, `byte`, `short`, `int`,
/// their boxes, `String` and an enum.
///
/// A selector whose type didn't resolve makes no switch enhanced, because a
/// statement taken as exhaustive loses its edge past the arms and a guess
/// there reports the code after it as unreachable. `view` is the class view
/// of the body's compilation, which reads a library selector class
/// (ADR-0620).
pub fn expected_exhaustive_switches<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    body: &Body<'db>,
    infer: &InferenceResult<'db>,
) -> rustc_hash::FxHashSet<ExprId<'db>> {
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

/// Kotlin matches with proven subject coverage. The compiler tests each
/// resolved upper bound or intersection component as a possible domain.
pub(crate) fn exhaustive_whens<'db>(
    db: &'db dyn Db,
    from: vlie_salsa::FileId,
    bwsm: &BodyWithSourceMap<'db>,
    infer: &InferenceResult<'db>,
) -> rustc_hash::FxHashSet<ExprId<'db>> {
    let mut checker = SubtypeChecker::new(db, vlie_def::ClassViewKey::of_file(db, from));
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
            // The implicit true of a subjectless when is not a Boolean subject.
            bwsm.source_map.expr_map_back.get(*scrutinee)?.as_ref()?;
            let ty = infer.expr_types.get(*scrutinee)?;
            let mut patterns: Vec<_> = arms
                .iter()
                .filter(|arm| arm.guard.is_none())
                .map(|arm| arm.pat)
                .collect();
            let mut conditions = Vec::new();
            while let Some(pat) = patterns.pop() {
                match &bwsm.body.pats[pat] {
                    Pat::Or(parts) => patterns.extend(parts.iter().copied()),
                    Pat::Literal(expr) => {
                        if let Some(case) = when_literal_case(db, from, &bwsm.body, infer, *expr) {
                            conditions.push(WhenCondition::Value(case));
                        }
                    }
                    Pat::TypeTest { negated, .. } => {
                        if let Some(ty) = infer.type_ref_resolution(&TypeRefSource::Pattern { pat })
                            && !ty.has_error(db)
                        {
                            conditions.push(WhenCondition::Type {
                                ty,
                                negated: *negated,
                            });
                        }
                    }
                    _ => {}
                }
            }
            let subject = subject_components(db, checker.view(), ty);
            when_covers_subject(db, from, &mut checker, subject, &conditions).then_some(id)
        })
        .collect()
}

/// Expand a compound subject without recursing through cyclic bounds. Each
/// bound keeps its own nullability. An actual non-null intersection, such
/// as `T & Any`, makes its components and their bounds non-null.
fn subject_components<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    subject: Type<'db>,
) -> Vec<Type<'db>> {
    let mut pending = vec![(subject, false)];
    let mut seen = rustc_hash::FxHashSet::default();
    let mut components = Vec::new();
    while let Some((ty, nonnull)) = pending.pop() {
        if !seen.insert((ty, nonnull)) {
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
                pending.extend(parts.iter().map(|&part| (part, nonnull)));
            }
            TypeKind::Flexible { lower, .. } => pending.push((*lower, nonnull)),
            TypeKind::Captured { .. } => {
                pending.extend(ty.captured_upper(db).map(|bound| (bound, nonnull)));
            }
            TypeKind::Alias { expansion, .. } => pending.push((*expansion, nonnull)),
            TypeKind::TypeParam { owner, index } => {
                components.push(component);
                pending.extend(
                    vlie_infer::type_parameter_upper_bounds(db, view, *owner, *index)
                        .into_iter()
                        .map(|bound| (bound, nonnull)),
                );
            }
            _ if !ty.has_error(db) => components.push(component),
            _ => {}
        }
    }
    components
}

#[derive(Clone, Copy)]
enum WhenCondition<'db> {
    Value(WhenCase<'db>),
    Type { ty: Type<'db>, negated: bool },
}

/// One alternative in the finite domain of a Kotlin when subject.
#[derive(Clone, Copy, PartialEq, Eq)]
enum WhenCase<'db> {
    Boolean(bool),
    Null,
    Class(TypeId<'db>),
    Enum(MemberId<'db>),
}

fn when_covers_subject<'db>(
    db: &'db dyn Db,
    from: vlie_salsa::FileId,
    checker: &mut SubtypeChecker<'db>,
    subject: Vec<Type<'db>>,
    conditions: &[WhenCondition<'db>],
) -> bool {
    subject.into_iter().any(|component| {
        if component.nullability(db) == Nullability::Nullable
            && !conditions
                .iter()
                .any(|&condition| WhenCase::Null.covered_by(db, checker, condition))
        {
            return false;
        }
        let nonnull = component.with_top_nullability(db, Nullability::NotNull);
        if let Some(base) = base_type_id(db, nonnull)
            && !base.fqn(db).is(WellKnownType::KotlinBoolean)
            && vlie_def::type_decl_in(db, checker.view(), base)
                .modifiers(db)
                .contains(vlie_def::Modifiers::EXPECT)
        {
            return false;
        }
        // Nothing has no non-null values to cover.
        if nonnull.is_nothing(db) {
            return true;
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
            return true;
        }
        when_cases(db, from, nonnull).is_some_and(|cases| {
            cases.iter().all(|case| {
                conditions
                    .iter()
                    .any(|condition| case.covered_by(db, checker, *condition))
            })
        })
    })
}

impl<'db> WhenCase<'db> {
    fn covered_by(
        self,
        db: &'db dyn Db,
        checker: &mut SubtypeChecker<'db>,
        condition: WhenCondition<'db>,
    ) -> bool {
        let WhenCondition::Type { ty, negated } = condition else {
            return matches!(condition, WhenCondition::Value(case) if self == case);
        };
        let id = match self {
            Self::Null => return !negated && ty.nullability(db) == Nullability::Nullable,
            Self::Boolean(_) => return false,
            Self::Class(id) => id,
            Self::Enum(member) => member.owner,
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
}

fn when_cases<'db>(
    db: &'db dyn Db,
    from: vlie_salsa::FileId,
    ty: Type<'db>,
) -> Option<Vec<WhenCase<'db>>> {
    if matches!(ty.kind(db), TypeKind::Primitive(PrimitiveType::Boolean))
        || base_type_id(db, ty).is_some_and(|id| id.fqn(db).is(WellKnownType::KotlinBoolean))
    {
        return Some(vec![WhenCase::Boolean(false), WhenCase::Boolean(true)]);
    }
    let view = vlie_def::ClassViewKey::of_file(db, from);
    let root = vlie_def::canonical_in_view(db, view, base_type_id(db, ty)?);
    let decl = vlie_def::type_decl_from(db, from, root);
    let mut cases = Vec::new();
    let mut pending = if decl.kind(db) == vlie_def::DeclKind::Enum {
        vec![root]
    } else {
        let subclasses = vlie_infer::kotlin_sealed_subtypes(db, from, root)?;
        if !subclasses.complete {
            return None;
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
            vlie_def::DeclKind::Error => return None,
            vlie_def::DeclKind::Enum => {
                cases.extend(decl.members(db).iter().filter_map(|member| {
                    matches!(member.kind, vlie_def::MemberDeclKind::EnumConstant { .. })
                        .then_some(WhenCase::Enum(MemberId::new(id, member.member_index)))
                }));
            }
            _ => match vlie_infer::kotlin_sealed_subtypes(db, from, id) {
                Some(children) if !children.complete => return None,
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
    (!cases.is_empty()).then_some(cases)
}

fn when_literal_case<'db>(
    db: &'db dyn Db,
    from: vlie_salsa::FileId,
    body: &Body<'db>,
    infer: &InferenceResult<'db>,
    expr: ExprId<'db>,
) -> Option<WhenCase<'db>> {
    if let Expr::Literal(literal) = &body.exprs[expr] {
        return match literal.kind {
            LiteralKind::Bool(value) => Some(WhenCase::Boolean(value)),
            LiteralKind::Null => Some(WhenCase::Null),
            _ => None,
        };
    }
    let view = vlie_def::ClassViewKey::of_file(db, from);
    let resolution = infer
        .path_resolutions
        .get(expr)
        .or_else(|| infer.field_resolutions.get(expr));
    if let Some(DefKind::Field(member) | DefKind::Property(member)) = resolution.map(|def| def.kind)
    {
        let owner = vlie_def::canonical_in_view(db, view, member.owner);
        let decl = vlie_def::type_decl_from(db, from, owner);
        return decl
            .member(db, member.index)
            .filter(|m| matches!(m.kind, vlie_def::MemberDeclKind::EnumConstant { .. }))
            .map(|_| WhenCase::Enum(MemberId::new(owner, member.index)));
    }
    let id = infer.named_type(expr).or_else(|| match resolution?.kind {
        DefKind::Type(id) => infer
            .expr_types
            .get(expr)
            .and_then(|ty| base_type_id(db, ty))
            .or(Some(id)),
        _ => None,
    })?;
    let id = vlie_def::canonical_in_view(db, view, id);
    matches!(
        vlie_def::type_decl_from(db, from, id).kind(db),
        vlie_def::DeclKind::Object | vlie_def::DeclKind::CompanionObject
    )
    .then_some(WhenCase::Class(id))
}

pub(crate) fn has_pattern_or_null_label<'db>(body: &Body<'db>, pat: PatId<'db>) -> bool {
    match &body.pats[pat] {
        Pat::TypeTest { .. } | Pat::Destructure { .. } => true,
        Pat::Literal(e) => matches!(
            &body.exprs[*e],
            Expr::Literal(lit) if matches!(lit.kind, vlie_hir::LiteralKind::Null)
        ),
        Pat::Or(pats) => pats.iter().any(|p| has_pattern_or_null_label(body, *p)),
        _ => false,
    }
}

fn has_default_pat(body: &Body<'_>, pat: PatId<'_>) -> bool {
    match &body.pats[pat] {
        Pat::Wild => true,
        Pat::Or(pats) => pats.iter().any(|p| has_default_pat(body, *p)),
        _ => false,
    }
}

/// The base `TypeId` of a nominal (`Applied`) selector type.
fn base_type_id<'db>(db: &'db dyn Db, ty: Type<'db>) -> Option<TypeId<'db>> {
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
