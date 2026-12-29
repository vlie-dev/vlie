// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java switch exhaustiveness diagnostics and Kotlin `when` CFG coverage.
//!
//! Java diagnostic coverage is computed over the HIR `Expr::Match` against the selector's
//! domain: the enum-constant set, or the sealed permits-closure. Following the
//! theme's contract, when the selector type is unresolved, is not an
//! enum/sealed type, or its hierarchy cannot be read, the switch is **assumed
//! exhaustive** and skipped — a missing fact never produces a false positive.

use std::collections::BTreeSet;

use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind};
use vlie_hir::{
    Body, BodySourceMap, BodyWithSourceMap, DefKind, Expr, ExprId, FunctionLoc, InferenceResult,
    LiteralKind, MatchArm, MemberId, Pat, PatId, TypeRefSource,
};
use vlie_infer::SubtypeChecker;
use vlie_resolve::import_map::{FileImportMap, file_import_map};
use vlie_resolve::resolve_type_ref_to_id;
use vlie_salsa::{Db, TypeId, WellKnownType};
use vlie_types::{Nullability, PrimitiveType, Type, TypeKind};

/// Emit `J22001` (`NonExhaustiveSwitchExpression`) for every switch *expression*
/// over an enum whose cases do not cover the constant set and that has no
/// `default`.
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
    // Case-pattern type names resolve in the analyzed file's import scope.
    let fim = file_import_map(db, file);
    for (expr_id, expr) in body.exprs.iter() {
        let Expr::Match {
            scrutinee,
            arms,
            is_expression,
        } = expr
        else {
            continue;
        };
        check_switch(
            db,
            func,
            &fim,
            file.file_id(db),
            body,
            source_map,
            infer,
            expr_id,
            *scrutinee,
            arms,
            *is_expression,
            expected_exhaustive.contains(&expr_id),
            out,
        );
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

#[expect(
    clippy::too_many_arguments,
    reason = "parameters not yet grouped; #865"
)]
fn check_switch<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    fim: &FileImportMap<'db>,
    from: vlie_salsa::FileId,
    body: &Body<'db>,
    source_map: &BodySourceMap<'db>,
    infer: &InferenceResult<'db>,
    match_expr: ExprId<'db>,
    scrutinee: ExprId<'db>,
    arms: &[MatchArm<'db>],
    is_expression: bool,
    enhanced: bool,
    out: &mut Vec<Diagnostic>,
) {
    // Selector type → base nominal type; a capture switches as its upper
    // bound (JLS 14.11.1).
    let Some(ty) = infer
        .expr_types
        .get(scrutinee)
        .map(|t| t.capture_upper_bound(db))
    else {
        return;
    };

    let java_preview = vlie_salsa::resolve_target_versions(db, from).java_preview;
    let domain = match base_type_id(db, ty) {
        Some(tid) if java_preview && tid.fqn(db).is(WellKnownType::JavaLangBoolean) => {
            Some(Domain::Boolean)
        }
        Some(tid) => selector_domain(db, tid, from),
        // The integral primitives a switch can take have no domain cases
        // list; under JEP 507 preview `boolean` has the two-value domain
        // `{true, false}` and `long`/`float`/`double` have open domains.
        None => match ty.kind(db) {
            TypeKind::Primitive(
                PrimitiveType::Byte
                | PrimitiveType::Short
                | PrimitiveType::Char
                | PrimitiveType::Int,
            ) => Some(Domain::Open),
            TypeKind::Primitive(PrimitiveType::Boolean) if java_preview => Some(Domain::Boolean),
            TypeKind::Primitive(
                PrimitiveType::Long | PrimitiveType::Float | PrimitiveType::Double,
            ) if java_preview => Some(Domain::Open),
            _ => None,
        },
    };
    let covered = match domain {
        None => return, // unknown domain → assume exhaustive
        Some(Domain::Open) => open_covered(db, func, fim, java_preview, body, arms, ty),
        Some(Domain::Boolean) => boolean_covered(db, func, fim, from, body, arms, ty),
        // A guard means the arm does not fully cover its label; be
        // conservative and assume exhaustive if any arm is guarded.
        Some(_) if arms.iter().any(|a| restricts(db, func, a)) => return,
        Some(Domain::Enum(constants)) => enum_covered(body, arms, &constants),
        Some(Domain::Sealed(leaves)) => sealed_covered(db, fim, body, arms, &leaves),
    };
    // `None` → a wildcard/`default` or an unmodeled label ⇒ assume covered.
    let Some(false) = covered else {
        return;
    };

    let range = source_map
        .expr_map_back
        .get(match_expr)
        .and_then(|p| p.as_ref())
        .map(|ptr| ptr.range);
    let Some(range) = range else { return };

    if is_expression {
        // Java requires switch *expressions* to be total (enum and sealed).
        out.push(Diagnostic::new(
            DiagnosticKind::NonExhaustiveSwitchExpression,
            range,
        ));
    } else if enhanced {
        // An enhanced switch statement must be total; a constant enum switch
        // statement is exempt.
        out.push(Diagnostic::new(
            DiagnosticKind::NonExhaustiveSwitchStatement,
            range,
        ));
    }
}

/// The coverage domain of a selector type.
enum Domain<'db> {
    /// An enum: its constant names.
    Enum(Vec<SmolStr>),
    /// A sealed type: the leaf permitted subtypes.
    Sealed(Vec<TypeId<'db>>),
    /// `boolean` or `java.lang.Boolean` under JEP 507 preview: covered by
    /// `default`, an unconditional/boolean type pattern, or unguarded `true`
    /// and `false` constant labels.
    Boolean,
    /// A type whose values no list of cases covers: a numeric primitive,
    /// or a class or interface that is neither an enum nor sealed. Only a
    /// `default` or an unconditional/covering pattern covers it.
    Open,
}

/// Classify the selector's domain, or `None` when the hierarchy can't be
/// read (coverage is then skipped).
fn selector_domain<'db>(
    db: &'db dyn Db,
    tid: TypeId<'db>,
    from: vlie_salsa::FileId,
) -> Option<Domain<'db>> {
    let decl = vlie_def::type_decl_from(db, from, tid);
    // An enum's values are its constants, even when a constant body makes
    // it sealed (JLS 8.9, 14.11.1.1), so it is read as an enum first.
    if decl.kind(db) != vlie_def::DeclKind::Enum
        && vlie_resolve::permitted_subtypes(db, tid, from).is_some()
    {
        let mut leaves = Vec::new();
        let mut seen = Vec::new();
        collect_sealed_leaves(db, tid, from, &mut leaves, &mut seen);
        return (!leaves.is_empty()).then_some(Domain::Sealed(leaves));
    }
    match decl.kind(db) {
        vlie_def::DeclKind::Enum => {}
        vlie_def::DeclKind::Error => return None,
        // Only a class file or Java source says the type isn't sealed: a
        // Kotlin sealed class's subtypes are nowhere one file lists.
        _ => {
            let readable = match tid.origin(db) {
                vlie_salsa::DeclOrigin::Bytecode => true,
                vlie_salsa::DeclOrigin::Source(file) => db
                    .lookup_file(file)
                    .is_some_and(|sf| sf.language(db) == vlie_salsa::Language::Java),
                _ => false,
            };
            return readable.then_some(Domain::Open);
        }
    }
    let names = decl
        .members(db)
        .iter()
        .filter(|m| matches!(m.kind, vlie_def::MemberDeclKind::EnumConstant { .. }))
        .map(|m| SmolStr::new(m.name.as_str()))
        .collect::<Vec<_>>();
    (!names.is_empty()).then_some(Domain::Enum(names))
}

/// Whether the enum's cases cover every constant (returns `None` if a wildcard
/// `default` or an unmodeled label makes the answer "assume covered").
fn enum_covered<'db>(
    body: &Body<'db>,
    arms: &[MatchArm<'db>],
    constants: &[SmolStr],
) -> Option<bool> {
    let mut matched: BTreeSet<SmolStr> = BTreeSet::new();
    for arm in arms {
        match label_of(body, arm.pat, &mut matched) {
            LabelKind::Default => return None,
            LabelKind::Known => {}
            LabelKind::Unknown => return None,
        }
    }
    Some(constants.iter().all(|c| matched.contains(c)))
}

/// Whether the sealed selector's cases cover every leaf permitted subtype: each
/// leaf must be a subtype of some case's pattern type. `None` when a wildcard or
/// unresolved pattern makes us assume covered.
fn sealed_covered<'db>(
    db: &'db dyn Db,
    fim: &FileImportMap<'db>,
    body: &Body<'db>,
    arms: &[MatchArm<'db>],
    leaves: &[TypeId<'db>],
) -> Option<bool> {
    // Resolve each case's pattern type to a `TypeId`.
    let mut case_types: Vec<TypeId<'db>> = Vec::new();
    for arm in arms {
        match &body.pats[arm.pat] {
            Pat::Wild => return None, // `default` / total pattern
            Pat::TypeTest { type_ref, .. } => {
                let t = resolve_type_ref_to_id(db, fim, type_ref)?;
                case_types.push(t);
            }
            Pat::Bind { .. } => return None, // an unguarded binding is total
            _ => return None,
        }
    }

    let mut checker = SubtypeChecker::new(db, vlie_def::ClassViewKey::of_file(db, fim.file));
    let all_covered = leaves.iter().all(|&leaf| {
        case_types
            .iter()
            .any(|&case| is_subtype_id(db, &mut checker, leaf, case))
    });
    Some(all_covered)
}

/// Whether the cases cover a `boolean` or `java.lang.Boolean` selector under
/// JEP 507 preview: covered by `default`, an unguarded `boolean` pattern or
/// unconditional reference pattern (`Boolean`, `Object`, ...), or unguarded
/// `true` and `false` constant case labels. Returns `None` on an unmodeled
/// label so coverage is assumed rather than false-positived.
fn boolean_covered<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    fim: &FileImportMap<'db>,
    from: vlie_salsa::FileId,
    body: &Body<'db>,
    arms: &[MatchArm<'db>],
    selector: Type<'db>,
) -> Option<bool> {
    let view = vlie_def::ClassViewKey::of_file(db, from);
    let mut seen = [false, false];
    for arm in arms {
        if has_default_pat(body, arm.pat) {
            return Some(true);
        }
        if restricts(db, func, arm) {
            continue;
        }
        let mut stack = vec![arm.pat];
        while let Some(pat) = stack.pop() {
            match &body.pats[pat] {
                Pat::Wild | Pat::Bind { .. } => return Some(true),
                Pat::Destructure { .. } => return None,
                Pat::Or(pats) => stack.extend(pats.iter().copied()),
                Pat::TypeTest { type_ref, .. } => {
                    let pat_ty = resolve_pattern_type(db, fim, type_ref)?;
                    if matches!(pat_ty.kind(db), TypeKind::Primitive(PrimitiveType::Boolean))
                        || vlie_infer::is_unconditional_pattern_match(db, view, selector, pat_ty)
                            == Some(true)
                    {
                        return Some(true);
                    }
                }
                Pat::Literal(e) => {
                    if matches!(
                        &body.exprs[*e],
                        Expr::Literal(lit) if matches!(lit.kind, vlie_hir::LiteralKind::Null)
                    ) {
                        continue;
                    }
                    let bwsm = vlie_hir::function_body(db, func);
                    match vlie_resolve::constant::constant_value_with(
                        db,
                        func,
                        &bwsm,
                        fim,
                        *e,
                        &vlie_infer::InferredFacts,
                    ) {
                        Some(vlie_types::constant::Constant::Boolean(v)) => {
                            seen[usize::from(v)] = true;
                        }
                        None => return None,
                        Some(_) => {}
                    }
                }
                Pat::Path(_) | Pat::Missing => {}
            }
        }
    }
    Some(seen == [true, true])
}

/// Whether the cases cover a selector of an [`Domain::Open`] type: only a
/// `default` or an unguarded pattern covering every non-null value of the
/// selector covers it (JLS 14.11.1.1, JEP 507). `None` where a pattern's type
/// or a record pattern's coverage is beyond this check, which then assumes
/// coverage.
fn open_covered<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    fim: &FileImportMap<'db>,
    java_preview: bool,
    body: &Body<'db>,
    arms: &[MatchArm<'db>],
    selector: Type<'db>,
) -> Option<bool> {
    let view = vlie_def::ClassViewKey::of_file(db, fim.file);
    let mut checker = SubtypeChecker::new(db, view);
    for arm in arms {
        if has_default_pat(body, arm.pat) {
            return Some(true);
        }
        match &body.pats[arm.pat] {
            Pat::Bind { .. } | Pat::Destructure { .. } => return None,
            Pat::TypeTest { .. } if restricts(db, func, arm) => {}
            Pat::TypeTest { type_ref, .. } => {
                if let vlie_def::TypeRef::Primitive(def_prim) = type_ref.unannotated() {
                    if !java_preview {
                        return None;
                    }
                    let pat_prim = map_def_primitive(*def_prim)?;
                    let covers = match selector.kind(db) {
                        TypeKind::Primitive(sel_prim) => {
                            vlie_infer::is_unconditionally_exact_primitive(*sel_prim, pat_prim)
                        }
                        TypeKind::Applied { base, .. } => vlie_infer::boxed_primitive_of(db, *base)
                            .is_some_and(|sel_prim| {
                                vlie_infer::is_unconditionally_exact_primitive(sel_prim, pat_prim)
                            }),
                        _ => false,
                    };
                    if covers {
                        return Some(true);
                    }
                    continue;
                }
                let case = resolve_type_ref_to_id(db, fim, type_ref)?;
                match selector.kind(db) {
                    TypeKind::Applied { base, .. } => {
                        if is_subtype_id(db, &mut checker, *base, case) {
                            return Some(true);
                        }
                    }
                    TypeKind::Primitive(_) if java_preview => {
                        let pat_ty = Type::new(
                            db,
                            TypeKind::Applied {
                                base: case,
                                args: Box::new([]),
                                outer: None,
                            },
                            Nullability::NotNull,
                        );
                        if vlie_infer::is_unconditional_pattern_match(db, view, selector, pat_ty)
                            == Some(true)
                        {
                            return Some(true);
                        }
                    }
                    _ => return None,
                }
            }
            Pat::Or(pats)
                if pats
                    .iter()
                    .any(|p| !matches!(body.pats[*p], Pat::Literal(_) | Pat::Path(_))) =>
            {
                return None;
            }
            Pat::Wild | Pat::Or(_) | Pat::Literal(_) | Pat::Path(_) | Pat::Missing => {}
        }
    }
    Some(false)
}

/// Whether the arm's guard restricts it; a constant-`true` guard doesn't.
fn restricts<'db>(db: &'db dyn Db, func: FunctionLoc<'db>, arm: &MatchArm<'db>) -> bool {
    let Some(sf) = db.lookup_file(func.file(db)) else {
        return vlie_resolve::constant::is_restricting_guard(db, func, arm.guard);
    };
    let bwsm = vlie_hir::function_body(db, func);
    let fim = file_import_map(db, sf);
    vlie_resolve::constant::is_restricting_guard_with(
        db,
        func,
        &bwsm,
        &fim,
        arm.guard,
        &vlie_infer::InferredFacts,
    )
}

fn has_default_pat(body: &Body<'_>, pat: PatId<'_>) -> bool {
    match &body.pats[pat] {
        Pat::Wild => true,
        Pat::Or(pats) => pats.iter().any(|p| has_default_pat(body, *p)),
        _ => false,
    }
}

fn map_def_primitive(p: vlie_def::PrimitiveType) -> Option<PrimitiveType> {
    Some(match p {
        vlie_def::PrimitiveType::Boolean => PrimitiveType::Boolean,
        vlie_def::PrimitiveType::Byte => PrimitiveType::Byte,
        vlie_def::PrimitiveType::Short => PrimitiveType::Short,
        vlie_def::PrimitiveType::Char => PrimitiveType::Char,
        vlie_def::PrimitiveType::Int => PrimitiveType::Int,
        vlie_def::PrimitiveType::Long => PrimitiveType::Long,
        vlie_def::PrimitiveType::Float => PrimitiveType::Float,
        vlie_def::PrimitiveType::Double => PrimitiveType::Double,
        vlie_def::PrimitiveType::Void => return None,
    })
}

fn resolve_pattern_type<'db>(
    db: &'db dyn Db,
    fim: &FileImportMap<'db>,
    type_ref: &vlie_def::TypeRef,
) -> Option<Type<'db>> {
    if let vlie_def::TypeRef::Primitive(p) = type_ref.unannotated() {
        return map_def_primitive(*p).map(|prim| Type::new_primitive(db, prim));
    }
    let tid = resolve_type_ref_to_id(db, fim, type_ref)?;
    Some(Type::new(
        db,
        TypeKind::Applied {
            base: tid,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    ))
}

enum LabelKind {
    Default,
    Known,
    Unknown,
}

/// Classify an arm pattern, adding any matched enum-constant name to `matched`.
fn label_of<'db>(body: &Body<'db>, pat: PatId<'db>, matched: &mut BTreeSet<SmolStr>) -> LabelKind {
    use vlie_hir::Pat;
    match &body.pats[pat] {
        Pat::Wild => LabelKind::Default,
        Pat::Literal(e) => match &body.exprs[*e] {
            // `case A` — a bare enum-constant name lowers to a single-segment path.
            Expr::Path(p) if p.segments.len() == 1 => {
                matched.insert(p.segments[0].clone());
                LabelKind::Known
            }
            // `case null` matches no constant.
            Expr::Literal(lit) if matches!(lit.kind, vlie_hir::LiteralKind::Null) => {
                LabelKind::Known
            }
            Expr::LocalRef(_) => LabelKind::Unknown,
            _ => LabelKind::Unknown,
        },
        Pat::Or(pats) => {
            for p in pats.iter() {
                match label_of(body, *p, matched) {
                    LabelKind::Default => return LabelKind::Default,
                    LabelKind::Known => {}
                    LabelKind::Unknown => return LabelKind::Unknown,
                }
            }
            LabelKind::Known
        }
        _ => LabelKind::Unknown,
    }
}

/// The base `TypeId` of a nominal (`Applied`) selector type.
fn base_type_id<'db>(db: &'db dyn Db, ty: Type<'db>) -> Option<TypeId<'db>> {
    match ty.kind(db) {
        TypeKind::Applied { base, .. } => Some(*base),
        _ => None,
    }
}

/// Expand a sealed type's permitted subtypes into its leaf permitted subtypes:
/// a permitted type that is itself sealed is expanded further; a non-sealed
/// permitted type is a leaf. Cycles are guarded by `seen`.
fn collect_sealed_leaves<'db>(
    db: &'db dyn Db,
    tid: TypeId<'db>,
    from: vlie_salsa::FileId,
    leaves: &mut Vec<TypeId<'db>>,
    seen: &mut Vec<TypeId<'db>>,
) {
    if seen.contains(&tid) {
        return;
    }
    seen.push(tid);
    let Some(permitted) = vlie_resolve::permitted_subtypes(db, tid, from) else {
        return;
    };
    for sub in permitted {
        match vlie_resolve::permitted_subtypes(db, sub, from) {
            Some(nested) if !nested.is_empty() => {
                collect_sealed_leaves(db, sub, from, leaves, seen);
            }
            _ => {
                if !leaves.contains(&sub) {
                    leaves.push(sub);
                }
            }
        }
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
