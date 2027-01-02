// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The editor service integration tests, built as one test binary so a change
//! relinks one executable instead of one per file. `scale` stays its own binary,
//! because it measures with the server's global allocator.

use vlie_test_support as _;

mod dataframe;
mod editor_legend;
mod inlay_hints;
mod invisible_reference;
mod kotlin_declaration_hints;
mod kotlin_property_types;
mod mapped_member_completion;
mod overload_navigation;
mod semantic_token_modifiers;
mod semantic_tokens;
mod signature_help;
mod splice;
mod sweep;
mod target;
mod usage_freshness;

mod code_action_batch;
mod code_action_imports;
mod code_action_layout;
mod code_action_options;
mod completion_callables;
mod completion_cursor;
mod completion_expected;
mod completion_member_signatures;
mod completion_members;
mod completion_overrides;
mod completion_postfix;
mod completion_postfix_libraries;
mod completion_public;
mod completion_top_level;
mod completion_types;
mod completion_unclosed;
mod diagnostic_code_actions_public;
mod edit_file_edits;
mod edit_formatting;
mod edit_import_comments;
mod edit_imports;
mod edit_on_type;
mod edit_placeholders;
mod edit_transactions;
mod edit_types;
mod view_colors;
mod view_document_links;
mod view_documentation;
mod view_hover;
mod view_inline_values;
mod view_lenses;
mod view_library_signature_docs;
mod view_signature;
mod view_signature_arguments;
mod view_signature_calls;

mod diagnostic_cache_contract;
mod diagnostics_contract;
mod multiplatform_contract;
mod semantic_availability;
mod semantic_tokens_contract;

mod code_action_batch_imports;
mod code_action_fixpoint;
mod code_action_harness;
mod code_action_registry_contracts;
mod completion_cursor_parse_contract;
mod completion_cursor_token_contract;
mod completion_engine_contract;
mod completion_inference_work_contract;
mod completion_library_names_contract;
mod completion_library_ranking_contract;
mod completion_unlowered_contract;
mod core_api_type_rendering;
mod core_api_types;
mod core_callables;
mod core_cursor_owners;
mod core_declaration_hashes;
mod core_declaration_parts;
mod core_dependents;
mod core_each_declaration;
mod core_folding;
mod core_implementation_parameters;
mod core_implementation_signatures;
mod core_labels;
mod core_moniker;
mod core_moniker_compiled;
mod core_selection;
mod core_structure;
mod core_symbol_ids;
mod core_type_text;
mod declaration_hash_contract;
mod dependency_condensation;
mod diagnostic_cache_source_path;
mod diagnostic_correspondence;
mod document_link_address_boundaries;
mod documentation_markup_work_contract;
mod file_edit_work_contract;
mod inlay_implicit_lambda_braces;
mod library_class_render_contract;
mod library_facade_contract;
mod library_rendering_contract;
mod library_symbol_identity_contract;
mod owned_type_depth_contract;
mod portable_compilation_contract;
mod search_scope_directories;
mod selection_trailing_trivia;
mod transaction_origin_contract;
mod transaction_target_spellings;
mod view_library_copies;
mod view_library_documents;
mod view_library_sources;
mod workspace_symbol_index_contract;
mod workspace_symbols;
