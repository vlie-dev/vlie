// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Name resolution, completion, constants, source indexing, and
//! statement flow contract tests.
//!
//! The name resolution integration tests, built as one test binary so a change
//! relinks one executable instead of one per file. `scope_lookup` stays its own
//! binary, because it reads process-wide work counters.

use vlie_declarations_kotlin as _;
use vlie_extension_declarations as _;
use vlie_test_support as _;

mod body_hierarchy;
mod classpath_supertypes;
mod common;
mod constant_intrinsics;
mod declaration_erasure_and_scope;
mod hierarchy;
mod hypothetical_imports;
mod implicit_supertypes;
mod import_map_api;
mod internal_names;
mod java_constant_evaluation;
mod java_constant_on_demand;
mod java_import_classification;
mod java_statement_completion;
mod kotlin_constant_concat_cost;
mod kotlin_constant_evaluation;
mod kotlin_import_recovery;
mod member_closure_erasure;
mod name_lookup;
mod override_visibility;
mod patched_classes;
mod permitted_subtypes;
mod receiver_resolution;
mod resolution_conventions;
mod resolution_types;
mod scope_resolution;
mod source_callables;
mod source_declaration_tokens;
mod source_path_lookup;
mod source_subtype_edges;
mod source_unresolved_type;
mod source_word_filter;
mod statement_work;
mod supertypes;
mod type_aliases;
mod type_aliases_bounds;
mod type_aliases_coverage;
mod value_class_abi;
