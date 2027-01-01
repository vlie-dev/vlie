// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public flow alias operations.

use vlie_inference_refinements::{aliases::Aliases, NarrowTarget};

#[test]
fn rekey_property_alias_when_receiver_becomes_a_copy() {
    let local =
        |index| NarrowTarget::Local(la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(index)));
    let first = local(0);
    let second = local(1);
    let value = local(2);
    let first_property = NarrowTarget::qualified(first.clone(), ["property".into()]);
    let second_property = NarrowTarget::qualified(second.clone(), ["property".into()]);
    let mut aliases = Aliases::default();
    drop(aliases.link(first_property.clone(), &value));
    drop(aliases.link(first.clone(), &second));
    assert_eq!(aliases.representative(&first_property), value);
    assert_eq!(aliases.representative(&second_property), value);
    let names: Vec<_> = aliases.places_for(&value).collect();
    assert!(names.contains(&first_property));
    assert!(names.contains(&second_property));
    drop(aliases.detach(&second));
    assert_eq!(aliases.representative(&first_property), value);
    assert_ne!(aliases.representative(&second_property), value);
}
