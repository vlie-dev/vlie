// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Test infrastructure for HIR lowering tests.
//!
//! Provides helpers for creating test databases with source files,
//! running body lowering, and formatting results for snapshot comparison.

mod case;
mod debug;

pub use case::*;
pub use debug::*;
