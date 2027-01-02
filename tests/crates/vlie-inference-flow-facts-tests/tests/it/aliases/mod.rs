// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which places hold one value: copies, writes, closures, and joins.
//!
//! A test writes the history of a flow as text. The variables are `a` to
//! `z`, and a path reads properties: `b=a.x` assigns a copy, `!a` writes a
//! new value, and `~b` is a write that a closure may make at any time.

mod copies;
mod histories;
mod joins;
mod names;
mod writes;

use vlie_inference_flow_facts::{InferenceFlow, NarrowTarget};

use crate::support::{local, member};

/// The place that `text` reads, as `a.x.y`.
fn place<'db>(text: &str) -> NarrowTarget<'db> {
    let mut parts = text.split('.');
    let variable = parts.next().unwrap().as_bytes()[0];
    parts.fold(local(u32::from(variable - b'a')), |place, name| {
        member(&place, name)
    })
}

/// The text that [`place`] reads `target` from.
fn text(target: &NarrowTarget<'_>) -> String {
    let variable = target.root_local().expect("a place of a local variable");
    let index = u8::try_from(variable.into_raw().into_u32()).unwrap();
    let mut text = char::from(b'a' + index).to_string();
    for name in target.segments() {
        text.push('.');
        text.push_str(name);
    }
    text
}

/// Give `target` the value of `source`, as an assignment does.
fn assign<'db>(
    flow: &mut InferenceFlow<'db>,
    target: &NarrowTarget<'db>,
    source: &NarrowTarget<'db>,
) {
    flow.clear_target(target);
    flow.alias(target, source);
}

/// Run a history of steps separated by spaces.
fn run(flow: &mut InferenceFlow<'_>, history: &str) {
    for step in history.split_whitespace() {
        if let Some(written) = step.strip_prefix('!') {
            flow.clear_target(&place(written));
        } else if let Some(written) = step.strip_prefix('~') {
            flow.clear_dependent_targets(&place(written));
        } else {
            let (target, source) = step.split_once('=').expect("an assignment");
            assign(flow, &place(target), &place(source));
        }
    }
}

/// Each copy with its representative, as `b=a`, in creation order.
fn relation(flow: &InferenceFlow<'_>) -> String {
    let copies: Vec<_> = flow
        .value_aliases()
        .iter()
        .map(|(copy, representative)| format!("{}={}", text(copy), text(representative)))
        .collect();
    copies.join(" ")
}

/// Run `left` and `right` from the current point and join them.
fn branch(flow: &mut InferenceFlow<'_>, left: &str, right: &str) {
    flow.defer_continuation();
    run(flow, left);
    let left = flow.freeze_point();
    flow.follow_continuation();
    run(flow, right);
    let right = flow.freeze_point();
    let joined = flow.join_nodes(left, right);
    flow.follow_point(joined);
}
