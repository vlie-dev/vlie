// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Release packaging, profile-guided optimization, user guide verification,
//! offline build stores, and editor integration tests for Vlie's development
//! automation tasks.

#[cfg(test)]
use vlie_test_support as _;

pub mod editor_test;
pub mod gradle_store;
pub mod guide;
pub mod maven_repository;
pub mod pgo;
pub mod release;
