// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What two alternative paths both prove about a place.
//!
//! Kotlin's rule is that of K2's `LogicSystem.or`: the types that each path
//! proves are intersected, and the value has the common supertype of both.

use vlie_declaration_index::resolve_type_id_in_view;
use vlie_hir_queries::WhenCase;
use vlie_inference_flow_facts::join::common_facts_with;
use vlie_inference_flow_facts::{NarrowTarget, Narrowing, checker_for, excludes_null};
use vlie_type_model::{Nullability, Type, TypeKind};

use crate::declared_types::Declarations;
use crate::support::{local, member};

use Narrowing::{IsNotType, IsType, NotEqualTo, NotNull, Null};

const KOTLIN: &str = "\
open class Base
interface Mark
interface Tag
class Left : Base()
class Right : Base()
class Both : Base(), Mark
class Same : Base(), Mark
class Alone
open class Cell<out T>
class UnknownCell : Cell<Missing>()
class OtherUnknownCell : Cell<Missing>()
class Sink<in T>
class Box<T>
interface Ordered<in T>
class One : Ordered<One>
class Two : Ordered<Two>
class Bounds<T : Both?, U : Same?, V : Left, W>
";

const JAVA: &str = "\
class Base {}
class Left extends Base {}
class Right extends Base {}
";

/// The facts about one place after a join of paths that prove `left` and
/// `right` about it.
fn joined<'db>(
    types: &'db Declarations,
    left: &[Narrowing<'db>],
    right: &[Narrowing<'db>],
) -> Vec<Narrowing<'db>> {
    let about = |facts: &[Narrowing<'db>]| -> Vec<_> {
        facts.iter().map(|fact| (local(0), fact.clone())).collect()
    };
    common_facts_with(types.db(), types.view(), &about(left), &about(right))
        .into_iter()
        .map(|(target, fact)| {
            assert_eq!(target, local(0));
            fact
        })
        .collect()
}

/// [`joined`], which has to be the same whichever path comes first.
fn joined_either_way<'db>(
    types: &'db Declarations,
    left: &[Narrowing<'db>],
    right: &[Narrowing<'db>],
) -> Vec<Narrowing<'db>> {
    let facts = joined(types, left, right);
    assert_eq!(joined(types, right, left), facts, "the paths swapped");
    facts
}

/// The parts of an intersection, with its nullability.
fn parts<'db>(types: &'db Declarations, fact: &Narrowing<'db>) -> (Vec<Type<'db>>, Nullability) {
    let IsType(ty) = fact else {
        panic!("a type fact: {fact:?}");
    };
    let TypeKind::Intersection(parts) = ty.kind(types.db()) else {
        panic!("an intersection: {fact:?}");
    };
    (parts.to_vec(), ty.nullability(types.db()))
}

#[test]
fn different_tested_types_join_to_their_common_supertype() {
    let types = Declarations::kotlin(KOTLIN);
    for (left, right, expected) in [
        (&["Left"][..], &["Right"][..], "Base"),
        (&["Left"], &["Base"], "Base"),
        (&["Left?"], &["Right"], "Base?"),
        (&["Left?"], &["Right?"], "Base?"),
        (&["Left!"], &["Right"], "Base!"),
        // Each path proves what all its tests prove together.
        (&["Base", "Left"], &["Right"], "Base"),
        (&["Base", "Left"], &["Left", "Mark"], "Left"),
        (&["Left", "Base"], &["Mark", "Left"], "Left"),
        // A test that excludes null does so for the other tests of its path.
        (&["Left?", "Mark"], &["Right"], "Base"),
    ] {
        let tests = |names: &[&str]| -> Vec<_> {
            names.iter().map(|name| IsType(types.ty(name))).collect()
        };
        let facts = joined_either_way(&types, &tests(left), &tests(right));
        assert_eq!(
            facts.last(),
            Some(&IsType(types.ty(expected))),
            "{left:?} or {right:?}: {facts:?}"
        );
    }
}

#[test]
fn several_common_supertypes_join_to_their_intersection() {
    let types = Declarations::kotlin(KOTLIN);
    let (both, same) = (types.ty("Both"), types.ty("Same"));
    for (left, right, nullability) in [
        (both, same, Nullability::NotNull),
        (both, types.ty("Same?"), Nullability::Nullable),
        (types.ty("Both!"), same, Nullability::Unknown),
    ] {
        let facts = joined(&types, &[IsType(left)], &[IsType(right)]);
        assert_eq!(facts.len(), 1, "{facts:?}");
        let suffix = match nullability {
            Nullability::NotNull => "",
            Nullability::Nullable => "?",
            Nullability::Unknown => "!",
        };
        let common = ["Base", "Mark"].map(|name| types.ty(&format!("{name}{suffix}")));
        assert_eq!(parts(&types, &facts[0]), (common.to_vec(), nullability));
    }
}

#[test]
fn type_arguments_take_part_in_the_common_supertype() {
    let types = Declarations::kotlin(KOTLIN);
    let cell = |argument| IsType(types.generic("Cell", &[types.ty(argument)]));
    assert_eq!(
        joined_either_way(&types, &[cell("Left")], &[cell("Right")]),
        [cell("Base")]
    );
}

#[test]
fn types_with_only_any_in_common_prove_no_more_than_non_null() {
    let types = Declarations::kotlin(KOTLIN);
    for (left, right, expected) in [
        ("Left", "Alone", &[NotNull][..]),
        ("Left?", "Alone", &[]),
        ("Left?", "Alone?", &[]),
        ("Left!", "Alone", &[]),
    ] {
        assert_eq!(
            joined_either_way(
                &types,
                &[IsType(types.ty(left))],
                &[IsType(types.ty(right))]
            ),
            expected,
            "{left} or {right}"
        );
    }
}

/// Every value has these types, so a test for one says nothing more than that
/// the value isn't null.
#[test]
fn a_class_at_the_top_of_the_hierarchy_is_no_common_supertype() {
    let types = Declarations::kotlin_with_top_classes(KOTLIN);
    let db = types.db();
    let top = |package, name, nullability| {
        let base = resolve_type_id_in_view(db, types.view(), package, name)
            .unwrap_or_else(|| panic!("{package}.{name}"));
        let kind = TypeKind::Applied {
            base,
            args: Box::default(),
            outer: None,
        };
        let ty = Type::new(db, kind, nullability);
        assert!(!ty.has_error(db), "{package}.{name} is declared");
        ty
    };
    let (any, nullable_any) = (
        top("kotlin", "Any", Nullability::NotNull),
        top("kotlin", "Any", Nullability::Nullable),
    );
    let object = top("java.lang", "Object", Nullability::NotNull);
    for (left, right, expected) in [
        (types.ty("Left"), types.ty("Alone"), &[NotNull][..]),
        (types.ty("Left?"), types.ty("Alone"), &[]),
        (any, types.ty("Left"), &[NotNull]),
        (nullable_any, types.ty("Left"), &[]),
        (object, types.ty("Left"), &[NotNull]),
    ] {
        assert_eq!(
            joined_either_way(&types, &[IsType(left)], &[IsType(right)]),
            expected,
            "{left:?} or {right:?}"
        );
    }
}

#[test]
fn a_path_without_a_type_leaves_only_what_both_know_of_null() {
    let types = Declarations::kotlin(KOTLIN);
    let left = IsType(types.ty("Left"));
    let nullable = IsType(types.ty("Left?"));
    for (one, other, expected) in [
        (std::slice::from_ref(&left), &[NotNull][..], &[NotNull][..]),
        (std::slice::from_ref(&nullable), &[NotNull], &[]),
        (&[nullable.clone(), NotNull], &[NotNull], &[NotNull]),
        (std::slice::from_ref(&left), &[], &[]),
        (&[NotNull], &[Null], &[]),
        (
            std::slice::from_ref(&left),
            &[IsNotType(types.ty("Right"))],
            &[],
        ),
        (
            std::slice::from_ref(&left),
            &[NotEqualTo(WhenCase::Null)],
            &[],
        ),
    ] {
        assert_eq!(
            joined_either_way(&types, one, other),
            expected,
            "{one:?} or {other:?}"
        );
    }
}

/// `x == null || x is Left` makes `x` a `Left?`, as K2 types a null check
/// as a test for `Nothing?`.
#[test]
fn a_null_path_makes_the_type_of_the_other_path_nullable() {
    let types = Declarations::kotlin(KOTLIN);
    let nullable = IsType(types.ty("Left?"));
    let nothing = IsType(Type::null_type(types.db()));
    for null in [
        &[Null][..],
        &[nothing],
        &[Null, NotEqualTo(WhenCase::Boolean(true))],
    ] {
        for tested in ["Left", "Left?", "Left!"] {
            assert_eq!(
                joined_either_way(&types, null, &[IsType(types.ty(tested))]),
                std::slice::from_ref(&nullable),
                "{null:?} or {tested}"
            );
        }
    }
}

#[test]
fn a_path_that_is_null_whatever_it_tested_adds_only_null() {
    let types = Declarations::kotlin(KOTLIN);
    assert_eq!(
        joined_either_way(
            &types,
            &[Null, IsType(types.ty("Right?"))],
            &[IsType(types.ty("Left"))]
        ),
        [IsType(types.ty("Left?"))]
    );
    assert_eq!(
        joined_either_way(
            &types,
            &[IsType(types.ty("Right?")), Null],
            &[IsType(types.ty("Left"))]
        ),
        [IsType(types.ty("Left?"))]
    );
}

#[test]
fn a_fact_of_both_paths_stays_as_it_is() {
    let types = Declarations::kotlin(KOTLIN);
    let test = |name| IsType(types.ty(name));
    let not_right = IsNotType(types.ty("Right"));
    for (left, right, expected) in [
        (
            vec![test("Left"), NotNull],
            vec![test("Left"), NotNull],
            vec![test("Left"), NotNull],
        ),
        (vec![Null], vec![Null], vec![Null]),
        (
            vec![not_right.clone(), test("Left")],
            vec![not_right.clone()],
            vec![not_right.clone()],
        ),
        // The type both paths test implies what they have in common.
        (
            vec![test("Left"), test("Mark")],
            vec![test("Left"), test("Tag")],
            vec![test("Left")],
        ),
        // What only the differing tests prove is added to it.
        (
            vec![NotNull, test("Left")],
            vec![NotNull, test("Right")],
            vec![NotNull, test("Base")],
        ),
        (
            vec![test("Mark"), test("Left")],
            vec![test("Right"), test("Mark")],
            vec![test("Mark")],
        ),
    ] {
        let facts = joined(&types, &left, &right);
        assert_eq!(&facts[..expected.len()], expected, "{left:?} or {right:?}");
        let implied = facts[expected.len()..].iter().all(|fact| {
            let (parts, _) = parts(&types, fact);
            parts.contains(&types.ty("Mark")) && parts.contains(&types.ty("Base"))
        });
        assert!(implied, "{left:?} or {right:?}: {facts:?}");
    }
}

#[test]
fn java_keeps_only_the_facts_of_both_paths() {
    let types = Declarations::java(JAVA);
    let test = |name| IsType(types.ty(name));
    for (left, right, expected) in [
        (vec![test("Left")], vec![test("Right")], vec![]),
        (vec![test("Left")], vec![NotNull], vec![]),
        (vec![Null], vec![test("Left")], vec![]),
        (
            vec![test("Left"), NotNull],
            vec![NotNull, test("Right")],
            vec![NotNull],
        ),
        (
            vec![test("Left"), NotNull],
            vec![NotNull, test("Left")],
            vec![test("Left"), NotNull],
        ),
    ] {
        assert_eq!(
            joined(&types, &left, &right),
            expected,
            "{left:?} or {right:?}"
        );
    }
}

#[test]
fn an_unresolved_or_unsolved_type_proves_no_common_supertype() {
    let types = Declarations::kotlin(KOTLIN);
    let error = Type::new_error(types.db());
    let left = [IsType(types.generic("Cell", &[types.ty("Left")]))];
    for (unknown, expected) in [
        (error, &[][..]),
        (types.unsolved(), &[]),
        (types.generic("Cell", &[error]), &[]),
        // The class is known to hold no null, whatever its argument is.
        (types.generic("Cell", &[types.unsolved()]), &[NotNull]),
    ] {
        assert_eq!(
            joined_either_way(&types, &[IsType(unknown)], &left),
            expected,
            "{unknown:?}"
        );
    }
}

#[test]
fn an_unknown_type_is_no_obstacle_to_the_other_tests_of_its_path() {
    let types = Declarations::kotlin(KOTLIN);
    for unknown in [Type::new_error(types.db()), types.unsolved()] {
        assert_eq!(
            joined_either_way(
                &types,
                &[IsType(unknown), IsType(types.ty("Left"))],
                &[IsType(types.ty("Right"))]
            ),
            [IsType(types.ty("Base"))],
            "{unknown:?}"
        );
    }
}

#[test]
fn a_common_supertype_with_an_unresolved_argument_is_no_proof() {
    let types = Declarations::kotlin(KOTLIN);
    assert_eq!(
        joined_either_way(
            &types,
            &[IsType(types.ty("UnknownCell"))],
            &[IsType(types.ty("OtherUnknownCell"))]
        ),
        [NotNull]
    );
}

/// An unresolved type is below every type, which says nothing of the value.
#[test]
fn an_unresolved_type_of_both_paths_hides_no_common_supertype() {
    let types = Declarations::kotlin(KOTLIN);
    let error = IsType(Type::new_error(types.db()));
    assert_eq!(
        joined_either_way(
            &types,
            &[error.clone(), IsType(types.ty("Left"))],
            &[error.clone(), IsType(types.ty("Right"))]
        ),
        [error, IsType(types.ty("Base"))]
    );
}

/// Types of every kind that a test or a declaration can prove.
fn tested_types(types: &Declarations) -> Vec<Type<'_>> {
    let db = types.db();
    let (left, both) = (types.ty("Left"), types.ty("Both"));
    let function = |param, ret| TypeKind::Function {
        receiver: None,
        params: Box::new([param]),
        ret,
        suspend: false,
    };
    let mut kinds: Vec<_> = [
        "Base", "Mark", "Left", "Right", "Both", "Same", "Alone", "One", "Two",
    ]
    .iter()
    .map(|name| types.ty(name).kind(db).clone())
    .collect();
    kinds.extend((0..4).map(|index| types.variable("Bounds", index).kind(db).clone()));
    for generic in ["Cell", "Sink", "Box"] {
        for argument in [left, both, types.ty("Base?"), types.variable("Bounds", 3)] {
            kinds.push(types.generic(generic, &[argument]).kind(db).clone());
        }
    }
    kinds.extend([
        function(left, both),
        function(both, left),
        TypeKind::Array(left),
        TypeKind::Array(both),
    ]);
    let mut tested = Vec::new();
    for (mark, nullability) in [
        ("", Nullability::NotNull),
        ("?", Nullability::Nullable),
        ("!", Nullability::Unknown),
    ] {
        tested.extend(
            kinds
                .iter()
                .map(|kind| Type::new(db, kind.clone(), nullability)),
        );
        tested.extend([["Left", "Mark"], ["Right", "Tag"]].map(|names| {
            let parts = names.map(|name| types.ty(&format!("{name}{mark}")));
            types.intersection(&parts, nullability)
        }));
    }
    tested
}

#[test]
fn a_joined_type_is_a_supertype_of_what_each_path_proves() {
    let types = Declarations::kotlin(KOTLIN);
    let (db, view) = (types.db(), types.view());
    let tested = tested_types(&types);
    let mut proved = 0;
    for left in &tested {
        for right in &tested {
            let facts = joined(&types, &[IsType(*left)], &[IsType(*right)]);
            for fact in &facts {
                let IsType(joined) = fact else {
                    assert_eq!(*fact, NotNull);
                    continue;
                };
                proved += 1;
                for path in [left, right] {
                    assert!(
                        checker_for(db, view, [*path, *joined]).is_subtype(*path, *joined),
                        "{path:?} below {joined:?}, from {left:?} or {right:?}"
                    );
                }
            }
            let excluded = facts.iter().any(|fact| match fact {
                IsType(ty) => excludes_null(db, view, *ty),
                _ => *fact == NotNull,
            });
            assert_eq!(
                excluded,
                [left, right].iter().all(|ty| excludes_null(db, view, **ty)),
                "null after {left:?} or {right:?}: {facts:?}"
            );
        }
    }
    assert!(proved > tested.len(), "{proved} joined types");
}

#[test]
fn a_dead_path_of_type_nothing_adds_no_type() {
    let types = Declarations::kotlin(KOTLIN);
    let nothing = Type::new_never(types.db(), Nullability::NotNull);
    assert_eq!(
        joined_either_way(&types, &[IsType(nothing)], &[IsType(types.ty("Left"))]),
        [NotNull]
    );
}

#[test]
fn an_intersection_keeps_the_nullability_that_all_its_tests_allow() {
    let types = Declarations::kotlin(KOTLIN);
    // `Both` and a path of unrelated tests have `Base & Mark` in common.
    for (base, mark, other, expected) in [
        ("Base?", "Mark?", "Both?", Nullability::Nullable),
        ("Base?", "Mark?", "Both", Nullability::Nullable),
        // A platform type with a nullable one can still be null.
        ("Base?", "Mark!", "Both", Nullability::Unknown),
        ("Base!", "Mark?", "Both", Nullability::Unknown),
        ("Base!", "Mark!", "Both", Nullability::Unknown),
        // One type that excludes null excludes it for the value.
        ("Base", "Mark?", "Both", Nullability::NotNull),
        ("Base!", "Mark", "Both", Nullability::NotNull),
    ] {
        let facts = joined(
            &types,
            &[IsType(types.ty(base)), IsType(types.ty(mark))],
            &[IsType(types.ty(other))],
        );
        let (_, nullability) = parts(&types, &facts[0]);
        assert_eq!(nullability, expected, "{base} & {mark} or {other}");
    }
}

#[test]
fn a_null_check_makes_every_test_of_its_path_non_null() {
    let types = Declarations::kotlin(KOTLIN);
    assert_eq!(
        joined_either_way(
            &types,
            &[IsType(types.ty("Left?")), NotNull],
            &[IsType(types.ty("Right"))]
        ),
        [IsType(types.ty("Base"))]
    );
}

#[test]
fn tests_of_two_type_variables_meet_in_an_intersection_of_both() {
    let types = Declarations::kotlin(KOTLIN);
    for nullability in [Nullability::NotNull, Nullability::Nullable] {
        let variable = |index| {
            let kind = types.variable("Bounds", index).kind(types.db()).clone();
            Type::new(types.db(), kind, nullability)
        };
        let (t, u) = (variable(0), variable(1));
        let met = types.intersection(&[t, u], nullability);
        assert_eq!(
            joined(&types, &[IsType(t), IsType(u)], &[IsType(met)]),
            [IsType(met)],
            "{nullability:?}"
        );
    }
}

#[test]
fn a_type_variable_joins_through_its_bound() {
    let types = Declarations::kotlin(KOTLIN);
    assert_eq!(
        joined_either_way(
            &types,
            &[IsType(types.variable("Bounds", 2))],
            &[IsType(types.ty("Right"))]
        ),
        [IsType(types.ty("Base"))]
    );
}

#[test]
fn each_place_is_joined_apart_in_the_order_of_the_left_path() {
    let types = Declarations::kotlin(KOTLIN);
    let test = |name| IsType(types.ty(name));
    let (x, y, z) = (local(0), local(1), member(&local(0), "p"));
    let left = [
        (z.clone(), NotNull),
        (x.clone(), NotNull),
        (y.clone(), test("Left")),
        (x.clone(), test("Left")),
        (local(7), NotNull),
    ];
    let right = [
        (x.clone(), test("Right")),
        (local(8), NotNull),
        (y.clone(), test("Left")),
        (x.clone(), NotNull),
        (z.clone(), NotNull),
    ];
    assert_eq!(
        common_facts_with(types.db(), types.view(), &left, &right),
        [
            (z, NotNull),
            (x.clone(), NotNull),
            (x, test("Base")),
            (y, test("Left")),
        ]
    );
}

#[test]
fn a_path_without_facts_leaves_none() {
    let types = Declarations::kotlin(KOTLIN);
    let facts: [(NarrowTarget<'_>, _); 1] = [(local(0), NotNull)];
    assert_eq!(common_facts_with(types.db(), types.view(), &facts, &[]), []);
    assert_eq!(common_facts_with(types.db(), types.view(), &[], &facts), []);
}

#[test]
fn the_checker_of_a_body_keeps_each_type_variable_apart() {
    let types = Declarations::kotlin(KOTLIN);
    let (t, w) = (types.variable("Bounds", 2), types.variable("Bounds", 3));
    let left = types.ty("Left");
    let cell = |argument| types.generic("Cell", &[argument]);
    for (sub, sup, expected) in [
        (t, t, true),
        (t, left, true),
        (left, t, false),
        (w, t, false),
        (t, w, false),
        (cell(t), cell(left), true),
        (cell(left), cell(t), false),
    ] {
        let mut checker = checker_for(types.db(), types.view(), [sub, sup]);
        assert_eq!(
            checker.is_subtype(sub, sup),
            expected,
            "{sub:?} below {sup:?}"
        );
    }
}
