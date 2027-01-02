// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The type a place has under the facts about it. Kotlin's follows from how
//! the compiler intersects the types of one value.

use vlie_hir_queries::WhenCase;
use vlie_inference_flow_facts::Narrowing;
use vlie_type_hierarchy::kotlin_nullability;
use vlie_type_model::{InferVarFlavour, InferVarId, Nullability, PrimitiveType, Type, TypeKind};

use super::Classes;
use crate::support::{binding, local, member};

const NOT_NULL: Nullability = Nullability::NotNull;
const NULLABLE: Nullability = Nullability::Nullable;
const PLATFORM: Nullability = Nullability::Unknown;

/// The type of a place declared as `declared` once `facts` hold about it.
fn narrowed<'db>(
    classes: &'db Classes,
    declared: Type<'db>,
    facts: &[Narrowing<'db>],
) -> Type<'db> {
    let mut flow = classes.flow();
    for fact in facts {
        flow.narrow_target(&local(0), fact.clone());
    }
    flow.narrowed_type(binding(0), declared, classes.db())
}

fn null_part(classes: &Classes) -> Type<'_> {
    Type::null_type(classes.db())
}

#[test]
fn a_place_without_facts_keeps_its_declared_type() {
    let classes = Classes::kotlin();
    for nullability in [NOT_NULL, NULLABLE, PLATFORM] {
        let declared = classes.with("Base", nullability);
        assert_eq!(narrowed(&classes, declared, &[]), declared);
    }
}

#[test]
fn a_null_check_makes_the_declared_type_non_null() {
    for classes in [Classes::kotlin(), Classes::java()] {
        for nullability in [NOT_NULL, NULLABLE, PLATFORM] {
            assert_eq!(
                narrowed(
                    &classes,
                    classes.with("Base", nullability),
                    &[Narrowing::NotNull]
                ),
                classes.of("Base"),
                "{nullability:?}"
            );
        }
    }
}

/// `T` can itself be a nullable type, so a non-null one is `T & Any`.
#[test]
fn a_null_check_of_a_kotlin_type_variable_makes_it_definitely_non_null() {
    let classes = Classes::kotlin();
    let definitely = kotlin_nullability::definitely_non_null(
        classes.db(),
        classes.view(),
        classes.variable(NOT_NULL),
    );
    for nullability in [NOT_NULL, NULLABLE] {
        assert_eq!(
            narrowed(
                &classes,
                classes.variable(nullability),
                &[Narrowing::NotNull]
            ),
            definitely,
            "{nullability:?}"
        );
    }
}

/// A place equal to `null` has the value of `Nothing?` and still the members
/// of its declared type. A non-null declared type makes the path impossible.
#[test]
fn a_kotlin_place_equal_to_null_is_an_instance_of_nothing_too() {
    let classes = Classes::kotlin();
    for (declared, expected) in [
        (NULLABLE, NULLABLE),
        (PLATFORM, NULLABLE),
        (NOT_NULL, NOT_NULL),
    ] {
        let base = classes.with("Base", declared);
        assert_eq!(
            narrowed(&classes, base, &[Narrowing::Null]),
            classes.intersection([base, null_part(&classes)], expected),
            "{declared:?}"
        );
    }
    let variable = classes.variable(NOT_NULL);
    assert_eq!(
        narrowed(&classes, variable, &[Narrowing::Null]),
        classes.intersection([variable, null_part(&classes)], NULLABLE),
        "a type variable that can be a nullable type"
    );
}

#[test]
fn a_null_type_test_preserves_the_declared_members() {
    let classes = Classes::kotlin();
    let base = classes.nullable("Base");
    let null = null_part(&classes);
    let intersection = classes.intersection([base, null], NULLABLE);
    for facts in [
        vec![Narrowing::IsType(null)],
        vec![Narrowing::Null, Narrowing::IsType(null)],
        vec![Narrowing::IsType(null), Narrowing::Null],
    ] {
        assert_eq!(narrowed(&classes, base, &facts), intersection, "{facts:?}");
    }
}

#[test]
fn null_adds_nothing_to_the_null_type_or_to_an_unresolved_one() {
    let classes = Classes::kotlin();
    let unresolved = Type::new_error(classes.db());
    for declared in [null_part(&classes), unresolved, classes.cell(unresolved)] {
        assert_eq!(narrowed(&classes, declared, &[Narrowing::Null]), declared);
    }
}

#[test]
fn a_java_place_equal_to_null_keeps_its_type() {
    let classes = Classes::java();
    let declared = classes.nullable("Base");
    assert_eq!(narrowed(&classes, declared, &[Narrowing::Null]), declared);
}

#[test]
fn a_failed_test_names_no_type() {
    let classes = Classes::kotlin();
    let declared = classes.nullable("Base");
    for fact in [
        Narrowing::IsNotType(classes.of("Both")),
        Narrowing::NotEqualTo(WhenCase::Null),
    ] {
        assert_eq!(
            narrowed(&classes, declared, std::slice::from_ref(&fact)),
            declared,
            "{fact:?}"
        );
    }
}

#[test]
fn a_tested_subtype_replaces_the_declared_type() {
    for classes in [Classes::kotlin(), Classes::java()] {
        for nullability in [NOT_NULL, NULLABLE, PLATFORM] {
            assert_eq!(
                narrowed(
                    &classes,
                    classes.with("Base", nullability),
                    &[Narrowing::IsType(classes.of("Both"))]
                ),
                classes.of("Both"),
                "{nullability:?}"
            );
        }
    }
}

/// The supertype of a declared type says nothing new about the value.
#[test]
fn a_tested_supertype_keeps_the_declared_type() {
    for classes in [Classes::kotlin(), Classes::java()] {
        for supertype in ["Base", "Mark"] {
            assert_eq!(
                narrowed(
                    &classes,
                    classes.of("Both"),
                    &[Narrowing::IsType(classes.of(supertype))]
                ),
                classes.of("Both"),
                "{supertype}"
            );
        }
    }
}

#[test]
fn a_kotlin_test_of_a_supertype_proves_a_nullable_value_non_null() {
    let classes = Classes::kotlin();
    for nullability in [NULLABLE, PLATFORM] {
        assert_eq!(
            narrowed(
                &classes,
                classes.with("Both", nullability),
                &[Narrowing::IsType(classes.of("Base"))]
            ),
            classes.of("Both"),
            "{nullability:?}"
        );
    }
}

/// A cast to `Both?` of a value that isn't null gives a `Both`.
#[test]
fn a_kotlin_cast_to_a_nullable_subtype_keeps_a_non_null_value_non_null() {
    let classes = Classes::kotlin();
    assert_eq!(
        narrowed(
            &classes,
            classes.of("Base"),
            &[Narrowing::IsType(classes.nullable("Both"))]
        ),
        classes.of("Both")
    );
}

#[test]
fn unrelated_kotlin_types_intersect_and_exclude_null_if_either_does() {
    let classes = Classes::kotlin();
    for (declared, tested, parts, expected) in [
        (NOT_NULL, NOT_NULL, [NOT_NULL, NOT_NULL], NOT_NULL),
        (NULLABLE, NOT_NULL, [NOT_NULL, NOT_NULL], NOT_NULL),
        (PLATFORM, NOT_NULL, [NOT_NULL, NOT_NULL], NOT_NULL),
        (NOT_NULL, NULLABLE, [NOT_NULL, NOT_NULL], NOT_NULL),
        (NOT_NULL, PLATFORM, [NOT_NULL, NOT_NULL], NOT_NULL),
        (NULLABLE, NULLABLE, [NULLABLE, NULLABLE], NULLABLE),
        (NULLABLE, PLATFORM, [NULLABLE, PLATFORM], PLATFORM),
        (PLATFORM, NULLABLE, [PLATFORM, NULLABLE], PLATFORM),
        (PLATFORM, PLATFORM, [PLATFORM, PLATFORM], PLATFORM),
    ] {
        assert_eq!(
            narrowed(
                &classes,
                classes.with("Base", declared),
                &[Narrowing::IsType(classes.with("Mark", tested))]
            ),
            classes.intersection(
                [
                    classes.with("Base", parts[0]),
                    classes.with("Mark", parts[1])
                ],
                expected
            ),
            "{declared:?} tested as {tested:?}"
        );
    }
}

/// An `instanceof` never holds for `null`, whatever the declared type says.
#[test]
fn unrelated_java_types_intersect_to_a_non_null_type() {
    let classes = Classes::java();
    for declared in [NOT_NULL, NULLABLE, PLATFORM] {
        let base = classes.with("Base", declared);
        assert_eq!(
            narrowed(&classes, base, &[Narrowing::IsType(classes.of("Mark"))]),
            classes.intersection([base, classes.of("Mark")], NOT_NULL),
            "{declared:?}"
        );
    }
}

#[test]
fn java_types_that_both_accept_null_intersect_to_one_that_does() {
    let classes = Classes::java();
    for (tested, expected) in [(NULLABLE, NULLABLE), (PLATFORM, NOT_NULL)] {
        let parts = [classes.nullable("Base"), classes.with("Mark", tested)];
        assert_eq!(
            narrowed(&classes, parts[0], &[Narrowing::IsType(parts[1])]),
            classes.intersection(parts, expected),
            "{tested:?}"
        );
    }
}

/// The most specific of the tested types wins in whichever order the tests
/// were made.
#[test]
fn the_order_of_the_tests_does_not_change_the_most_specific_type() {
    let classes = Classes::kotlin();
    let mark = Narrowing::IsType(classes.of("Mark"));
    let both = Narrowing::IsType(classes.of("Both"));
    for facts in [[mark.clone(), both.clone()], [both, mark]] {
        assert_eq!(
            narrowed(&classes, classes.nullable("Base"), &facts),
            classes.of("Both"),
            "{facts:?}"
        );
    }
}

#[test]
fn a_null_check_makes_every_part_non_null_before_or_after_a_cast() {
    let classes = Classes::kotlin();
    let cast = Narrowing::IsType(classes.nullable("Mark"));
    let expected = classes.intersection([classes.of("Base"), classes.of("Mark")], NOT_NULL);
    for facts in [
        [cast.clone(), Narrowing::NotNull],
        [Narrowing::NotNull, cast],
    ] {
        assert_eq!(
            narrowed(&classes, classes.nullable("Base"), &facts),
            expected,
            "{facts:?}"
        );
    }
}

/// Recovery relates an unresolved type to every other one, so the test is
/// taken at its word and no error follows from it.
#[test]
fn an_unresolved_type_gives_way_to_the_tested_one() {
    let classes = Classes::kotlin();
    let unresolved = Type::new_error(classes.db());
    let base = classes.of("Base");
    assert_eq!(
        narrowed(&classes, unresolved, &[Narrowing::IsType(base)]),
        base
    );
    assert_eq!(
        narrowed(&classes, base, &[Narrowing::IsType(unresolved)]),
        unresolved
    );
}

/// The declared type is no proven subtype of one with an unknown argument,
/// so the test isn't dropped as one that says nothing new.
#[test]
fn a_test_of_a_partly_known_supertype_is_kept() {
    let classes = Classes::kotlin();
    let leaf = classes.of("Leaf");
    let unsolved = Type::new(
        classes.db(),
        TypeKind::InferVar {
            id: InferVarId::new(0),
            flavour: InferVarFlavour::BuilderReceiver,
        },
        NOT_NULL,
    );
    for argument in [Type::new_error(classes.db()), unsolved] {
        let tested = classes.cell(argument);
        assert_eq!(
            narrowed(&classes, leaf, &[Narrowing::IsType(tested)]),
            classes.intersection([leaf, tested], NOT_NULL),
            "{argument:?}"
        );
    }
    assert_eq!(
        narrowed(
            &classes,
            leaf,
            &[Narrowing::IsType(classes.cell(classes.of("Base")))]
        ),
        leaf
    );
}

#[test]
fn distinct_primitive_types_are_both_kept() {
    let classes = Classes::kotlin();
    let int = Type::new_primitive(classes.db(), PrimitiveType::Int);
    let long = Type::new_primitive(classes.db(), PrimitiveType::Long);
    assert_eq!(
        narrowed(&classes, int, &[Narrowing::IsType(long)]),
        classes.intersection([int, long], NOT_NULL)
    );
    assert_eq!(narrowed(&classes, int, &[Narrowing::IsType(int)]), int);
}

#[test]
fn a_copy_has_the_type_its_source_was_narrowed_to() {
    let classes = Classes::kotlin();
    let declared = classes.nullable("Base");
    let mut flow = classes.flow();
    flow.alias(&local(1), &local(0));
    flow.narrow_target(&member(&local(0), "p"), Narrowing::NotNull);
    flow.narrow_target(&local(0), Narrowing::IsType(classes.of("Left")));
    assert_eq!(
        flow.narrowed_type(binding(1), declared, classes.db()),
        classes.of("Left")
    );
    assert_eq!(
        flow.narrowed_type_target(&member(&local(1), "p"), declared, classes.db()),
        classes.of("Base")
    );
}

#[test]
fn an_earlier_point_gives_the_type_the_place_had_there() {
    let classes = Classes::kotlin();
    let declared = classes.nullable("Base");
    let mut flow = classes.flow();
    let before = flow.freeze_point();
    flow.narrow_target(&local(0), Narrowing::NotNull);
    let checked = flow.freeze_point();
    flow.clear_target(&local(0));
    flow.narrow_target(&local(0), Narrowing::IsType(classes.of("Left")));

    for (point, expected) in [
        (before, declared),
        (checked, classes.of("Base")),
        (flow.top(), classes.of("Left")),
    ] {
        assert_eq!(
            flow.narrowed_type_in(point, &local(0), declared, classes.db()),
            expected
        );
    }
}
