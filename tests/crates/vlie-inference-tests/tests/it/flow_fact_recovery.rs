// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_mocks::TestDb;
use vlie_type_model::PrimitiveType;

use std::sync::Arc;
use vlie_inference_flow_facts::{FlowFacts, NarrowTarget, Narrowing, VariableImplications};
use vlie_type_model::Type;

#[test]
fn clear_target_merges_colliding_remapped_narrowings_and_implications() {
    let db = TestDb::default();
    let db = db.db();
    let local =
        |index| NarrowTarget::Local(la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(index)));
    let a = local(0);
    let b = local(1);
    let c = local(2);
    let d = local(3);
    let a_p = NarrowTarget::qualified(a.clone(), ["p".into()]);
    let b_p = NarrowTarget::qualified(b.clone(), ["p".into()]);

    let int_ty = Type::new_primitive(db, PrimitiveType::Int);
    let mut facts = FlowFacts::default();
    facts.link(db, &b, &a);
    Arc::make_mut(&mut facts.narrowings)
        .insert(a_p.clone(), smallvec::smallvec![Narrowing::NotNull]);
    Arc::make_mut(&mut facts.narrowings)
        .insert(b_p.clone(), smallvec::smallvec![Narrowing::IsType(int_ty)]);
    facts.seed_raw_implications(
        a_p,
        VariableImplications {
            on_not_null: vec![(c.clone(), Narrowing::NotNull)],
            ..VariableImplications::default()
        },
    );
    facts.seed_raw_implications(
        b_p.clone(),
        VariableImplications {
            on_not_null: vec![(d.clone(), Narrowing::NotNull)],
            ..VariableImplications::default()
        },
    );

    facts.clear_target(&a);

    let merged_narrowings = facts
        .narrowings
        .get(&b_p)
        .expect("remapped narrowings preserved");
    assert!(merged_narrowings.contains(&Narrowing::NotNull));
    assert!(merged_narrowings.contains(&Narrowing::IsType(int_ty)));

    let merged_implications = facts
        .implications()
        .get(&b_p)
        .expect("remapped implications preserved");
    assert!(
        merged_implications
            .on_not_null
            .contains(&(c, Narrowing::NotNull))
    );
    assert!(
        merged_implications
            .on_not_null
            .contains(&(d, Narrowing::NotNull))
    );
}

#[test]
fn clear_dependent_targets_preserves_aliased_target_narrowings() {
    let db = TestDb::default();
    let db = db.db();
    let local =
        |index| NarrowTarget::Local(la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(index)));
    let p = local(0);
    let x = local(1);
    let q = local(2);
    let p_item = NarrowTarget::qualified(p.clone(), ["item".into()]);
    let x_item = NarrowTarget::qualified(x.clone(), ["item".into()]);

    let mut facts = FlowFacts::default();
    facts.link(db, &x, &p);
    facts.push_fact(&x, Narrowing::NotNull);
    facts.push_fact(&x_item, Narrowing::NotNull);
    facts.seed_raw_implications(
        p.clone(),
        VariableImplications {
            on_not_null: vec![(q.clone(), Narrowing::NotNull)],
            ..VariableImplications::default()
        },
    );

    facts.clear_dependent_targets(&x);

    assert!(!facts.aliases().is_alias(&x));
    assert!(
        facts
            .narrowings
            .get(&x)
            .is_some_and(|ns| ns.contains(&Narrowing::NotNull)),
        "detached alias `x` must retain its own NotNull narrowing"
    );
    assert!(
        !facts.narrowings.contains_key(&x_item),
        "dependent property narrowing `x.item` must be cleared"
    );
    assert!(
        facts
            .narrowings
            .get(&p)
            .is_some_and(|ns| ns.contains(&Narrowing::NotNull)),
        "representative `p` must keep its own NotNull narrowing"
    );
    assert!(
        facts
            .narrowings
            .get(&p_item)
            .is_some_and(|ns| ns.contains(&Narrowing::NotNull)),
        "representative `p.item` must remain intact"
    );
    assert!(
        facts
            .implications()
            .get(&p)
            .is_some_and(|imp| imp.on_not_null.contains(&(q, Narrowing::NotNull))),
        "representative `p` must retain its implications"
    );
    assert!(
        !facts.implications().contains_key(&x),
        "reassigned alias `x` must not retain value-derived implications"
    );
}
