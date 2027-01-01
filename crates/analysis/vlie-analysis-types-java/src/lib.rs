// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java type-use, conversion, overload, and related type diagnostics.

#[cfg(test)]
use vlie_test_support as _;


pub mod class_file_access;
pub mod compatibility;
pub mod declared_types;
pub mod identity;
pub mod lambda_params;
pub mod overloads;
pub mod raw_types;
pub mod redundant;
pub mod auxiliary;
