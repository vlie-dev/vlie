// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use la_arena::{Idx, RawIdx};
use smol_str::SmolStr;
use vlie_core::FileId;
use vlie_declaration_types::ItemLoc;
use vlie_salsa::VlieDatabase;

use vlie_hir_model::{
    FunctionLoc, NarrowRoot, NarrowTarget, ParameterlessLambda, PropertyReceiver,
};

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
fn the_root_of_a_place_is_the_place_without_its_property_chain() {
    let db = VlieDatabase::new();
    let owner = FunctionLoc::of_member(&db, FileId::new(1), ItemLoc::top_level(0), 0);
    let receiver = PropertyReceiver::Extension(owner);
    let binding = Idx::from_raw(RawIdx::from_u32(0));
    for root in [
        NarrowRoot::Local(binding),
        NarrowRoot::Captured { owner, binding },
        NarrowRoot::ImplicitIt(ParameterlessLambda::Enclosing),
        NarrowRoot::Property {
            receiver,
            name: SmolStr::new_inline("a"),
        },
        NarrowRoot::Receiver(receiver),
    ] {
        let place = NarrowTarget::from_root(root.clone());
        assert!(place.root() == root, "{place:?}");
    }
    let chain = NarrowTarget::qualified(
        NarrowTarget::Local(binding),
        [SmolStr::new_inline("a"), SmolStr::new_inline("b")],
    );
    assert!(chain.root() == NarrowRoot::Local(binding), "{chain:?}");
}
