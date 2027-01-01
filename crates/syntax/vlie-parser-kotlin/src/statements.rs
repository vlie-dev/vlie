// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;
pub(super) use vlie_syntax::parser::core::Parser;
pub(super) use vlie_diagnostics::DiagnosticKind;
pub(super) use vlie_syntax_kind::SyntaxKind;

#[path = "statements/00_block_and_dispatch.rs"]
pub(crate) mod s00_block_and_dispatch;
#[path = "statements/01_for_loop.rs"]
mod s01_for_loop;
#[path = "statements/03_destructuring.rs"]
mod s03_destructuring;

pub(crate) use s00_block_and_dispatch::*;
pub(crate) use s01_for_loop::*;
pub(crate) use s03_destructuring::*;
