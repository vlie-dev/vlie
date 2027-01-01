// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The editor service integration tests, built as one test binary so a change
//! relinks one executable instead of one per file. `scale` stays its own binary,
//! because it measures with the server's global allocator.

use vlie_test_support as _;

mod change_signature_refusal;
mod dataframe;
mod editor_legend;
mod inlay_hints;
mod invisible_reference;
mod kotlin_declaration_hints;
mod kotlin_property_types;
mod mapped_member_completion;
mod overload_navigation;
mod rename_file_moves;
mod rename_java_names;
mod rename_kotlin_spelling;
mod rename_member_identity;
mod rename_package_names;
mod rename_public;
mod semantic_token_modifiers;
mod semantic_tokens;
mod signature_help;
mod splice;
mod sweep;
mod target;
mod usage_freshness;

mod change_signature_public;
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
mod edit_file_edits;
mod edit_formatting;
mod edit_import_comments;
mod edit_imports;
mod edit_on_type;
mod edit_placeholders;
mod edit_transactions;
mod edit_types;
mod parameter_docs;
mod parameter_edits;
mod code_action_batch;
mod code_action_imports;
mod code_action_layout;
mod code_action_options;
mod diagnostic_code_actions_public;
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
mod extract_local;
mod multiplatform_contract;
mod semantic_availability;
mod semantic_tokens_contract;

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
mod view_library_copies;
mod view_library_documents;
mod view_library_sources;
mod workspace_symbols;
mod code_action_fixpoint;
mod code_action_batch_imports;
mod diagnostic_correspondence;
mod code_action_harness;
mod code_action_registry_contracts;
mod declaration_hash_contract;
mod dependency_condensation;
mod portable_compilation_contract;
mod diagnostic_cache_source_path;
mod search_scope_directories;
mod document_link_address_boundaries;
mod selection_trailing_trivia;
mod inlay_implicit_lambda_braces;
mod transaction_target_spellings;
