// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Post-walk diagnostic passes: checked exceptions, lints, deprecation,
//! switch labels, DSL scopes, final fields, and guards.

#[cfg(test)]
use vlie_test_support as _;

/// Checked-exception flow analysis (`J23001` / `J23003`).
pub mod checked;
/// Deprecated member and type usage diagnostics (`J30001` / `J30002`).
pub mod deprecation;
/// Kotlin `@DslMarker` scope restriction checks (`K06004`).
pub mod dsl_scope;
/// Java `final` field assignment checks (`J21006`).
pub mod final_fields;
/// Java switch guard assignment checks (`J21008`).
pub mod guard_assign;
/// Value-based class identity checks (`J32006`).
pub mod identity;
/// Recording of expressions that read omitted Kotlin return types.
pub mod implicit_calls;
/// Type-name-as-value misuse checks (`J08006`).
pub mod kind_check;
/// Off-by-default inference lint warnings (`J07007`, `J08012`, `J29002`).
pub mod lint;
/// Serializable lambda and class access checks (`J31015`, `J31016`).
pub mod serial_access;
/// Java switch label validation (`J22004`, `J22006`..`J22008`).
pub mod switch_labels;

pub use checked::{argument_exceptions, check_exceptions};
pub use deprecation::check_deprecated_uses;
pub use dsl_scope::check_dsl_scopes;
pub use final_fields::check_final_field_assignments;
pub use guard_assign::check_guard_assignments;
pub use identity::check_requires_identity;
pub use implicit_calls::{block_value, record_implicit_return_calls};
pub use kind_check::{check_unexpected_type, is_type_as_value};
pub use lint::{check_lints, is_unchecked_conversion};
pub use serial_access::check_serializable_access;
pub use switch_labels::check_switch_labels;
