// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use la_arena::{Idx, RawIdx};
use smol_str::SmolStr;

use vlie_hir_model::{Binding, Body};

use vlie_hir_model::validate_body;

#[test]
fn validate_body_catches_out_of_bounds_constructor_property() {
    let bad = Idx::from_raw(RawIdx::from_u32(7));
    let body: Body<'static> = Body {
        constructor_properties: Box::new([bad]),
        ..Body::default()
    };

    let violations = validate_body(&body);
    assert!(
        violations
            .iter()
            .any(|v| v.contains("constructor_properties[0]")),
        "expected constructor_properties violation, got: {violations:?}"
    );

    // Also check unsorted properties and out-of-bounds property_named safety.
    let mut prop_body: Body<'static> = Body::default();
    let b_second = prop_body.bindings.alloc(Binding {
        name: SmolStr::new_inline("zProp"),
        is_mutable: false,
        annotations: Box::new([]),
    });
    let b_first = prop_body.bindings.alloc(Binding {
        name: SmolStr::new_inline("aProp"),
        is_mutable: false,
        annotations: Box::new([]),
    });
    prop_body.properties = Box::new([b_second, b_first]);
    let prop_violations = validate_body(&prop_body);
    assert!(
        prop_violations
            .iter()
            .any(|v| v.contains("properties[0..=1]")),
        "expected unsorted properties violation, got: {prop_violations:?}"
    );

    let oob_prop_body: Body<'static> = Body {
        properties: Box::new([bad]),
        ..Body::default()
    };
    assert_eq!(oob_prop_body.property_named("anything"), None);
}
