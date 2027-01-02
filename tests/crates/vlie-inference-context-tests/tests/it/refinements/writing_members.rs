// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The member bodies whose inference the relation reads, and what it takes
//! from each result.

use std::sync::Arc;

use vlie_hir_queries::{Expr, FunctionLoc, InferenceResult, function_body};
use vlie_inference_context::refinements::{CapturedLocals, completed_capture_relation};
use vlie_salsa::Db;
use vlie_type_model::{PrimitiveType, Type};

use super::{Needs, Scene, inferred, local_named, reads, stored_types};
use crate::hooks::infer_bodies_with;

/// The name a body calls itself by: its first call of a name with an
/// underscore.
fn label(db: &dyn Db, body: FunctionLoc<'_>) -> String {
    function_body(db, body)
        .body
        .exprs
        .iter()
        .find_map(|(_, expr)| match expr {
            Expr::Call { method_name, .. } if method_name.starts_with('_') => {
                Some(method_name[1..].to_owned())
            }
            _ => None,
        })
        .unwrap_or_else(|| "?".to_owned())
}

fn labels(scene: &Scene, members: &[FunctionLoc<'_>]) -> String {
    let labels: Vec<_> = members
        .iter()
        .map(|&member| label(scene.db(), member))
        .collect();
    labels.join(" ")
}

#[test]
fn the_members_that_write_come_in_the_order_they_resolve() {
    for (name, statements, expected) in [
        ("no member", "keep { x = 1 }", ""),
        (
            "a member that writes nothing",
            "object { fun m() { _a(); use(x) } }",
            "",
        ),
        (
            "two methods",
            "object { fun b() { _b(); x = 1 }\nfun a() { _a(); x = 1 } }",
            "b a",
        ),
        (
            "a local class before an object",
            "class C { init { _class(); x = 1 } }\nobject { init { _object(); x = 1 } }",
            "class object",
        ),
        (
            "an object before a local class",
            "object { init { _object(); x = 1 } }\nclass C { init { _class(); x = 1 } }",
            "object class",
        ),
        (
            "the members around one that writes",
            "object { init { _outer(); object { fun m() { _inner(); x = 1 } } } }",
            "outer inner",
        ),
        (
            "an object in a lambda argument resolves later",
            "keep({ object { init { _later(); x = 1 } } }, object { init { _first(); x = 1 } })",
            "first later",
        ),
    ] {
        let scene = Scene::new(&format!("var x = 0\n{statements}"));
        let captures = scene.untyped();
        let members = captures.writing_members(scene.db());
        assert_eq!(labels(&scene, &members), expected, "{name}");
    }
}

const SCENE: &str = "var x = 0\nvar y = 0\nkeep { x = 1; y = null }\n\
                     object { fun m() { x = 2L; y = unknown(); y = 3 } }\nx = 4";

#[test]
fn the_first_stage_gives_each_value_its_type() {
    let scene = Scene::new(SCENE);
    let (db, owner) = (scene.db(), scene.function());
    let member = scene.bodies()[1];
    let mut captures = scene.untyped();
    assert_eq!(*captures.value_types(), []);
    captures.load_types(db, &inferred(db, owner));

    // `x = 4` follows the closures, which can read x.
    let mut expected: Vec<_> = [owner, member]
        .into_iter()
        .flat_map(|body| {
            stored_types(db, &function_body(db, body).body)
                .into_iter()
                .map(move |(id, ty)| (body, id, ty))
        })
        .collect();
    assert_eq!(expected.len(), 5);
    assert_eq!(*captures.value_types(), *expected);

    // The declaring body has no types of its own, and its members keep theirs.
    captures.load_types(db, &InferenceResult::empty());
    expected.retain(|&(body, ..)| body == member);
    assert_eq!(*captures.value_types(), *expected);
}

#[test]
fn a_snapshot_replaces_every_value() {
    let scene = Scene::new(SCENE);
    let (db, owner) = (scene.db(), scene.function());
    let mut captures = scene.untyped();
    captures.load_types(db, &inferred(db, owner));
    let complete = captures.value_types();
    captures.load_snapshot(db, &InferenceResult::empty());
    assert_eq!(*captures.value_types(), []);
    captures.load_snapshot(db, &inferred(db, owner));
    assert_eq!(captures.value_types(), complete);
}

#[test]
fn a_member_result_reports_whether_it_changes_the_relation() {
    let scene = Scene::new(SCENE);
    let db = scene.db();
    let member = scene.bodies()[1];
    let mut captures = scene.untyped();
    let result = inferred(db, member);
    assert!(captures.update_member_types(member, &result), "new types");
    assert!(
        !captures.update_member_types(member, &result),
        "the same types"
    );
    assert!(
        captures.update_member_types(member, &InferenceResult::empty()),
        "no types"
    );
    let empty = Scene::new("keep { }");
    assert!(
        !empty
            .untyped()
            .update_member_types(empty.function(), &inferred(empty.db(), empty.function()),),
        "no writes"
    );
}

#[test]
fn a_member_lambda_counts_as_its_result_classifies_it() {
    let scene = Scene::new("var x = 0\nobject { init { run { x = 1 } } }\nr1(x)");
    let (owner, x) = local_named(scene.db(), scene.function(), "x");
    let member = scene.bodies()[1];
    let mut ctx = scene.context(owner);
    let read = reads(&ctx, Needs::SameValue).remove(0).1;
    assert!(!ctx.local_read_unstable(owner, x, &read, |_| false));

    let captures = &mut ctx.captured_mutable_locals;
    assert!(captures.update_member_types(member, &InferenceResult::empty()));
    assert!(!captures.update_member_types(member, &InferenceResult::empty()));
    assert!(
        ctx.local_read_unstable(owner, x, &read, |_| false),
        "no result says that the lambda runs in place"
    );
    let captures = &mut ctx.captured_mutable_locals;
    assert!(captures.update_member_types(member, &inferred(scene.db(), member)));
    assert!(!ctx.local_read_unstable(owner, x, &read, |_| false));
}

#[test]
fn values_that_vary_around_a_cycle_have_no_type() {
    let scene = Scene::new(
        "var x = 0\nvar y = 0\nkeep { x = 5 }\n\
         class C { fun m() { x = 1; y = 2; x = unknown() } }",
    );
    let (db, owner) = (scene.db(), scene.function());
    let member = scene.bodies()[1];
    let mut captures = scene.untyped();
    captures.load_types(db, &inferred(db, owner));
    let first = captures.value_types();
    assert_eq!(first.len(), 3);

    // The type of `x = 1` alternates between Int and Long, and nothing else
    // varies.
    let mut second = first.clone();
    let varying = second
        .iter_mut()
        .find(|(body, ..)| *body == member)
        .expect("the write of x");
    varying.2 = Type::new_primitive(db, PrimitiveType::Long);
    let varying = (varying.0, varying.1);
    captures.invalidate_cyclic_members(&[first.clone(), second]);
    let mut settled = first.to_vec();
    settled.retain(|&(body, expr, _)| (body, expr) != varying);
    assert_eq!(*captures.value_types(), *settled);

    // A state without a value for a member varies from one with it, but the
    // declaring body settles its own values.
    captures.invalidate_cyclic_members(&[Box::new([])]);
    settled.retain(|&(body, ..)| body == owner);
    assert_eq!(*captures.value_types(), *settled);

    // No state is no cycle.
    captures.invalidate_cyclic_members(&[]);
    assert_eq!(*captures.value_types(), *settled);
}

#[test]
fn a_completed_body_shares_one_relation_with_its_members() {
    let scene = Scene::new(SCENE);
    let (db, owner) = (scene.db(), scene.function());
    let relation = completed_capture_relation(db, owner);
    let mut expected = scene.untyped();
    expected.load_snapshot(db, &inferred(db, owner));
    assert_eq!(*relation, expected);
    assert!(Arc::ptr_eq(
        &relation,
        &completed_capture_relation(db, owner)
    ));
}

/// The inference of a body that reads its own completed relation.
fn inferred_in_a_cycle<'db>(db: &'db dyn Db, body: FunctionLoc<'db>) -> InferenceResult<'db> {
    let relation = completed_capture_relation(db, body);
    assert!(
        *relation == CapturedLocals::default() || !relation.is_empty(),
        "a cycle starts from the relation without writes"
    );
    inferred(db, body)
}

#[test]
fn a_relation_that_depends_on_itself_settles() {
    let expected = {
        let scene = Scene::new(SCENE);
        completed_capture_relation(scene.db(), scene.function())
            .value_types()
            .len()
    };
    let scene = Scene::new(SCENE);
    infer_bodies_with(inferred_in_a_cycle);
    let relation = completed_capture_relation(scene.db(), scene.function());
    assert_eq!(relation.value_types().len(), expected);
}
