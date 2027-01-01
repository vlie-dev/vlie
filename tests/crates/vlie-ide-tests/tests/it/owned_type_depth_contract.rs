// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_extension_abi as api;
use vlie_ide_declaration_rendering::api_types::{MAX_DEPTH, type_text};

#[test]
fn a_type_nested_without_end_is_cut() {
    let mut ty = api::Type::Primitive("int".into());
    for _ in 0..1_000 {
        ty = api::Type::Array {
            element: Box::new(ty),
            nullable: api::Nullness::Unknown,
        };
    }
    let text = type_text(&ty, false);
    assert!(text.starts_with("<unknown>[]"), "{text}");
    assert_eq!(text.matches("[]").count(), MAX_DEPTH as usize);
}
