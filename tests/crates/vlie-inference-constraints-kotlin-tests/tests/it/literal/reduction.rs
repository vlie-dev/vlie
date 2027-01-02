// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a constraint with an integer literal on one side reduces to.

use super::CLASSES;
use crate::capture::{Call, Types, declared, equal, kotlin, lower, upper};
use vlie_inference_constraints::bounds::{Bound, BoundSource};
use vlie_inference_constraints::{Constraint, InferencePolicy, Reduced, Rel};
use vlie_inference_constraints_kotlin::KotlinPolicy;
use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_type_model::{InferVarId, PrimitiveType, Type, TypeArg, TypeKind};

/// The three relations that ask for a subtype.
const SUBTYPING: [Rel; 3] = [Rel::Subtype, Rel::SubtypeUnchecked, Rel::Compatible];

/// The bounds `lhs REL rhs` reduces to, or `None` when it can't hold.
fn reduced<'db>(
    t: Types<'db>,
    call: &Call<'db>,
    lhs: Type<'db>,
    rel: Rel,
    rhs: Type<'db>,
) -> Option<Vec<(InferVarId, Bound<'db>)>> {
    let mut out = Reduced::default();
    let source = BoundSource::Argument(0);
    let constraint = Constraint {
        lhs,
        rhs,
        rel,
        source,
    };
    let holds = KotlinPolicy.reduce(t.db, &call.session, constraint, &mut out);
    assert!(out.forks.is_empty());
    holds.then_some(out.bounds)
}

/// `kotlin.Comparable` and `java.lang.Comparable`, either of which a
/// declaration can name.
fn comparables<'db>(t: Types<'db>) -> [TypeId<'db>; 2] {
    [
        vlie_declaration_index::kotlin_builtin_type_id_in_view(t.db, t.view, "Comparable")
            .expect("kotlin.Comparable"),
        TypeId::new(
            t.db,
            DeclOrigin::Error,
            FqName::from_segments("java.lang", &["Comparable"]),
        ),
    ]
}

fn upper_from<'db>(ty: Type<'db>) -> Bound<'db> {
    Bound::upper(ty, BoundSource::Argument(0))
}

#[test]
fn a_constant_compares_with_each_type_that_holds_it() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let call = Call::new(t);
    let (one, three_hundred) = (t.literal(1), t.literal(300));
    let one_unsigned = t.constant(Some(1), true);
    let of_operator = t.constant(None, false);
    for (constant, compared, holds, case) in [
        (one, t.int(), true, "1 with Int"),
        (one, t.long(), true, "1 with Long"),
        (one, t.byte(), true, "1 with Byte"),
        (one, t.number(PrimitiveType::Short), true, "1 with Short"),
        (one, t.number(PrimitiveType::Double), false, "1 with Double"),
        (one, t.nullable(t.int()), false, "1 with Int?"),
        (one, t.builtin("Any"), false, "1 with Any"),
        (one, t.builtin("String"), false, "1 with String"),
        (one, t.nothing(), true, "1 with Nothing"),
        (one, t.nullable(t.nothing()), false, "1 with Nothing?"),
        (three_hundred, t.byte(), false, "300 with Byte"),
        (three_hundred, t.int(), true, "300 with Int"),
        (one_unsigned, t.long(), false, "1u with Long"),
        (one_unsigned, t.builtin("UInt"), true, "1u with UInt"),
        (of_operator, t.byte(), false, "1 + 1 with Byte"),
        (of_operator, t.long(), true, "1 + 1 with Long"),
        (one, three_hundred, true, "1 with 300"),
        (three_hundred, one, true, "300 with 1"),
    ] {
        for class in comparables(t) {
            for arg in [
                TypeArg::Invariant(compared),
                TypeArg::Contravariant(compared),
            ] {
                let comparable = t.applied(class, [arg.clone()]);
                for rel in SUBTYPING {
                    assert_eq!(
                        reduced(t, &call, constant, rel, comparable),
                        holds.then(Vec::new),
                        "{case}, {rel:?} {arg:?}"
                    );
                }
                assert_eq!(
                    reduced(t, &call, constant, Rel::Equal, comparable),
                    None,
                    "a number is no Comparable: {case}"
                );
            }
        }
    }
}

#[test]
fn a_constant_compares_with_an_unknown_type() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let call = Call::new(t);
    for class in comparables(t) {
        let comparable = t.applied(class, [TypeArg::Star]);
        assert_eq!(
            reduced(t, &call, t.literal(1), Rel::Subtype, comparable),
            Some(vec![])
        );
    }
    // `out Any?` says of a parameter declared `in` no more than `*`.
    let comparable = t.applied(comparables(t)[0], [TypeArg::Covariant(t.any_nullable())]);
    assert_eq!(
        reduced(t, &call, t.literal(1), Rel::Subtype, comparable),
        Some(vec![])
    );
}

#[test]
fn a_constant_is_below_each_type_that_holds_it_and_their_supertypes() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let call = Call::new(t);
    let (signed, unsigned) = (t.literal(1), t.constant(Some(1), true));
    for (constant, above, holds) in [
        (signed, t.int(), true),
        (signed, t.byte(), true),
        (signed, t.nullable(t.long()), true),
        (signed, t.builtin("Number"), true),
        (signed, t.any_nullable(), true),
        (signed, t.builtin("String"), false),
        (signed, t.builtin("UInt"), false),
        (signed, t.bare("Box", t.int()), false),
        (t.literal(300), t.byte(), false),
        (unsigned, t.builtin("UInt"), true),
        (unsigned, t.builtin("Number"), false),
        (unsigned, t.int(), false),
    ] {
        assert_eq!(
            reduced(t, &call, constant, Rel::Subtype, above),
            holds.then(Vec::new),
            "{:?} <: {:?}",
            constant.kind(t.db),
            above.kind(t.db)
        );
    }
}

#[test]
fn a_constant_bounds_the_variable_it_is_compared_with() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let mut call = Call::new(t);
    let var = call.var();
    let (one, ty) = (t.literal(1), call.ty(var));
    for class in comparables(t) {
        for arg in [
            TypeArg::Invariant(ty),
            TypeArg::Covariant(ty),
            TypeArg::Contravariant(ty),
        ] {
            let comparable = t.applied(class, [arg.clone()]);
            for rel in SUBTYPING {
                assert_eq!(
                    reduced(t, &call, one, rel, comparable),
                    Some(vec![(var, lower(one))]),
                    "{rel:?} {arg:?}"
                );
            }
            assert_eq!(
                reduced(t, &call, one, Rel::Equal, comparable),
                None,
                "{arg:?}"
            );
            assert_eq!(
                reduced(t, &call, comparable, Rel::Subtype, one),
                None,
                "a Comparable is no number: {arg:?}"
            );
        }
    }
}

#[test]
fn a_constant_is_no_other_type_with_an_open_variable() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let mut call = Call::new(t);
    let var = call.var();
    let (one, ty) = (t.literal(1), call.ty(var));
    let captured = t.capture(t.id("Box"), 0, ty, Some(ty));
    for (other, case) in [
        (t.bare("Box", ty), "class"),
        (t.array(ty), "array"),
        (t.function(ty, t.int()), "function"),
    ] {
        for (lhs, rhs) in [(one, other), (other, one)] {
            for rel in [Rel::Subtype, Rel::Compatible, Rel::Equal] {
                assert_eq!(
                    reduced(t, &call, lhs, rel, rhs),
                    None,
                    "{case}, {lhs:?} {rel:?} {rhs:?}"
                );
            }
        }
    }
    for (other, case) in [
        (captured, "captured"),
        (t.both(ty, t.builtin("Number")), "intersection"),
    ] {
        for (lhs, rhs) in [(one, other), (other, one)] {
            assert_eq!(
                reduced(t, &call, lhs, Rel::Equal, rhs),
                None,
                "{case} is a type of its own"
            );
        }
    }
}

#[test]
fn a_constant_is_no_declared_type_parameter() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let call = Call::new(t);
    let parameter = t.non_null(TypeKind::TypeParam {
        owner: t.id("Box"),
        index: 0,
    });
    for (lhs, rhs) in [(t.literal(1), parameter), (parameter, t.literal(1))] {
        for rel in [Rel::Subtype, Rel::Equal] {
            assert_eq!(reduced(t, &call, lhs, rel, rhs), None, "{lhs:?} {rel:?}");
        }
    }
}

#[test]
fn a_constant_satisfies_each_component_of_an_intersection() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let mut call = Call::new(t);
    let var = call.var();
    let comparable = t.applied(comparables(t)[1], [TypeArg::Invariant(call.ty(var))]);
    let target = t.both(t.builtin("Number"), comparable);
    let one = t.literal(1);
    assert_eq!(
        reduced(t, &call, one, Rel::Subtype, target),
        Some(vec![(var, lower(one))])
    );
    assert_eq!(
        reduced(t, &call, t.constant(Some(1), true), Rel::Subtype, target),
        None,
        "an unsigned number is no Number"
    );
}

#[test]
fn an_intersection_is_a_constant_through_one_component() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let mut call = Call::new(t);
    let var = call.var();
    let (one, ty) = (t.literal(1), call.ty(var));
    assert_eq!(
        reduced(t, &call, t.both(ty, t.builtin("String")), Rel::Subtype, one),
        Some(vec![(var, upper_from(one))])
    );
}

#[test]
fn a_flexible_type_relates_to_a_constant_through_its_near_end() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let mut call = Call::new(t);
    let (near, far) = (call.var(), call.var());
    let one = t.literal(1);
    let (near_ty, far_ty) = (call.ty(near), call.ty(far));
    assert_eq!(
        reduced(t, &call, one, Rel::Subtype, t.flexible(far_ty, near_ty)),
        Some(vec![(near, lower(one))]),
        "below the upper end"
    );
    assert_eq!(
        reduced(t, &call, t.flexible(near_ty, far_ty), Rel::Subtype, one),
        Some(vec![(near, upper_from(one))]),
        "above the lower end"
    );
}

#[test]
fn a_captured_type_relates_to_a_constant_through_its_bounds() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let mut call = Call::new(t);
    let var = call.var();
    let (one, ty) = (t.literal(1), call.ty(var));
    let boxed = t.id("Box");
    let holds_any = t.capture(boxed, 0, t.any_nullable(), Some(ty));
    let below_var = t.capture(boxed, 1, ty, None);
    let itself = Type::capture_self_placeholder(t.db, boxed, 0);
    let pair = t.applied(
        t.id("Pair"),
        [TypeArg::Invariant(ty), TypeArg::Invariant(itself)],
    );
    for (lhs, rhs, expected, case) in [
        (one, holds_any, Some(lower(one)), "1 <: CAP(in T)"),
        (
            one,
            t.nullable(holds_any),
            Some(lower(one)),
            "1 <: CAP(in T)?",
        ),
        (one, below_var, None, "1 <: CAP(out T)"),
        (below_var, one, Some(upper_from(one)), "CAP(out T) <: 1"),
        (
            t.nullable(below_var),
            one,
            None,
            "CAP(out T)? <: 1 may be null",
        ),
        (holds_any, one, None, "CAP(in T) <: 1"),
        (
            t.capture(boxed, 2, pair, None),
            one,
            None,
            "CAP(out Pair<T, CAP>) <: 1",
        ),
    ] {
        assert_eq!(
            reduced(t, &call, lhs, Rel::Subtype, rhs),
            expected.map(|bound| vec![(var, bound)]),
            "{case}"
        );
    }
}

#[test]
fn a_constraint_without_a_constant_is_reduced_by_its_structure() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let mut call = Call::new(t);
    let var = call.var();
    let ty = call.ty(var);
    assert_eq!(
        reduced(
            t,
            &call,
            t.bare("Box", t.int()),
            Rel::Subtype,
            t.bare("Box", ty)
        ),
        Some(vec![(var, Bound::equal(t.int(), BoundSource::Argument(0)))])
    );
}

/// `T : Comparable<T>` with an argument that makes `T` the constant's own
/// type: K2 takes any two constants as comparable.
#[test]
fn a_self_comparable_variable_can_equal_a_constant() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    for class in comparables(t) {
        let mut call = Call::new(t);
        let var = call.var();
        let bound = t.applied(class, [TypeArg::Invariant(call.ty(var))]);
        call.bound(
            var,
            [declared(bound), equal(t.literal(1)), lower(t.literal(1))],
        );
        assert_eq!(call.solve(var), Some(t.int()));
        assert!(!call.session.inconsistent);
    }
}

/// `val x: Long = maxOf(1, 2)`: the bound `Comparable<T>` leaves the constants
/// open until the target names their type.
#[test]
fn a_self_comparable_call_takes_the_type_of_its_target() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let [kotlin, java] = comparables(t);
    for (class, projected) in [(kotlin, false), (java, true)] {
        for (target, expected) in [
            (None, t.int()),
            (Some(t.long()), t.long()),
            (Some(t.byte()), t.byte()),
        ] {
            let mut call = Call::new(t);
            let var = call.var();
            let arg = if projected {
                TypeArg::Contravariant(call.ty(var))
            } else {
                TypeArg::Invariant(call.ty(var))
            };
            let bound = t.applied(class, [arg]);
            for bound in [
                Some(declared(bound)),
                Some(lower(t.literal(1))),
                Some(Bound::lower(t.literal(2), BoundSource::Argument(1))),
                target.map(upper),
            ]
            .into_iter()
            .flatten()
            {
                call.session.push_bound(var, bound);
            }
            assert_eq!(call.solve(var), Some(expected), "{target:?}");
            assert!(!call.session.inconsistent, "{target:?}");
        }
    }
}
