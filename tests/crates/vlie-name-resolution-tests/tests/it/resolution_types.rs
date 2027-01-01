// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_name_resolution::{ImportTarget, Namespace};

#[test]
fn namespace_eq() {
    assert_eq!(Namespace::Type, Namespace::Type);
    assert_ne!(Namespace::Type, Namespace::Value);
}

#[test]
fn import_target_debug_unresolved() {
    let t: ImportTarget<'_> = ImportTarget::Unresolved;
    assert!(format!("{t:?}").contains("Unresolved"));
}
