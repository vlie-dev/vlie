// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated Java HIR diagnostic and algorithm tests.

use vlie_test_support as _;

mod checks;
mod constant_pool_string_limits;
mod construction_checks;
mod declaration_checks;
mod divzero;
mod hash_fold_ranges;
mod java_hir_registry;
mod jdk_method_identity;
mod library_calls;
mod pattern_redeclaration;
mod preview_use;
mod switch_selector_recovery;
mod synthetic_names;
mod this_escape;
mod this_escape_init;
mod this_escape_invoke;
mod version_gates;
