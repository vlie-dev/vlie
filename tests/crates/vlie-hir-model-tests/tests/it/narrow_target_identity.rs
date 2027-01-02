// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use la_arena::{Idx, RawIdx};
use smol_str::SmolStr;
use vlie_core::FileId;
use vlie_declaration_types::ItemLoc;
use vlie_salsa::VlieDatabase;

use vlie_hir_model::{FunctionLoc, NarrowRoot, NarrowTarget, PropertyReceiver};

#[test]
fn narrowing_qualified_and_map_root_canonicalize_consistently() {
    let db = VlieDatabase::new();
    let func = FunctionLoc::of_member(&db, FileId::new(1), ItemLoc::top_level(0), 0);
    let recv = PropertyReceiver::Extension(func);
    let b0 = Idx::from_raw(RawIdx::from_u32(0));
    let b1 = Idx::from_raw(RawIdx::from_u32(1));

    let via_qualified = NarrowTarget::qualified(
        NarrowTarget::Receiver(recv),
        [SmolStr::new_inline("a"), SmolStr::new_inline("b")],
    );
    let via_map_root = NarrowTarget::qualified(
        NarrowTarget::Local(b0),
        [SmolStr::new_inline("a"), SmolStr::new_inline("b")],
    )
    .map_root(|_| Some(NarrowRoot::Receiver(recv)))
    .expect("mapped root");
    assert_eq!(via_qualified, via_map_root);
    assert_eq!(
        via_qualified,
        NarrowTarget::Qualified {
            root: Box::new(NarrowRoot::Property {
                receiver: recv,
                name: SmolStr::new_inline("a"),
            }),
            segments: Box::new([SmolStr::new_inline("b")]),
        }
    );

    assert_eq!(
        NarrowTarget::Local(b0).map_root(|_| Some(NarrowRoot::Local(b1))),
        Some(NarrowTarget::Local(b1))
    );
    assert_eq!(NarrowTarget::Local(b0).map_root(|_| None), None);
    assert_eq!(
        NarrowTarget::qualified(NarrowTarget::Local(b0), std::iter::empty()),
        NarrowTarget::Local(b0)
    );
}

#[test]
fn narrowing_prefix_replacement_preserves_only_the_remaining_segments() {
    let db = VlieDatabase::new();
    let func = FunctionLoc::of_member(&db, FileId::new(1), ItemLoc::top_level(0), 0);
    let receiver = NarrowTarget::Receiver(PropertyReceiver::Extension(func));
    let local = NarrowTarget::Local(Idx::from_raw(RawIdx::from_u32(0)));
    let a = NarrowTarget::qualified(receiver.clone(), [SmolStr::new("a")]);
    let ab = NarrowTarget::qualified(a.clone(), [SmolStr::new("b")]);
    assert!(ab.is_within(&receiver));
    assert!(ab.is_within(&a));
    assert!(ab.is_within(&ab));
    assert!(!a.is_within(&ab));
    assert!(!ab.is_within(&local));
    assert_eq!(ab.path_len(), 2);
    assert_eq!(a.path_len(), 1);
    assert_eq!(receiver.path_len(), 0);
    assert_eq!(ab.segments(), &[SmolStr::new("b")]);
    let local_ab = NarrowTarget::qualified(local.clone(), [SmolStr::new("a"), SmolStr::new("b")]);
    assert_eq!(
        ab.replace_prefix(&receiver, local.clone()),
        Some(local_ab.clone())
    );
    assert_eq!(
        ab.replace_prefix(&a, local.clone()),
        Some(NarrowTarget::qualified(local.clone(), [SmolStr::new("b")]))
    );
    assert_eq!(ab.replace_prefix(&ab, local.clone()), Some(local.clone()));
    assert_eq!(ab.replace_prefix(&local, receiver), None);
    assert_eq!(ab.root_local(), None);
    assert_eq!(local_ab.root_local(), local.root_local());
}

#[test]
fn root_identity_distinguishes_captured_places_receivers_and_implicit_parameters() {
    use vlie_hir_model::ParameterlessLambda;
    let db = VlieDatabase::new();
    let a = FunctionLoc::script(&db, FileId::new(1));
    let b = FunctionLoc::script(&db, FileId::new(2));
    let index = Idx::from_raw(RawIdx::from_u32(0));
    let captured_a = NarrowTarget::Captured {
        owner: a,
        binding: index,
    };
    let captured_b = NarrowTarget::Captured {
        owner: b,
        binding: index,
    };
    let recv_a = NarrowTarget::Receiver(PropertyReceiver::Extension(a));
    let recv_b = NarrowTarget::Receiver(PropertyReceiver::Extension(b));
    let it_a =
        NarrowTarget::ImplicitIt(ParameterlessLambda::Own(Idx::from_raw(RawIdx::from_u32(0))));
    let it_b = NarrowTarget::ImplicitIt(ParameterlessLambda::Enclosing);
    for (first, second) in [(captured_a, captured_b), (recv_a, recv_b), (it_a, it_b)] {
        assert!(first.is_within(&first));
        assert!(!first.is_within(&second));
        assert_eq!(
            NarrowTarget::qualified(first.clone(), std::iter::empty()),
            first
        );
        let property =
            NarrowTarget::qualified(first.clone(), [SmolStr::new("x"), SmolStr::new("y")]);
        assert!(property.is_within(&first));
        assert!(!property.is_within(&second));
        assert_eq!(property.path_len(), 2);
        assert_eq!(property.root_local(), None);
        assert_eq!(
            property.replace_prefix(&first, second.clone()),
            Some(NarrowTarget::qualified(second, ["x".into(), "y".into()]))
        );
    }
}

#[test]
fn narrowing_root_mapping_preserves_every_root_variant_and_rejects_missing_maps() {
    use vlie_hir_model::ParameterlessLambda;

    let db = VlieDatabase::new();
    let owner = FunctionLoc::script(&db, FileId::new(1));
    let receiver = PropertyReceiver::Extension(owner);
    let binding = Idx::from_raw(RawIdx::from_u32(0));
    let roots = [
        NarrowRoot::Local(binding),
        NarrowRoot::Captured { owner, binding },
        NarrowRoot::ImplicitIt(ParameterlessLambda::Enclosing),
        NarrowRoot::Property {
            receiver,
            name: "property".into(),
        },
        NarrowRoot::Receiver(receiver),
    ];
    for root in roots {
        let target = NarrowTarget::from_root(root.clone());
        assert_eq!(
            target.map_root(|mapped| {
                assert_eq!(mapped, &root);
                Some(mapped.clone())
            }),
            Some(target.clone())
        );
        assert_eq!(target.map_root(|_| None), None);
        let qualified = NarrowTarget::qualified(target.clone(), ["field".into(), "leaf".into()]);
        assert!(qualified.is_within(&target));
        assert!(!target.is_within(&qualified));
        assert_eq!(
            qualified.map_root(|mapped| Some(mapped.clone())),
            Some(qualified.clone())
        );
        assert_eq!(qualified.map_root(|_| None), None);
    }
}
