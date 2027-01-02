// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The type of a variable that only its upper bounds say anything of: what is
//! below all of them.

use super::{CLASSES, below, resolved};
use crate::capture::{Call, Types, kotlin};
use vlie_inference_constraints::bounds::{Bound, BoundSource};
use vlie_inference_constraints::{InferencePolicy, Resolution, StepSet};
use vlie_inference_constraints_kotlin::KotlinPolicy;
use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};
use vlie_type_relations::SubtypeChecker;

const INTERFACES: &str = "
    interface I1
    interface I2
    interface I3
    class Impl : I1, I2
    class Pair<A, B>
    class Holder<T, U, V : Any>
";

/// What a variable bounded above by `uppers`, and by nothing else, is.
fn meet<'db>(types: Types<'db>, uppers: &[Type<'db>]) -> Type<'db> {
    let mut call = Call::new(types);
    let var = call.var();
    for upper in uppers {
        call.bound(var, [below(*upper)]);
    }
    assert!(!call.session.inconsistent, "{uppers:?}");
    resolved(&call, types, var, StepSet::All).expect("upper bounds decide")
}

fn intersection<'db>(types: Types<'db>, parts: &[Type<'db>], null: Nullability) -> Type<'db> {
    Type::new(types.db, TypeKind::Intersection(parts.into()), null)
}

#[test]
fn unrelated_upper_bounds_meet_in_one_intersection_in_every_order() {
    let fixture = kotlin(INTERFACES);
    let types = Types::of(&fixture);
    let [i1, i2, i3] = ["I1", "I2", "I3"].map(|name| types.class(name));
    let three = intersection(types, &[i1, i2, i3], Nullability::NotNull);
    for uppers in [
        [i1, i2, i3],
        [i1, i3, i2],
        [i2, i1, i3],
        [i2, i3, i1],
        [i3, i1, i2],
        [i3, i2, i1],
    ] {
        assert_eq!(meet(types, &uppers), three, "{uppers:?}");
    }
    // A bound below another one says all the other does.
    let implementation = types.class("Impl");
    for uppers in [[i1, implementation], [implementation, i2]] {
        assert_eq!(meet(types, &uppers), implementation, "{uppers:?}");
    }
    assert_eq!(
        meet(types, &[i3, i2, implementation]),
        intersection(types, &[i3, implementation], Nullability::NotNull)
    );
}

/// The meet takes null only where every bound does, and a platform bound
/// leaves that open.
#[test]
fn a_meet_is_as_nullable_as_its_least_nullable_bound() {
    let fixture = kotlin(INTERFACES);
    let types = Types::of(&fixture);
    let (i1, i2) = (types.class("I1"), types.class("I2"));
    let (i1_null, i2_null) = (types.nullable(i1), types.nullable(i2));
    let (i1_platform, i2_platform) = (types.platform(i1), types.platform(i2));
    let non_null = intersection(types, &[i1, i2], Nullability::NotNull);
    let platform = intersection(types, &[i1_platform, i2_platform], Nullability::Unknown);
    let cases = [
        (i1_null, i2, non_null),
        (i1_platform, i2, non_null),
        (i1, i2_null, non_null),
        (i1_null, i2_platform, platform),
    ];
    for (first, second, expected) in cases {
        for uppers in [[first, second], [second, first]] {
            assert_eq!(meet(types, &uppers), expected, "{uppers:?}");
        }
    }
    let mut checker = SubtypeChecker::new(types.db, types.view);
    for part in [i1, i2] {
        assert!(checker.is_subtype(non_null, part), "{part:?}");
    }
    let nullable = meet(types, &[i1_null, i2_null]);
    assert_eq!(nullable, meet(types, &[i2_null, i1_null]));
    assert_eq!(nullable.nullability(types.db), Nullability::Nullable);
    // One bound is the meet as it is written.
    for only in [i1, i1_null, i1_platform] {
        assert_eq!(meet(types, &[only]), only);
    }
}

/// `T & U` of two unbounded parameters holds null where both values do, which
/// its parts say, so neither part becomes `T & Any`.
#[test]
fn a_meet_of_type_parameters_keeps_them_as_they_are() {
    let fixture = kotlin(INTERFACES);
    let types = Types::of(&fixture);
    let [t, u] = [0, 1].map(|index| types.parameter("Holder", index));
    let expected = intersection(types, &[t, u], Nullability::NotNull);
    for uppers in [[t, u], [u, t]] {
        assert_eq!(meet(types, &uppers), expected, "{uppers:?}");
    }
}

/// `kotlin.collections.List` and `java.util.List` are below each other, so
/// the choice between them may not depend on which came first.
#[test]
fn of_two_names_of_one_type_the_meet_is_the_same_in_both_orders() {
    let fixture = kotlin(INTERFACES);
    let types = Types::of(&fixture);
    let [read_only, java] = ["kotlin.collections", "java.util"].map(|package| {
        let name = FqName::from_segments(package, &["List"]);
        types.applied(TypeId::new(types.db, DeclOrigin::Error, name), [])
    });
    let met = meet(types, &[read_only, java]);
    assert_eq!(met, meet(types, &[java, read_only]));
    assert!([read_only, java].contains(&met), "{met:?}");
}

/// The key that orders the parts is as long as the type has different parts,
/// though each level names the one below it twice.
#[test]
fn a_type_that_repeats_its_parts_meets_another_in_linear_time() {
    let fixture = kotlin(INTERFACES);
    let types = Types::of(&fixture);
    let pair = types.id("Pair");
    let mut shared = types.class("I1");
    for _ in 0..28 {
        shared = types.applied(
            pair,
            [TypeArg::Invariant(shared), TypeArg::Invariant(shared)],
        );
    }
    let key = vlie_type_views::type_keys::canonical_type_key(types.db, shared);
    assert!(key.len() < 4096, "{} bytes", key.len());
    let met = meet(types, &[shared, types.class("I2")]);
    let TypeKind::Intersection(parts) = met.kind(types.db) else {
        panic!("an intersection: {met:?}");
    };
    assert_eq!(parts.len(), 2);
    assert!(parts.contains(&shared) && parts.contains(&types.class("I2")));
}

/// K2 drops an error type from an intersection with other types, so an
/// unknown upper bound leaves the known ones to decide, wherever it stands
/// among them, and decides nothing on its own.
#[test]
fn an_unknown_upper_bound_leaves_the_known_ones_to_decide() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let (animal, dog) = (types.class("Animal"), types.class("Dog"));
    let unknown = Type::new_error(types.db);
    let cases: [(&[Type<'_>], Option<Type<'_>>); 5] = [
        (&[unknown, animal], Some(animal)),
        (&[animal, unknown], Some(animal)),
        (&[animal, unknown, dog], Some(dog)),
        (&[unknown, dog, animal], Some(dog)),
        (&[unknown], None),
    ];
    for (uppers, expected) in cases {
        let mut call = Call::new(types);
        let var = call.var();
        for upper in uppers {
            call.bound(var, [below(*upper)]);
        }
        assert_eq!(
            resolved(&call, types, var, StepSet::All),
            expected,
            "{uppers:?}"
        );
    }
}

/// `Any?` and what Java calls `Object` are the bound of every type parameter,
/// so they say nothing; `Any` keeps null out.
#[test]
fn a_declared_bound_that_every_type_has_is_no_bound() {
    let fixture = kotlin(INTERFACES);
    let types = Types::of(&fixture);
    let any = types.builtin("Any");
    let number = types.builtin("Number");
    let object = |nullability| {
        let name = FqName::from_segments("java.lang", &["Object"]);
        let object = types.applied(TypeId::new(types.db, DeclOrigin::Error, name), []);
        Type::new(types.db, object.kind(types.db).clone(), nullability)
    };
    let mut call = Call::new(types);
    let var = call.var();
    let state = call.session.var(var).expect("a variable of the session");
    for default in [
        types.nullable(any),
        types.platform(any),
        object(Nullability::Unknown),
        object(Nullability::NotNull),
        object(Nullability::Nullable),
    ] {
        assert_eq!(
            KotlinPolicy.initial_bounds(types.db, state, &[default]),
            [],
            "{default:?}"
        );
    }
    let declared = |ty| Bound::upper(ty, BoundSource::DeclaredBound);
    let paired = types.bare("Pair", any);
    assert_eq!(
        KotlinPolicy.initial_bounds(types.db, state, &[any]),
        [declared(any)]
    );
    assert_eq!(
        KotlinPolicy.initial_bounds(types.db, state, &[types.nullable(any), number, paired]),
        [declared(number), declared(paired)]
    );
    assert!(matches!(
        KotlinPolicy.resolve(types.db, &call.session, state, StepSet::All),
        Resolution::NoBound
    ));
}
