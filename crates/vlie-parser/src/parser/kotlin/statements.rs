// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;
pub(super) use crate::parser::core::Parser;
pub(super) use crate::parser::diagnostic::DiagnosticKind;
pub(super) use crate::parser::marker::CompletedMarker;
pub(super) use vlie_common::SyntaxKind;

#[path = "statements/00_block_and_dispatch.rs"]
mod s00_block_and_dispatch;
#[path = "statements/01_for_loop.rs"]
mod s01_for_loop;
#[path = "statements/02_while_and_do.rs"]
mod s02_while_and_do;
#[path = "statements/03_destructuring.rs"]
mod s03_destructuring;
#[path = "statements/04_control_body.rs"]
mod s04_control_body;

pub(crate) use s00_block_and_dispatch::*;
pub(crate) use s01_for_loop::*;
pub(crate) use s02_while_and_do::*;
pub(crate) use s03_destructuring::*;
pub(crate) use s04_control_body::*;
