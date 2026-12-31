// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the fuzz targets share.

#[cfg(feature = "compiler-targets")]
mod stack;

#[cfg(feature = "compiler-targets")]
pub use stack::on_analysis_stack;
