// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;
pub(super) use crate::parser::core::Parser;
pub(super) use crate::parser::marker::CompletedMarker;
pub(super) use vlie_common::SyntaxKind;

#[path = "expressions/01_binding_powers.rs"]
mod s01_binding_powers;
#[path = "expressions/02_public_api.rs"]
mod s02_public_api;
#[path = "expressions/03_prefix_primary_parsing.rs"]
mod s03_prefix_primary_parsing;
#[path = "expressions/04_disambiguation.rs"]
mod s04_disambiguation;
#[path = "expressions/05_expression_parsers.rs"]
mod s05_expression_parsers;

pub(crate) use s01_binding_powers::*;
pub(crate) use s02_public_api::*;
pub(crate) use s03_prefix_primary_parsing::*;
pub(crate) use s04_disambiguation::*;
pub(crate) use s05_expression_parsers::*;
