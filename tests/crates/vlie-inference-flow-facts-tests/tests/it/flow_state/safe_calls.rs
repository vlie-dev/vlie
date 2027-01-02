// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Safe calls: the receiver isn't null while the selector runs, and the
//! result tells afterwards whether it ran.

use vlie_inference_flow_facts::{InferenceFlow, NarrowTarget, Narrowing};
use vlie_salsa::TestDb;
use vlie_type_model::{PrimitiveType, Type};

use super::all_facts;
use crate::support::{expr, flow, local, member};

/// Walk `receiver?.selector` and follow the join with the path without it.
fn safe_call<'db>(
    flow: &mut InferenceFlow<'db>,
    receiver: &NarrowTarget<'db>,
    selector: impl FnOnce(&mut InferenceFlow<'db>),
) {
    flow.defer_continuation();
    flow.narrow_target(receiver, Narrowing::NotNull);
    selector(flow);
    flow.join_safe_call(expr(0));
}

#[test]
fn a_non_null_result_proves_what_held_when_the_selector_ran() {
    let db = TestDb::default();
    let (receiver, argument, before) = (local(0), local(1), local(2));
    let mut flow = flow(db.db());
    flow.narrow_target(&before, Narrowing::NotNull);
    safe_call(&mut flow, &receiver, |selector| {
        assert!(selector.has_narrowing(&receiver));
        selector.narrow_target(&argument, Narrowing::NotNull);
    });
    assert_eq!(
        all_facts(db.db(), &flow),
        [(before, Narrowing::NotNull)],
        "the call may not have run"
    );
    assert_eq!(
        flow.non_null_result(expr(0)),
        [
            (receiver, Narrowing::NotNull),
            (argument, Narrowing::NotNull)
        ]
    );
}

#[test]
fn a_receiver_known_to_be_non_null_proves_nothing_new() {
    let db = TestDb::default();
    let receiver = local(0);
    let int = Type::new_primitive(db.db(), PrimitiveType::Int);
    let mut flow = flow(db.db());
    flow.narrow_target(&receiver, Narrowing::NotNull);
    safe_call(&mut flow, &receiver, |selector| {
        selector.narrow_target(&receiver, Narrowing::IsType(int));
    });
    assert_eq!(
        flow.non_null_result(expr(0)),
        [(receiver, Narrowing::IsType(int))]
    );
}

#[test]
fn an_expression_that_is_no_safe_call_proves_nothing() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    safe_call(&mut flow, &local(0), |_| {});
    assert_eq!(flow.non_null_result(expr(1)), []);
}

/// `a?.b?.c`: the last link runs only where both receivers are non-null, and
/// the exit is reached from either one that is null.
#[test]
fn a_chain_proves_every_receiver_of_its_links() {
    let db = TestDb::default();
    let a = local(0);
    let a_b = member(&a, "b");
    let first_argument = local(1);
    let mut flow = flow(db.db());
    flow.defer_continuation();
    flow.narrow_target(&a, Narrowing::NotNull);
    flow.narrow_target(&first_argument, Narrowing::NotNull);
    flow.skip_safe_call_link();
    assert!(flow.has_narrowing(&a), "the next link runs after the first");
    flow.narrow_target(&a_b, Narrowing::NotNull);
    flow.join_safe_call(expr(0));

    assert_eq!(all_facts(db.db(), &flow), []);
    assert_eq!(
        flow.non_null_result(expr(0)),
        [
            (a, Narrowing::NotNull),
            (first_argument, Narrowing::NotNull),
            (a_b, Narrowing::NotNull),
        ]
    );
}

/// A later link's receiver is null only after the first link ran, so a write
/// of the first link is on one of the paths to the exit.
#[test]
fn a_write_in_one_link_reaches_the_exit() {
    let db = TestDb::default();
    let written = local(1);
    let mut flow = flow(db.db());
    flow.narrow_target(&written, Narrowing::NotNull);
    flow.defer_continuation();
    flow.clear_target(&written);
    flow.skip_safe_call_link();
    flow.narrow_target(&written, Narrowing::NotNull);
    flow.join_safe_call(expr(0));
    assert!(!flow.has_narrowing(&written));
    assert_eq!(
        flow.non_null_result(expr(0)),
        [(written, Narrowing::NotNull)]
    );
}

/// `a?.let { return }` continues only where `a` was null.
#[test]
fn a_selector_that_ends_the_flow_leaves_the_path_without_it() {
    let db = TestDb::default();
    let (receiver, written) = (local(0), local(1));
    let mut flow = flow(db.db());
    flow.narrow_target(&written, Narrowing::NotNull);
    safe_call(&mut flow, &receiver, |selector| {
        selector.clear_target(&written);
        selector.end_normal_flow();
    });
    assert!(flow.has_normal_flow());
    assert_eq!(all_facts(db.db(), &flow), [(written, Narrowing::NotNull)]);
}

/// A copy made in the selector isn't one after the call, so the fact about
/// the shared value is told for each of its names.
#[test]
fn a_result_names_every_copy_the_selector_made() {
    let db = TestDb::default();
    let (source, copy) = (local(0), local(1));
    let mut flow = flow(db.db());
    safe_call(&mut flow, &source, |selector| {
        selector.alias(&copy, &source);
    });
    assert!(!flow.is_alias(&copy));
    assert_eq!(
        flow.non_null_result(expr(0)),
        [(source, Narrowing::NotNull), (copy, Narrowing::NotNull)]
    );
}

#[test]
fn a_result_names_a_value_with_several_copies_once() {
    let db = TestDb::default();
    let (source, copy) = (local(0), local(1));
    let mut flow = flow(db.db());
    flow.alias(&copy, &source);
    safe_call(&mut flow, &copy, |_| {});
    assert_eq!(
        flow.non_null_result(expr(0)),
        [(source, Narrowing::NotNull)]
    );
}

#[test]
fn a_result_does_not_change_with_what_happens_later() {
    let db = TestDb::default();
    let receiver = local(0);
    let mut flow = flow(db.db());
    safe_call(&mut flow, &receiver, |_| {});
    flow.narrow_target(&receiver, Narrowing::NotNull);
    assert_eq!(
        flow.non_null_result(expr(0)),
        [(receiver, Narrowing::NotNull)]
    );
}
