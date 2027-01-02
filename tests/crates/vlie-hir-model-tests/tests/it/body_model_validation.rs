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

#[test]
fn validator_rejects_all_foreign_body_header_references() {
    use vlie_hir_model::TypeRef;
    let bad = Idx::from_raw(RawIdx::from_u32(91));
    let bad_pat = Idx::from_raw(RawIdx::from_u32(92));
    let bad_binding = Idx::from_raw(RawIdx::from_u32(93));
    let body = Body {
        body_expr: Some(bad),
        params: Box::new([bad_pat]),
        param_defaults: Box::new([(bad_pat, bad)]),
        annotation_values: Box::new([bad]),
        properties: Box::new([bad_binding]),
        constructor_properties: Box::new([bad_binding]),
        lateinit_locals: Box::new([bad_binding]),
        backing_field: Some(bad_binding),
        constructor_delegations: Box::new([(
            bad,
            TypeRef::named(Vec::new(), vlie_item_tree::Name::new("T")),
        )]),
        ..Body::default()
    };
    assert_eq!(
        validate_body(&body),
        [
            format!("body_expr: ExprId {bad:?} out of range (len=0)"),
            format!("params[0]: PatId {bad_pat:?} out of range (len=0)"),
            format!("annotation_values[0]: ExprId {bad:?} out of range (len=0)"),
            format!("param_defaults[0]: PatId {bad_pat:?} out of range (len=0)"),
            format!("param_defaults[0]: ExprId {bad:?} out of range (len=0)"),
            format!("properties[0]: BindingId {bad_binding:?} out of range (len=0)"),
            format!("constructor_properties[0]: BindingId {bad_binding:?} out of range (len=0)"),
            format!("lateinit_locals[0]: BindingId {bad_binding:?} out of range (len=0)"),
            format!("backing_field: BindingId {bad_binding:?} out of range (len=0)"),
            format!("constructor_delegations[0]: ExprId {bad:?} out of range (len=0)"),
        ]
    );
}
