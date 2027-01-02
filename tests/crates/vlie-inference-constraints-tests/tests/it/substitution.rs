// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Inference variables inside a type: which ones it mentions, and what it
//! becomes when they are replaced.

use vlie_declaration_index::ClassViewKey;
use vlie_inference_constraints::InferenceSession;
use vlie_salsa::{Db, DeclOrigin, FqName, TestDb, TypeId};
use vlie_type_model::Nullability::{NotNull, Nullable, Unknown};
use vlie_type_model::WarningEnhancementOrigin::{ExplicitTypeArgument, JavaAnnotation};
use vlie_type_model::{
    CaptureSite, InferVarFlavour, InferVarId, IntegerConstant, Nullability, PrimitiveType, Type,
    TypeArg, TypeKind,
};

use crate::scripted::{Scripted, array, class, function, session};

/// The class type `p.name` at `nullability`.
fn named<'db>(db: &'db dyn Db, name: &str, nullability: Nullability) -> Type<'db> {
    class(db, name).with_top_nullability(db, nullability)
}

/// Every nullability a type can have.
const NULLABILITIES: [Nullability; 3] = [NotNull, Nullable, Unknown];

fn owner(db: &dyn Db) -> TypeId<'_> {
    TypeId::new(db, DeclOrigin::Bytecode, FqName::empty())
}

/// A nullable type of each compound kind and each position in it, holding
/// `leaf` there and nowhere else, but for the one with three arguments.
fn compounds<'db>(db: &'db dyn Db, leaf: Type<'db>) -> Vec<Type<'db>> {
    let (base, other) = (owner(db), Type::new_unit(db));
    let callable = |receiver, params: &[Type<'db>], ret, suspend| TypeKind::Function {
        receiver,
        params: params.into(),
        ret,
        suspend,
    };
    let captured = |upper, lower| TypeKind::Captured {
        owner: base,
        index: 1,
        upper,
        lower,
        site: CaptureSite::Receiver,
        siblings: Box::default(),
    };
    let arguments = [
        TypeArg::Invariant(leaf),
        TypeArg::Covariant(leaf),
        TypeArg::Contravariant(leaf),
        TypeArg::Star,
    ];
    let applied = |args: &[TypeArg<'db>], outer| TypeKind::Applied {
        base,
        args: args.into(),
        outer,
    };
    [
        applied(&[], Some(leaf)),
        applied(&arguments, None),
        TypeKind::Array(leaf),
        callable(Some(leaf), &[other], other, true),
        callable(None, &[leaf], other, false),
        callable(None, &[], leaf, false),
        TypeKind::Intersection(Box::new([other, leaf])),
        captured(leaf, None),
        captured(other, Some(leaf)),
        TypeKind::Flexible {
            lower: leaf,
            upper: other,
        },
        TypeKind::Flexible {
            lower: other,
            upper: leaf,
        },
    ]
    .into_iter()
    .map(|kind| Type::new(db, kind, Nullable))
    .collect()
}

/// What [`InferenceSession::occurrence`], `replace_var` and `substitute` each
/// make of a variable at `occurrence` once it is `solution`.
fn at_occurrence<'db>(
    db: &'db dyn Db,
    occurrence: Nullability,
    solution: Type<'db>,
) -> [Type<'db>; 3] {
    let (mut sess, [id], [alpha]) = session(db);
    let variable = Type::new(db, alpha.kind(db).clone(), occurrence);
    let direct = InferenceSession::occurrence(db, variable, solution);
    let replaced = sess.replace_var(db, variable, id, solution);
    sess.fix(db, &Scripted::default(), id, solution);
    [direct, replaced, sess.substitute(db, variable)]
}

#[test]
fn an_occurrence_decides_the_nullability_of_what_replaces_it() {
    // A platform `α!` is `α..α?`, so `S?` replaces both its ends and the
    // range closes (K2 `ConeFlexibleType.mapTypesOrNull`).
    let db = TestDb::new();
    let db = db.db();
    for (occurrence, solution, expected) in [
        (NotNull, NotNull, NotNull),
        (NotNull, Nullable, Nullable),
        (NotNull, Unknown, Unknown),
        (Nullable, NotNull, Nullable),
        (Nullable, Nullable, Nullable),
        (Nullable, Unknown, Nullable),
        (Unknown, NotNull, Unknown),
        (Unknown, Nullable, Nullable),
        (Unknown, Unknown, Unknown),
    ] {
        let expected = named(db, "S", expected);
        assert_eq!(
            at_occurrence(db, occurrence, named(db, "S", solution)),
            [expected; 3],
            "{occurrence:?} occurrence of a {solution:?} solution",
        );
    }
}

#[test]
fn nothing_at_a_platform_occurrence_is_a_subtype_of_every_type() {
    // `α!` is `Nothing..Nothing?` then, which reads as Java's null type.
    let db = TestDb::new();
    let db = db.db();
    let nothing = Type::new_never(db, NotNull);
    let (kotlin_null, java_null) = (Type::null_type(db), Type::java_null_type(db));
    for (occurrence, solution, expected) in [
        (NotNull, nothing, nothing),
        (Unknown, nothing, java_null),
        (Nullable, nothing, kotlin_null),
        (NotNull, kotlin_null, kotlin_null),
        (Unknown, kotlin_null, kotlin_null),
        (Nullable, kotlin_null, kotlin_null),
        (NotNull, java_null, java_null),
        (Unknown, java_null, java_null),
        (Nullable, java_null, kotlin_null),
    ] {
        assert_eq!(
            at_occurrence(db, occurrence, solution),
            [expected; 3],
            "{occurrence:?} occurrence of {solution:?}",
        );
    }
}

#[test]
fn a_platform_occurrence_keeps_the_warning_enhancement_of_what_replaces_it() {
    let db = TestDb::new();
    let db = db.db();
    for origin in [JavaAnnotation, ExplicitTypeArgument] {
        for (solution, enhanced, expected) in [
            (NotNull, Nullable, Unknown),
            (Unknown, Nullable, Unknown),
            (Unknown, NotNull, Unknown),
            (Nullable, NotNull, Nullable),
        ] {
            let enhancement = named(db, "S", enhanced);
            let marked = |n| named(db, "S", n).with_warning_enhancement(db, enhancement, origin);
            assert_eq!(
                at_occurrence(db, Unknown, marked(solution)),
                [marked(expected); 3],
                "a {solution:?} solution, {enhanced:?} by {origin:?}",
            );
        }
    }
}

#[test]
fn a_solution_with_one_nullability_keeps_it_at_any_occurrence() {
    let db = TestDb::new();
    let db = db.db();
    let constant = IntegerConstant {
        value: Some(1),
        unsigned: false,
    };
    for solution in [
        Type::new_primitive(db, PrimitiveType::Int),
        Type::new_unit(db),
        Type::new(db, TypeKind::IntegerLiteral(constant), NotNull),
    ] {
        for occurrence in NULLABILITIES {
            assert_eq!(
                at_occurrence(db, occurrence, solution),
                [solution; 3],
                "{occurrence:?} occurrence of {solution:?}",
            );
        }
    }
}

#[test]
fn an_error_replaces_any_occurrence_as_it_is() {
    let db = TestDb::new();
    let db = db.db();
    let error = Type::new_error(db);
    for occurrence in NULLABILITIES {
        assert_eq!(
            at_occurrence(db, occurrence, error),
            [error; 3],
            "{occurrence:?}"
        );
    }
}

#[test]
fn a_variable_solution_takes_the_occurrence_until_it_is_fixed() {
    let db = TestDb::new();
    let db = db.db();
    let policy = Scripted::default();
    for (occurrence, fixed, expected) in [
        (Unknown, NotNull, Unknown),
        (Unknown, Nullable, Nullable),
        (Nullable, NotNull, Nullable),
        (NotNull, Unknown, Unknown),
    ] {
        let (mut sess, [a, b], [alpha, beta]) = session(db);
        let variable = Type::new(db, alpha.kind(db).clone(), occurrence);
        let between = Type::new(db, beta.kind(db).clone(), occurrence);
        assert_eq!(sess.replace_var(db, variable, a, beta), between);
        sess.fix(db, &policy, a, beta);
        assert_eq!(sess.substitute(db, variable), between, "{occurrence:?}");

        sess.fix(db, &policy, b, named(db, "S", fixed));
        let expected = named(db, "S", expected);
        assert_eq!(
            sess.substitute(db, variable),
            expected,
            "{occurrence:?} occurrence, {fixed:?} solution",
        );
    }
}

#[test]
fn a_variable_is_found_and_replaced_at_every_position() {
    let db = TestDb::new();
    let db = db.db();
    let (mut sess, [id, other], [leaf, _]) = session(db);
    let fixed = class(db, "S");
    for ty in compounds(db, leaf) {
        let kind = ty.kind(db);
        assert!(sess.mentions(db, ty, id), "{kind:?}");
        assert!(!sess.mentions(db, ty, other), "{kind:?}");
        assert!(!sess.is_ground(db, ty), "{kind:?}");
        assert_eq!(sess.vars_in(db, ty), [id], "{kind:?}");
        assert_eq!(sess.substitute(db, ty), ty, "nothing is fixed: {kind:?}");
        assert_eq!(sess.replace_var(db, ty, other, fixed), ty, "{kind:?}");
    }
    let at = |occurrence| compounds(db, leaf.with_top_nullability(db, occurrence));
    let expected = |occurrence| compounds(db, named(db, "S", occurrence));
    for occurrence in NULLABILITIES {
        for (ty, expected) in at(occurrence).into_iter().zip(expected(occurrence)) {
            assert_eq!(sess.replace_var(db, ty, id, fixed), expected, "{ty:?}");
        }
    }
    sess.fix(db, &Scripted::default(), id, fixed);
    for nullable_occurrences in [false, true] {
        sess.nullable_occurrences = nullable_occurrences;
        for occurrence in NULLABILITIES {
            for (ty, expected) in at(occurrence).into_iter().zip(expected(occurrence)) {
                assert_eq!(sess.substitute(db, ty), expected, "{ty:?}");
                assert!(sess.is_ground(db, ty), "its variable is fixed: {ty:?}");
            }
        }
    }
}

#[test]
fn a_warning_enhancement_is_searched_and_rewritten_beside_its_type() {
    let db = TestDb::new();
    let db = db.db();
    let (mut sess, [id, other], [alpha, _]) = session(db);
    let plain = named(db, "P", Unknown);
    let marked = |t| plain.with_warning_enhancement(db, array(db, t), JavaAnnotation);
    let fixed = class(db, "S");
    for (ty, expected) in [
        (marked(alpha), marked(fixed)),
        (array(db, marked(alpha)), array(db, marked(fixed))),
    ] {
        assert!(sess.mentions(db, ty, id), "{ty:?}");
        assert!(!sess.mentions(db, ty, other), "{ty:?}");
        assert!(!sess.is_ground(db, ty), "{ty:?}");
        assert_eq!(sess.vars_in(db, ty), [id], "{ty:?}");
        assert_eq!(sess.replace_var(db, ty, id, fixed), expected, "{ty:?}");
    }
    sess.fix(db, &Scripted::default(), id, fixed);
    assert_eq!(sess.substitute(db, marked(alpha)), marked(fixed));
}

#[test]
fn a_variable_keeps_its_own_enhancement_over_the_one_of_its_solution() {
    let db = TestDb::new();
    let db = db.db();
    let (sess, [id], [alpha]) = session(db);
    let (solution, own) = (class(db, "S"), class(db, "Own"));
    let inner = named(db, "S", Nullable);
    let marked = alpha.with_warning_enhancement(db, own, ExplicitTypeArgument);
    let enhanced = solution.with_warning_enhancement(db, inner, JavaAnnotation);
    assert_eq!(
        sess.replace_var(db, marked, id, enhanced),
        solution.with_warning_enhancement(db, own, ExplicitTypeArgument),
    );
}

#[test]
fn an_enhancement_the_substitution_makes_equal_to_its_type_is_dropped() {
    // `T!`, enhanced to `α`, says nothing beside `T!` once `α := T!`.
    let db = TestDb::new();
    let db = db.db();
    let (sess, [id], [alpha]) = session(db);
    let kind = TypeKind::TypeParam {
        owner: owner(db),
        index: 0,
    };
    let variable = Type::new(db, kind, Unknown);
    let marked = variable.with_warning_enhancement(db, alpha, JavaAnnotation);
    assert_eq!(sess.replace_var(db, marked, id, variable), variable);
}

#[test]
fn a_type_without_a_variable_is_ground_and_stays_as_it_is() {
    let db = TestDb::new();
    let db = db.db();
    let (mut sess, [id], _) = session(db);
    let fixed = class(db, "S");
    sess.fix(db, &Scripted::default(), id, fixed);
    for ty in compounds(db, class(db, "P")) {
        assert!(sess.is_ground(db, ty), "{ty:?}");
        assert!(!sess.mentions(db, ty, id), "{ty:?}");
        assert_eq!(sess.vars_in(db, ty), [], "{ty:?}");
        assert_eq!(sess.replace_var(db, ty, id, fixed), ty);
        assert_eq!(sess.substitute(db, ty), ty);
    }
}

#[test]
fn the_variables_of_a_type_come_in_declaration_order_and_once() {
    let db = TestDb::new();
    let db = db.db();
    let (sess, [a, b, c], [alpha, beta, _]) = session(db);
    let nullable = Type::new(db, alpha.kind(db).clone(), Nullable);
    let both = function(db, array(db, beta), function(db, alpha, nullable));
    assert_eq!(sess.vars_in(db, both), [a, b]);
    assert!(!sess.mentions(db, both, c));
}

#[test]
fn the_variable_of_another_session_is_mentioned_but_is_none_of_this_one() {
    let db = TestDb::new();
    let db = db.db();
    let foreign = InferVarId(9_000);
    let kind = TypeKind::InferVar {
        id: foreign,
        flavour: InferVarFlavour::BuilderReceiver,
    };
    let (sess, [id], [alpha]) = session(db);
    let ty = function(db, Type::new(db, kind, NotNull), alpha);
    assert!(sess.mentions(db, ty, foreign));
    assert_eq!(sess.vars_in(db, ty), [id]);
    let TypeKind::Function { params, .. } = ty.kind(db) else {
        panic!("{ty:?}");
    };
    assert!(sess.is_ground(db, params[0]), "this session won't fix it");
    assert_eq!(sess.substitute(db, ty), ty);
}

#[test]
fn a_chain_of_solutions_is_followed_to_its_end() {
    // `α := β[]`, `β := γ[]`, `γ := S`, in whatever order they are declared.
    let db = TestDb::new();
    let db = db.db();
    let solved = class(db, "S");
    for order in [[0, 1, 2], [2, 1, 0], [1, 2, 0]] {
        let (mut sess, ids, types) = session::<3>(db);
        let [a, b, c] = order;
        let policy = Scripted::default();
        sess.fix(db, &policy, ids[a], array(db, types[b]));
        sess.fix(db, &policy, ids[b], array(db, types[c]));
        sess.fix(db, &policy, ids[c], solved);
        assert_eq!(
            sess.substitute(db, types[a]),
            array(db, array(db, solved)),
            "{order:?}",
        );
    }
}

#[test]
fn solutions_that_lead_back_into_each_other_end() {
    // `α := β[]` and `β := α[]` expand once for each variable, and once more.
    let db = TestDb::new();
    let db = db.db();
    let (mut sess, [a, b], [alpha, beta]) = session(db);
    let policy = Scripted::default();
    sess.fix(db, &policy, a, array(db, beta));
    sess.fix(db, &policy, b, array(db, alpha));
    let expanded = sess.substitute(db, alpha);
    assert_eq!(expanded, array(db, array(db, array(db, beta))));
}

#[test]
fn a_type_nested_deeper_than_a_stack_is_rewritten() {
    const DEPTH: usize = 20_000;
    let db = TestDb::new();
    let db = db.db();
    let nested = |leaf| (0..DEPTH).fold(leaf, |t, _| array(db, t));
    let (mut sess, [id], [alpha]) = session(db);
    let (ty, fixed) = (nested(alpha), class(db, "S"));
    let expected = nested(fixed);
    assert_eq!(sess.vars_in(db, ty), [id]);
    assert_eq!(sess.replace_var(db, ty, id, fixed), expected);
    sess.fix(db, &Scripted::default(), id, fixed);
    assert_eq!(sess.substitute(db, ty), expected);
}

#[test]
fn a_type_that_shares_its_parts_is_rewritten_part_by_part() {
    // Sixty-four levels of `(X) -> X` name `α` 2^64 times in 65 types.
    let db = TestDb::new();
    let db = db.db();
    let shared = |leaf| (0..64).fold(leaf, |t, _| function(db, t, t));
    let (sess, [id, other], [alpha, _]) = session(db);
    let fixed = class(db, "S");
    let ty = shared(alpha);
    assert!(!sess.mentions(db, ty, other));
    assert_eq!(sess.vars_in(db, ty), [id]);
    assert_eq!(sess.replace_var(db, ty, id, fixed), shared(fixed));
}

#[test]
fn a_session_without_variables_finds_none() {
    let db = TestDb::new();
    let db = db.db();
    let (_, _, [alpha]) = session(db);
    let empty = InferenceSession::new(ClassViewKey::POOL);
    assert!(empty.is_ground(db, alpha));
    assert_eq!(empty.vars_in(db, alpha), []);
    assert_eq!(empty.substitute(db, alpha), alpha);
}
