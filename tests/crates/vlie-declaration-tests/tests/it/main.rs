// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The declaration index integration tests, built as one test binary so a
//! change relinks one executable instead of one per file.

use vlie_test_support as _;
use vlie_extension_declarations as _;
use vlie_declarations_kotlin as _;

mod view_queries;
mod warm_top_levels;
mod warm_types;

mod kotlin_type_projection;
mod mapped_types;
mod kotlin_contracts;
mod item_tree_api;
mod kotlin_expanded_type;
mod kotlin_type_aliases;

mod declaration_visibility;

mod workspace_type_index;

mod declaration_queries;
mod source_nullability;
mod kotlin_internal_annotations;
mod canonical_views;
mod actual_views;

mod declaration_provider;
mod kotlin_api_availability;
mod kotlin_builtins;
