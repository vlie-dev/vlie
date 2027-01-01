// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;
use vlie_type_model::Nullability;

use Nullability::*;

#[test]
fn not_null_is_subtype_of_everything() {
    assert!(NotNull.is_subtype_of(NotNull));
    assert!(NotNull.is_subtype_of(Nullable));
    assert!(NotNull.is_subtype_of(Unknown));
}

#[test]
fn nullable_is_subtype_only_of_non_not_null_targets() {
    assert!(!Nullable.is_subtype_of(NotNull));
    assert!(Nullable.is_subtype_of(Nullable));
    assert!(Nullable.is_subtype_of(Unknown));
}

#[test]
fn unknown_is_subtype_only_of_non_not_null_targets() {
    assert!(!Unknown.is_subtype_of(NotNull));
    assert!(Unknown.is_subtype_of(Nullable));
    assert!(Unknown.is_subtype_of(Unknown));
}
