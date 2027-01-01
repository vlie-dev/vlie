// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;
pub(super) use vlie_syntax::parser::core::Parser;
pub(super) use vlie_syntax::parser::marker::CompletedMarker;
pub(super) use vlie_syntax_kind::SyntaxKind;

#[path = "declarations/01_modifiers_and_annotations.rs"]
mod s01_modifiers_and_annotations;
#[path = "declarations/02_compilation_unit.rs"]
mod s02_compilation_unit;
#[path = "declarations/03_type_declarations.rs"]
mod s03_type_declarations;
#[path = "declarations/04_class_body_and_members.rs"]
mod s04_class_body_and_members;
#[path = "declarations/05_parameter_lists.rs"]
mod s05_parameter_lists;
#[path = "declarations/06_record_components.rs"]
mod s06_record_components;
#[path = "declarations/07_enum_body.rs"]
mod s07_enum_body;
#[path = "declarations/08_helpers.rs"]
mod s08_helpers;

pub(crate) use s01_modifiers_and_annotations::*;
pub(crate) use s02_compilation_unit::*;
pub(crate) use s03_type_declarations::*;
pub(crate) use s04_class_body_and_members::*;
pub(crate) use s05_parameter_lists::*;
pub(crate) use s06_record_components::*;
pub(crate) use s07_enum_body::*;
pub(crate) use s08_helpers::*;
