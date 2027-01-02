// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests of the public HIR model and shared lowering context.

use vlie_test_support as _;

mod arena_edge_cases;
mod body_model_validation;
mod literal_lowering_values;
mod lowering;
mod model;
mod model_api;
mod narrow_target_identity;
mod scope_index_algorithm;
mod scope_tree_algorithm;
mod sites;
mod walk;

mod source_ranges;
