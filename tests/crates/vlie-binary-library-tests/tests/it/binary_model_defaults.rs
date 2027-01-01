// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_binary_declarations::{ClassKind, MemberNullability, Nullability, Visibility};

#[test]
fn nullability_defaults() {
    assert_eq!(Nullability::default(), Nullability::Unknown);
    assert_eq!(MemberNullability::default(), MemberNullability::Unknown);
}

#[test]
fn class_kind_default() {
    assert_eq!(ClassKind::default(), ClassKind::Class);
}

#[test]
fn visibility_order() {
    assert!(Visibility::Public < Visibility::Protected);
    assert!(Visibility::Protected < Visibility::Package);
    assert!(Visibility::Package < Visibility::Private);
}
