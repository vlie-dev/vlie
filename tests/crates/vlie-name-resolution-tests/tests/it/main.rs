// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Body name lookup, constants, source indexing, and statement flow
//! contract tests.
//!
//! The tests share a binary, with scope lookup in its own target.

use vlie_declarations_kotlin as _;
use vlie_extension_declarations as _;
use vlie_test_support as _;
use vlie_type_relations as _;

#[global_allocator]
static ALLOCATOR: vlie_test_support::allocations::CountingAllocator =
    vlie_test_support::allocations::CountingAllocator;

mod completion_generated;
mod completion_statements;
mod constant_generated;
mod constant_java_expressions;
mod constant_java_fields;
mod constant_java_scopes;
mod constant_kotlin_bodies;
mod constant_kotlin_callable_rivals;
mod constant_kotlin_expressions;
mod constant_kotlin_language_versions;
mod constant_kotlin_libraries;
mod constant_kotlin_resolution;
mod constant_probe;
mod constant_reuse;
mod java_constant_evaluation;
mod java_constant_on_demand;
mod java_statement_completion;
mod kotlin_constant_concat_cost;
mod kotlin_constant_evaluation;
mod lookup_captures;
mod lookup_common;
mod lookup_extensions;
mod lookup_java;
mod lookup_kotlin;
mod lookup_paths;
mod lookup_reuse;
mod name_lookup;
mod scope_resolution;
mod source_callables;
mod source_declaration_tokens;
mod source_path_lookup;
mod source_subtype_edges;
mod source_unresolved_type;
mod source_word_filter;
mod statement_work;
