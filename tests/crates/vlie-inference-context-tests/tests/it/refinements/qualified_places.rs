// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A write of a place ends the facts of every place read through it.

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::NarrowRoot;
use vlie_inference_flow_facts::{InferenceFlow, NarrowTarget, Narrowing};

use super::{Scene, local_named};

/// The property chain `names` of `base`.
fn chain<'db>(base: &NarrowTarget<'db>, names: &[&str]) -> NarrowTarget<'db> {
    NarrowTarget::qualified(base.clone(), names.iter().map(SmolStr::new))
}

#[test]
fn a_place_is_within_each_prefix_of_its_chain() {
    let scene = Scene::new("var a = 0\nvar b = 0");
    let place = |name| NarrowTarget::Local(local_named(scene.db(), scene.function(), name).1);
    let (a, b) = (place("a"), place("b"));
    let inner = chain(&a, &["inner"]);
    let text = chain(&inner, &["text"]);
    assert_eq!(text, chain(&a, &["inner", "text"]));
    for (name, place, around, expected) in [
        ("the root", &text, &a, true),
        ("a prefix", &text, &inner, true),
        ("itself", &text, &text, true),
        ("a longer chain", &inner, &text, false),
        ("another property", &chain(&a, &["other"]), &inner, false),
        ("another root", &chain(&b, &["inner"]), &a, false),
    ] {
        assert_eq!(place.is_within(around), expected, "{name}");
    }
}

/// Whether `flow` holds a fact about each of `places`.
fn known<'db>(flow: &InferenceFlow<'db>, places: &[NarrowTarget<'db>; 4]) -> [bool; 4] {
    places.each_ref().map(|place| flow.has_narrowing(place))
}

#[test]
fn clearing_a_place_clears_the_chains_that_start_with_it() {
    let scene = Scene::new("var a = 0\nvar b = 0");
    let place = |name| NarrowTarget::Local(local_named(scene.db(), scene.function(), name).1);
    let (a, b) = (place("a"), place("b"));
    let places = [
        chain(&a, &["inner"]),
        chain(&a, &["inner", "text"]),
        chain(&a, &["other"]),
        chain(&b, &["inner"]),
    ];
    let mut flow = InferenceFlow::with_skeleton(scene.db(), ClassViewKey::POOL, Arc::default());
    for place in &places {
        flow.narrow_target(place, Narrowing::NotNull);
    }
    assert_eq!(known(&flow, &places), [true; 4]);
    flow.clear_target(&places[0]);
    assert_eq!(known(&flow, &places), [false, false, true, true]);
    flow.clear_target(&a);
    assert_eq!(known(&flow, &places), [false, false, false, true]);
}

#[test]
fn a_chain_keeps_its_properties_under_another_root() {
    let scene = Scene::new("var a = 0\nvar b = 0");
    let binding = |name| local_named(scene.db(), scene.function(), name).1;
    let (a, b) = (binding("a"), binding("b"));
    let text = chain(&NarrowTarget::Local(a), &["inner", "text"]);
    let moved = text
        .map_root(|root| match root {
            NarrowRoot::Local(local) if *local == a => Some(NarrowRoot::Local(b)),
            _ => None,
        })
        .expect("the root is a");
    assert_eq!(moved, chain(&NarrowTarget::Local(b), &["inner", "text"]));
    assert_eq!(moved.root_local(), Some(b));
    assert_eq!(text.map_root(|_| None), None);
}

#[test]
fn a_long_chain_needs_no_stack() {
    let scene = Scene::new("var a = 0");
    let root = NarrowTarget::Local(local_named(scene.db(), scene.function(), "a").1);
    let long = NarrowTarget::qualified(root.clone(), (0..10_000).map(|_| SmolStr::new_static("p")));
    assert_eq!(long.segments().len(), 10_000);
    assert_eq!(long, long.clone());
    assert!(long.is_within(&root));
}
