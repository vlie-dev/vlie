// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What takes the place of an inference variable in a type, and the bounds a
//! typed expression records for one.

use rustc_hash::FxHashMap;
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::Expr;
use vlie_inference_constraints::Bound;
use vlie_inference_constraints::BoundKind;
use vlie_inference_constraints::BoundSource;
use vlie_inference_context::InferenceContext;
use vlie_inference_context::context::LambdaReceiver;
use vlie_inference_context::utils::record_postponed_bindings;
use vlie_inference_context::utils::replace_infer_vars;
use vlie_inference_context::utils::substitute_solved_infer_vars;
use vlie_inference_context::utils::type_contains_any_postponed;
use vlie_salsa::Db;
use vlie_type_model::CaptureBounds;
use vlie_type_model::CaptureSite;
use vlie_type_model::InferVarFlavour;
use vlie_type_model::InferVarId;
use vlie_type_model::Nullability;
use vlie_type_model::PrimitiveType;
use vlie_type_model::Type;
use vlie_type_model::TypeArg;
use vlie_type_model::TypeKind;
use vlie_type_model::WarningEnhancementOrigin;
use vlie_type_views::kotlin_view::builtin;

use super::applied;
use super::class;
use crate::support::context;
use crate::support::expr_where;
use crate::support::kotlin;

const ALPHA: InferVarId = InferVarId(3);
const BETA: InferVarId = InferVarId(4);

fn variable(db: &dyn Db, id: InferVarId, nullability: Nullability) -> Type<'_> {
    let flavour = InferVarFlavour::BuilderReceiver;
    Type::new(db, TypeKind::InferVar { id, flavour }, nullability)
}

fn solved<'db>(solution: Type<'db>) -> FxHashMap<InferVarId, Type<'db>> {
    FxHashMap::from_iter([(ALPHA, solution)])
}

/// `α`, `α?` and `α!` read the solution as it is, with `null`, and as a
/// platform type, `T..T?`, whose two ends a nullable solution makes one.
#[test]
fn an_occurrence_gives_its_nullability_to_the_solution() {
    let (db, file) = kotlin("class A");
    let db = db.db();
    let plain = applied(db, class(db, file, &["A"]), &[]);
    let (not_null, nullable, platform) = (
        Nullability::NotNull,
        Nullability::Nullable,
        Nullability::Unknown,
    );
    for (occurrence, solution, expected) in [
        (not_null, not_null, not_null),
        (not_null, nullable, nullable),
        (not_null, platform, platform),
        (nullable, not_null, nullable),
        (nullable, nullable, nullable),
        (nullable, platform, nullable),
        (platform, not_null, platform),
        (platform, nullable, nullable),
        (platform, platform, platform),
    ] {
        let solution = plain.with_top_nullability(db, solution);
        let given =
            substitute_solved_infer_vars(db, variable(db, ALPHA, occurrence), &solved(solution));
        let expected = plain.with_top_nullability(db, expected);
        assert_eq!(given, expected, "{occurrence:?} of {solution:?}");
    }
}

/// `Nothing..Nothing?` is what the null type of Java is: a subtype of every
/// type, whose value doesn't end a path.
#[test]
fn nothing_at_a_platform_occurrence_is_the_null_type_of_java() {
    let (db, _) = kotlin("class A");
    let db = db.db();
    let nothing = Type::new_never(db, Nullability::NotNull);
    let null = Type::null_type(db);
    for (occurrence, solution, expected) in [
        (Nullability::NotNull, nothing, nothing),
        (Nullability::NotNull, null, null),
        (Nullability::Nullable, nothing, null),
        (Nullability::Nullable, null, null),
        (Nullability::Unknown, nothing, Type::java_null_type(db)),
        (Nullability::Unknown, null, null),
    ] {
        let variable = variable(db, ALPHA, occurrence);
        let given = substitute_solved_infer_vars(db, variable, &solved(solution));
        assert_eq!(given, expected, "{occurrence:?} of {solution:?}");
    }
}

#[test]
fn a_kind_without_a_null_keeps_its_one_nullability() {
    let (db, _) = kotlin("class A");
    let db = db.db();
    let int = Type::new_primitive(db, PrimitiveType::Int);
    for solution in [int, Type::new_unit(db), Type::new_error(db)] {
        for occurrence in [Nullability::Nullable, Nullability::Unknown] {
            let variable = variable(db, ALPHA, occurrence);
            let given = substitute_solved_infer_vars(db, variable, &solved(solution));
            assert_eq!(given, solution, "{occurrence:?}");
        }
    }
}

/// The platform reading makes the base flexible. What an annotation or an
/// explicit type argument says of the value in warning mode still holds.
#[test]
fn a_platform_occurrence_keeps_the_warning_enhancement_of_the_solution() {
    let (db, file) = kotlin("class A");
    let db = db.db();
    let plain = applied(db, class(db, file, &["A"]), &[]);
    let platform = plain.with_top_nullability(db, Nullability::Unknown);
    let variable = variable(db, ALPHA, Nullability::Unknown);
    for origin in [
        WarningEnhancementOrigin::JavaAnnotation,
        WarningEnhancementOrigin::ExplicitTypeArgument,
    ] {
        for (solution, enhanced) in [
            (plain, plain.or_null(db)),
            (platform, plain.or_null(db)),
            (platform, plain),
        ] {
            let solution = solution.with_warning_enhancement(db, enhanced, origin);
            let given = substitute_solved_infer_vars(db, variable, &solved(solution));
            let expected = platform.with_warning_enhancement(db, enhanced, origin);
            assert_eq!(given, expected, "{solution:?}");
            let kept = given.warning_enhancement(db);
            let kept = kept.map(|warning| (warning.ty, warning.origin));
            assert_eq!(kept, Some((enhanced, origin)), "{solution:?}");
        }
    }
}

#[test]
fn a_variable_without_a_solution_is_an_error_at_any_nullability() {
    let (db, file) = kotlin("class Box<T>");
    let db = db.db();
    for occurrence in [
        Nullability::NotNull,
        Nullability::Nullable,
        Nullability::Unknown,
    ] {
        let variable = variable(db, BETA, occurrence);
        let boxed = class(db, file, &["Box"]);
        let given = substitute_solved_infer_vars(
            db,
            applied(db, boxed, &[TypeArg::Invariant(variable)]),
            &solved(Type::new_unit(db)),
        );
        let error = TypeArg::Invariant(Type::new_error(db));
        assert_eq!(given, applied(db, boxed, &[error]), "{occurrence:?}");
    }
}

/// Every kind that holds other types, with `part` in each of its positions.
fn holders<'db>(db: &'db dyn Db, ctx: &InferenceContext<'db>, part: Type<'db>) -> Vec<Type<'db>> {
    let boxed = vlie_salsa::TypeId::new(
        db,
        vlie_salsa::DeclOrigin::Source(ctx.file),
        vlie_salsa::FqName::from_segments("", &["Box"]),
    );
    let other = builtin(db, ctx.view, "String");
    let not_null = |kind| Type::new(db, kind, Nullability::NotNull);
    let function = |receiver, param, ret, suspend| TypeKind::Function {
        receiver: Some(receiver),
        params: Box::new([other, param]),
        ret,
        suspend,
    };
    let capture = |upper, lower| {
        let bounds = CaptureBounds {
            index: 0,
            upper,
            lower,
        };
        let site = CaptureSite::Argument(2);
        Type::capture_group(db, boxed, site, &[bounds], Nullability::NotNull)[0]
    };
    vec![
        part,
        applied(db, boxed, &[TypeArg::Invariant(part)]),
        applied(db, boxed, &[TypeArg::Covariant(part), TypeArg::Star]),
        applied(db, boxed, &[TypeArg::Star, TypeArg::Contravariant(part)]),
        not_null(TypeKind::Applied {
            base: boxed,
            args: Box::new([]),
            outer: Some(applied(db, boxed, &[TypeArg::Invariant(part)])),
        }),
        Type::new(db, TypeKind::Array(part), Nullability::Unknown),
        Type::new(
            db,
            function(part, other, other, false),
            Nullability::Nullable,
        ),
        not_null(function(other, part, other, true)),
        not_null(function(other, other, part, false)),
        not_null(TypeKind::Intersection(Box::new([other, part]))),
        not_null(TypeKind::Flexible {
            lower: part,
            upper: other.or_null(db),
        }),
        not_null(TypeKind::Flexible {
            lower: other,
            upper: part,
        }),
        capture(part, None),
        capture(other, Some(part)),
    ]
}

#[test]
fn a_variable_is_replaced_wherever_a_type_holds_one() {
    let (db, file) = kotlin("class Box<T>\nfun f() {}");
    let db = db.db();
    let ctx = context(db, file, 0);
    let any = builtin(db, ctx.view, "Any");
    let open = holders(db, &ctx, variable(db, ALPHA, Nullability::NotNull));
    let closed = holders(db, &ctx, any);
    for (open, closed) in open.into_iter().zip(closed) {
        assert!(type_contains_any_postponed(&ctx, open), "{open:?}");
        assert!(!type_contains_any_postponed(&ctx, closed), "{closed:?}");
        assert_eq!(
            substitute_solved_infer_vars(db, open, &solved(any)),
            closed,
            "{open:?}"
        );
        assert_eq!(
            substitute_solved_infer_vars(db, closed, &FxHashMap::default()),
            closed,
            "a type without a variable stays as it is"
        );
    }
}

#[test]
fn a_replacement_sees_each_variable_with_its_occurrence() {
    let (db, file) = kotlin("class Pair<A, B>");
    let db = db.db();
    let pair = class(db, file, &["Pair"]);
    let alpha = variable(db, ALPHA, Nullability::Nullable);
    let beta = variable(db, BETA, Nullability::Unknown);
    let open = applied(
        db,
        pair,
        &[TypeArg::Invariant(alpha), TypeArg::Covariant(beta)],
    );
    let unit = Type::new_unit(db);
    let given = replace_infer_vars(db, open, &|id, occurrence| {
        assert_eq!(occurrence, if id == ALPHA { alpha } else { beta });
        if id == ALPHA { occurrence } else { unit }
    });
    let expected = [TypeArg::Invariant(alpha), TypeArg::Covariant(unit)];
    assert_eq!(given, applied(db, pair, &expected));
}

#[test]
fn the_warning_enhancement_of_a_type_takes_the_solution_too() {
    let (db, file) = kotlin("class Box<T>");
    let db = db.db();
    let boxed = class(db, file, &["Box"]);
    let of = |arg| applied(db, boxed, &[TypeArg::Invariant(arg)]);
    let origin = WarningEnhancementOrigin::JavaAnnotation;
    let alpha = variable(db, ALPHA, Nullability::NotNull);
    let unit = Type::new_unit(db);
    let platform = Nullability::Unknown;
    for (base, enhanced, closed_base, closed_enhanced) in [
        (
            of(alpha),
            of(alpha).or_null(db),
            of(unit),
            of(unit).or_null(db),
        ),
        (
            of(unit),
            of(alpha).or_null(db),
            of(unit),
            of(unit).or_null(db),
        ),
        (
            of(alpha),
            of(unit).or_null(db),
            of(unit),
            of(unit).or_null(db),
        ),
    ] {
        let open = base
            .with_top_nullability(db, platform)
            .with_warning_enhancement(db, enhanced, origin);
        let expected = closed_base
            .with_top_nullability(db, platform)
            .with_warning_enhancement(db, closed_enhanced, origin);
        let given = substitute_solved_infer_vars(db, open, &solved(unit));
        assert_eq!(given, expected, "{open:?}");
    }
}

#[test]
fn an_enhancement_that_the_solution_makes_the_type_itself_is_dropped() {
    let (db, file) = kotlin("class Box<T>");
    let db = db.db();
    let boxed = class(db, file, &["Box"]);
    let of = |arg| applied(db, boxed, &[TypeArg::Invariant(arg)]);
    let origin = WarningEnhancementOrigin::ExplicitTypeArgument;
    let unit = Type::new_unit(db);
    let alpha = variable(db, ALPHA, Nullability::NotNull);
    let open = of(unit).with_warning_enhancement(db, of(alpha), origin);
    let given = substitute_solved_infer_vars(db, open, &solved(unit));
    assert_eq!(given, of(unit));
    assert!(given.warning_enhancement(db).is_none());
}

/// The body of `f`, whose lambda has the receiver `ty`, an open type.
fn with_receiver<'db>(
    db: &'db dyn Db,
    file: vlie_salsa::SourceFile,
    ty: Type<'db>,
) -> InferenceContext<'db> {
    let mut ctx = context(db, file, 0);
    let lambda = expr_where(&ctx, |expr| matches!(expr, Expr::Lambda { .. }));
    let root = ctx.bwsm.scopes.root;
    ctx.lambda_receiver_scopes
        .insert(root, LambdaReceiver { lambda, ty });
    ctx
}

fn receiver<'db>(ctx: &InferenceContext<'db>) -> Type<'db> {
    ctx.lambda_receiver_scopes[&ctx.bwsm.scopes.root].ty
}

const BUILDER: &str = "fun f() { g { } }\nclass Box<T>";

#[test]
fn only_an_equality_to_a_proper_type_fixes_an_implicit_receiver() {
    let (db, file) = kotlin(BUILDER);
    let db = db.db();
    let view = ClassViewKey::of_file(db, file.file_id(db));
    let boxed = class(db, file, &["Box"]);
    let of = |arg| applied(db, boxed, &[TypeArg::Invariant(arg)]);
    let open = of(variable(db, ALPHA, Nullability::NotNull));
    let text = builtin(db, view, "String");
    let other = of(variable(db, BETA, Nullability::NotNull));
    for (id, kind, bound, expected) in [
        (ALPHA, BoundKind::Equal, text, of(text)),
        (ALPHA, BoundKind::Lower, text, open),
        (ALPHA, BoundKind::Upper, text, open),
        (ALPHA, BoundKind::Equal, other, open),
        (BETA, BoundKind::Equal, text, open),
    ] {
        let mut ctx = with_receiver(db, file, open);
        let at = expr_where(&ctx, |expr| matches!(expr, Expr::Call { .. }));
        let recorded = Bound {
            kind,
            ty: bound,
            source: BoundSource::ExpectedType,
        };
        record_postponed_bindings(&mut ctx, at, vec![(id, recorded)]);
        assert_eq!(receiver(&ctx), expected, "{id:?} {kind:?} {bound:?}");
        let bounds: Vec<_> = ctx.pcla.bounds(id).map(|b| (b.kind, b.ty)).collect();
        assert_eq!(bounds, [(kind, bound)], "{id:?} {kind:?} {bound:?}");
    }
}

#[test]
fn a_bound_with_an_error_in_it_is_neither_recorded_nor_applied() {
    let (db, file) = kotlin(BUILDER);
    let db = db.db();
    let view = ClassViewKey::of_file(db, file.file_id(db));
    let boxed = class(db, file, &["Box"]);
    let of = |arg| applied(db, boxed, &[TypeArg::Invariant(arg)]);
    let open = of(variable(db, ALPHA, Nullability::NotNull));
    let text = builtin(db, view, "String");
    let mut ctx = with_receiver(db, file, open);
    let at = expr_where(&ctx, |expr| matches!(expr, Expr::Call { .. }));
    let equal = |ty| (ALPHA, Bound::equal(ty, BoundSource::ExpectedType));
    record_postponed_bindings(&mut ctx, at, vec![equal(of(Type::new_error(db)))]);
    assert_eq!(receiver(&ctx), open);
    assert_eq!(ctx.pcla.bounds(ALPHA).count(), 0);

    // The bounds after a rejected one still count.
    let bindings = vec![equal(Type::new_error(db)), equal(text)];
    record_postponed_bindings(&mut ctx, at, bindings);
    assert_eq!(receiver(&ctx), of(text));
    assert_eq!(ctx.pcla.bounds(ALPHA).count(), 1);
}
