// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn cyclic_type_parameter_upper_bounds_resolve_to_any() {
    use vlie_binary_declarations::{KotlinClassifier, KotlinType, KotlinTypeParameter};

    let param_ty = |id| KotlinType {
        classifier: KotlinClassifier::TypeParameter {
            id,
            name: SmolStr::new(format!("T{id}")),
        },
        arguments: Vec::new(),
        nullable: false,
        definitely_non_null: false,
        suspend: false,
        flexible_upper_bound: None,
        outer: None,
        abbreviation: None,
        annotations: Vec::new(),
        is_raw: false,
        raw_class_id: None,
    };
    let params = [
        KotlinTypeParameter {
            id: 1,
            name: SmolStr::new("A"),
            variance: vlie_binary_declarations::KotlinVariance::Invariant,
            reified: false,
            upper_bounds: vec![param_ty(2)],
            annotations: Vec::new(),
        },
        KotlinTypeParameter {
            id: 2,
            name: SmolStr::new("B"),
            variance: vlie_binary_declarations::KotlinVariance::Invariant,
            reified: false,
            upper_bounds: vec![param_ty(1)],
            annotations: Vec::new(),
        },
    ];
    assert_eq!(class_of(&param_ty(1), &[&params]), "kotlin.Any");
}
