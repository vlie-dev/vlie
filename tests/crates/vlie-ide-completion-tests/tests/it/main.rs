// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public unit tests for code completion, override insertion, postfix templates, and inline suggestions.

use vlie_test_support as _;

mod completion_callables;
mod completion_callables_and_extensions;
mod completion_context_positions;
mod completion_cursor;
mod completion_cursor_and_tokens;
mod completion_cursor_parse_contract;
mod completion_cursor_recovery_matrix;
mod completion_cursor_token_contract;
mod completion_doc_tags_and_literals;
mod completion_engine_contract;
mod completion_expected;
mod completion_expected_and_implicit;
mod completion_generic_substitution_and_inference;
mod completion_imports_and_items;
mod completion_imports_and_visibility;
mod completion_inference_work_contract;
mod completion_library_and_ranking;
mod completion_library_names_contract;
mod completion_library_ranking_contract;
mod completion_member_access_edge_cases;
mod completion_member_signatures;
mod completion_members;
mod completion_members_and_signatures;
mod completion_named_args_and_names;
mod completion_overrides;
mod completion_overrides_and_editions;
mod completion_overrides_full;
mod completion_postfix;
mod completion_postfix_and_receiver;
mod completion_postfix_and_templates_matrix;
mod completion_postfix_libraries;
mod completion_public;
mod completion_ranking_and_locality_matrix;
mod completion_request_engine;
mod completion_scoping_and_shadowing;
mod completion_syntax_and_top_level;
mod completion_top_level;
mod completion_types;
mod completion_types_and_unlowered;
mod completion_unclosed;
mod completion_unlowered_contract;
mod completion_unlowered_edge_cases;
mod mapped_member_completion;
mod member_stub_shadowing_tests;
mod member_stub_tests;
