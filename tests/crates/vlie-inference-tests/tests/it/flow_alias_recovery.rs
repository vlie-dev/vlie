// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_inference_flow_facts::{NarrowTarget, aliases::Aliases};

#[test]
fn mutual_prefix_links_terminate_cleanly_in_representative_and_places_for() {
    let local =
        |index| NarrowTarget::Local(la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(index)));
    let a = local(0);
    let b = local(1);
    let a_y = NarrowTarget::qualified(a.clone(), ["y".into()]);
    let b_x = NarrowTarget::qualified(b.clone(), ["x".into()]);

    let mut aliases = Aliases::default();
    aliases.seed_raw_link(a.clone(), b_x, 0);
    aliases.seed_raw_link(b.clone(), a_y, 1);

    // Expanding `a -> b.x -> a.y.x -> ...` must hit the cycle/step guard and return cleanly.
    assert_eq!(aliases.representative(&a), a);
    assert_eq!(aliases.representative(&b), b);
    let places: Vec<_> = aliases.places_for(&a).collect();
    assert!(places.contains(&a));
    assert!(places.len() <= 64);

    // Wide prefix chains must also respect the hard cap without combinatorial blowup.
    let mut wide = Aliases::default();
    let root = local(0);
    for i in 1..=20 {
        let alias = local(i);
        let target = NarrowTarget::qualified(root.clone(), ["p".into()]);
        wide.seed_raw_link(alias, target, i as usize);
    }
    wide.seed_raw_link(
        NarrowTarget::qualified(root.clone(), ["q".into()]),
        root.clone(),
        0,
    );

    let expanded: Vec<_> = wide.places_for(&root).collect();
    assert!(expanded.len() <= 64);
}
