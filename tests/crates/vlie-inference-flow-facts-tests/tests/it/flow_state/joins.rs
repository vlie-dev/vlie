// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The facts that survive where alternative paths meet.

use vlie_inference_flow_facts::Narrowing;
use vlie_salsa::TestDb;
use vlie_type_model::{PrimitiveType, Type};

use super::{Classes, all_facts, branch};
use crate::support::{flow, known, local, member};

#[test]
fn a_fact_of_both_branches_holds_after_them() {
    let db = TestDb::default();
    let int = Type::new_primitive(db.db(), PrimitiveType::Int);
    let mut flow = flow(db.db());
    branch(
        &mut flow,
        |then| {
            then.narrow_target(&local(0), Narrowing::NotNull);
            then.narrow_target(&local(0), Narrowing::IsNotType(int));
            then.narrow_target(&member(&local(1), "p"), Narrowing::Null);
        },
        |other| {
            other.narrow_target(&local(0), Narrowing::NotNull);
            other.narrow_target(&member(&local(1), "p"), Narrowing::Null);
        },
    );
    assert_eq!(
        all_facts(db.db(), &flow),
        [
            (local(0), Narrowing::NotNull),
            (member(&local(1), "p"), Narrowing::Null),
        ]
    );
}

#[test]
fn a_fact_of_one_branch_is_unknown_after_both() {
    let db = TestDb::default();
    for in_then in [true, false] {
        let mut flow = flow(db.db());
        branch(
            &mut flow,
            |then| {
                if in_then {
                    then.narrow_target(&local(0), Narrowing::NotNull);
                }
            },
            |other| {
                if !in_then {
                    other.narrow_target(&local(0), Narrowing::NotNull);
                }
            },
        );
        assert_eq!(all_facts(db.db(), &flow), [], "in `then`: {in_then}");
    }
}

#[test]
fn a_fact_from_before_the_branches_survives_unless_one_writes_the_place() {
    let db = TestDb::default();
    let (kept, written) = (local(0), local(1));
    let mut flow = flow(db.db());
    flow.narrow_target(&kept, Narrowing::NotNull);
    flow.narrow_target(&written, Narrowing::NotNull);
    branch(&mut flow, |_| {}, |other| other.clear_target(&written));
    assert_eq!(all_facts(db.db(), &flow), [(kept, Narrowing::NotNull)]);
}

/// Kotlin knows that a value is a `Base` if it is a `Left` on one path and a
/// `Right` on the other, and that it isn't null if no path lets it be. Java
/// keeps only what both paths say in the same words.
#[test]
fn kotlin_joins_what_different_facts_of_two_paths_prove() {
    // `None` is the null check, which names no type.
    for (left, right, in_kotlin, in_java) in [
        (Some("Left"), Some("Right"), Some(Some("Base")), None),
        (Some("Both"), Some("Base"), Some(Some("Base")), None),
        (Some("Left"), Some("Mark"), Some(None), None),
        (Some("Left"), None, Some(None), None),
        (None, Some("Left"), Some(None), None),
        (
            Some("Left"),
            Some("Left"),
            Some(Some("Left")),
            Some(Some("Left")),
        ),
        (None, None, Some(None), Some(None)),
    ] {
        for (classes, language, expected) in [
            (Classes::kotlin(), "Kotlin", in_kotlin),
            (Classes::java(), "Java", in_java),
        ] {
            let fact = |name: Option<&str>| {
                name.map_or(Narrowing::NotNull, |name| {
                    Narrowing::IsType(classes.of(name))
                })
            };
            let mut flow = classes.flow();
            branch(
                &mut flow,
                |then| then.narrow_target(&local(0), fact(left)),
                |other| other.narrow_target(&local(0), fact(right)),
            );
            assert_eq!(
                known(&flow, &local(0)),
                expected.map(fact).into_iter().collect::<Vec<_>>(),
                "{language}: {left:?} and {right:?}"
            );
        }
    }
}

#[test]
fn a_branch_that_ends_the_flow_leaves_the_facts_of_the_other() {
    let db = TestDb::default();
    for dead_then in [true, false] {
        let mut flow = flow(db.db());
        branch(
            &mut flow,
            |then| {
                then.narrow_target(&local(0), Narrowing::NotNull);
                if dead_then {
                    then.end_normal_flow();
                }
            },
            |other| {
                other.narrow_target(&local(1), Narrowing::NotNull);
                if !dead_then {
                    other.end_normal_flow();
                }
            },
        );
        assert!(flow.has_normal_flow());
        let kept = local(u32::from(dead_then));
        assert_eq!(
            all_facts(db.db(), &flow),
            [(kept, Narrowing::NotNull)],
            "dead `then`: {dead_then}"
        );
    }
}

/// Code that can't run is still analyzed, with what both paths knew.
#[test]
fn two_branches_that_end_the_flow_leave_their_common_facts_to_dead_code() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.narrow_target(&local(0), Narrowing::NotNull);
    branch(
        &mut flow,
        |then| {
            then.narrow_target(&local(1), Narrowing::NotNull);
            then.end_normal_flow();
        },
        |other| other.end_normal_flow(),
    );
    assert!(!flow.has_normal_flow());
    assert_eq!(all_facts(db.db(), &flow), [(local(0), Narrowing::NotNull)]);
}

#[test]
fn a_point_joined_with_itself_keeps_its_facts() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.alias(&local(1), &local(0));
    flow.narrow_target(&local(0), Narrowing::NotNull);
    let point = flow.freeze_point();
    let joined = flow.join_nodes(point, point);
    flow.follow_point(joined);
    assert!(flow.is_alias(&local(1)));
    assert_eq!(all_facts(db.db(), &flow), [(local(0), Narrowing::NotNull)]);
}

#[test]
fn a_join_leaves_the_facts_of_the_joined_points_alone() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    let entry = flow.freeze_point();
    flow.narrow_target(&local(0), Narrowing::NotNull);
    let checked = flow.freeze_point();
    let joined = flow.join_nodes(entry, checked);
    flow.follow_point(joined);
    assert!(!flow.has_narrowing(&local(0)));
    flow.follow_point(checked);
    assert!(flow.has_narrowing(&local(0)));
}
