// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whether a constraint without variables holds.

use super::{CLASSES, bounds};
use crate::capture::{Call, Types, kotlin};
use vlie_inference_constraints::Rel;
use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_type_model::{Type, TypeKind};

/// Asserts for each case, in a call without variables, whether it holds. A
/// constraint that holds records nothing.
fn assert_holds<'db>(types: Types<'db>, cases: &[(Type<'db>, Rel, Type<'db>, bool)]) {
    let call = Call::new(types);
    for &(lhs, rel, rhs, holds) in cases {
        assert_eq!(
            bounds(&call, types, lhs, rel, rhs),
            holds.then(Vec::new),
            "{lhs:?} {rel:?} {rhs:?}"
        );
    }
}

#[test]
fn nullability_is_part_of_the_question() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let (animal, dog) = (types.class("Animal"), types.class("Dog"));
    let (animal_null, dog_null) = (types.nullable(animal), types.nullable(dog));
    let null = Type::null_type(types.db);
    for rel in [Rel::Subtype, Rel::SubtypeUnchecked] {
        assert_holds(
            types,
            &[
                (dog, rel, animal, true),
                (animal, rel, dog, false),
                (dog, rel, animal_null, true),
                (dog_null, rel, animal_null, true),
                (dog_null, rel, animal, false),
                (null, rel, animal_null, true),
                (null, rel, animal, false),
                (types.nothing(), rel, animal, true),
                (types.array(dog), rel, types.builtin("Any"), true),
            ],
        );
    }
    assert_holds(
        types,
        &[
            (dog, Rel::Equal, animal, false),
            (animal, Rel::Equal, dog, false),
            (dog, Rel::Equal, dog_null, false),
            (dog_null, Rel::Equal, dog, false),
            (dog, Rel::Compatible, animal, true),
            (animal, Rel::Compatible, dog, false),
            (dog, Rel::Compatible, animal_null, true),
        ],
    );
}

/// `T!` is any type from `T` to `T?`, so it is below `T` and equal to both.
#[test]
fn a_platform_type_is_what_either_of_its_ends_is() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let (animal, dog) = (types.class("Animal"), types.class("Dog"));
    let dog_platform = types.platform(dog);
    let u = types.parameter("Holder", 0);
    let interval = types.flexible(dog, types.nullable(dog));
    assert_holds(
        types,
        &[
            (dog_platform, Rel::Subtype, animal, true),
            (types.platform(animal), Rel::Subtype, dog, false),
            (types.nullable(dog), Rel::Subtype, dog_platform, true),
            (dog_platform, Rel::Equal, dog, true),
            (types.nullable(dog), Rel::Equal, dog_platform, true),
            (dog_platform, Rel::Equal, types.nullable(dog), true),
            (types.platform(u), Rel::Subtype, u, true),
            (
                types.platform(types.array(dog)),
                Rel::Subtype,
                types.array(dog),
                true,
            ),
            (interval, Rel::Subtype, animal, true),
            (interval, Rel::Equal, dog, true),
            (types.nullable(dog), Rel::Subtype, interval, true),
        ],
    );
}

/// Two type parameters are related by their bounds alone, those of one
/// declaration too.
#[test]
fn a_declared_type_parameter_is_related_to_no_other() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let (any, any_null) = (types.builtin("Any"), types.any_nullable());
    let u = types.parameter("Holder", 0);
    let v = types.parameter("Holder", 1);
    let element = types.parameter("Box", 0);
    assert_holds(
        types,
        &[
            (u, Rel::Subtype, v, false),
            (v, Rel::Subtype, u, false),
            (u, Rel::Subtype, element, false),
            (
                types.bare("Box", u),
                Rel::Subtype,
                types.bare("Box", v),
                false,
            ),
            (
                types.bare("Box", u),
                Rel::Equal,
                types.bare("Box", v),
                false,
            ),
            (
                types.bare("Box", u),
                Rel::Subtype,
                types.out("Box", any_null),
                true,
            ),
            (u, Rel::Subtype, any_null, true),
            (u, Rel::Subtype, any, false),
            (v, Rel::Subtype, any, true),
            (types.nullable(v), Rel::Subtype, any, false),
        ],
    );
}

/// The bounds of a type parameter whose declaration isn't known could be
/// anything, so nothing is said against it.
#[test]
fn a_type_parameter_without_a_readable_declaration_fits_everything() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let owner = TypeId::new(
        types.db,
        DeclOrigin::Error,
        FqName::from_segments("gone", &["Missing"]),
    );
    let unreadable = types.non_null(TypeKind::TypeParam { owner, index: 0 });
    let dog = types.class("Dog");
    let (of_unreadable, of_dog) = (types.bare("Box", unreadable), types.bare("Box", dog));
    // As an argument it is a type of its own, which no bound makes `Dog`.
    for (lhs, rhs, holds) in [
        (unreadable, dog, true),
        (dog, unreadable, true),
        (of_unreadable, of_dog, false),
        (of_dog, of_unreadable, false),
    ] {
        for rel in [
            Rel::Subtype,
            Rel::SubtypeUnchecked,
            Rel::Equal,
            Rel::Compatible,
        ] {
            assert_holds(types, &[(lhs, rel, rhs, holds)]);
        }
    }
}
