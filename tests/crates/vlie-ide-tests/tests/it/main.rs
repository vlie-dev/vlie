// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The editor service integration tests, built as one test binary so a change
//! relinks one executable instead of one per file. `scale` stays its own binary,
//! because it measures with the server's global allocator.

use vlie_test_support as _;

mod change_signature_refusal;
mod code_action_harness;
mod dataframe;
mod editor_legend;
mod inlay_hints;
mod invisible_reference;
mod kotlin_declaration_hints;
mod kotlin_property_types;
mod overload_navigation;
mod rename_file_moves;
mod rename_java_names;
mod rename_kotlin_spelling;
mod rename_member_identity;
mod rename_package_names;
mod rename_public;
mod semantic_token_modifiers;
mod semantic_tokens;
mod sweep;
mod target;
mod usage_freshness;

mod change_signature_public;
mod parameter_docs;
mod parameter_edits;
mod view_colors;
mod view_document_links;
mod view_documentation;
mod view_hover;
mod view_inline_values;
mod view_lenses;
mod view_library_signature_docs;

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
mod declaration_hash_contract;
mod dependency_condensation;
mod diagnostic_cache_source_path;
mod document_link_address_boundaries;
mod documentation_markup_work_contract;
mod file_move_physical_contract;
mod file_move_work_contract;
mod inlay_implicit_lambda_braces;
mod library_class_render_contract;
mod library_facade_contract;
mod library_rendering_contract;
mod library_symbol_identity_contract;
mod owned_type_depth_contract;
mod portable_compilation_contract;
mod rename_textual_occurrences_contract;
mod search_scope_directories;
mod selection_trailing_trivia;
mod signature_list_text_contract;
mod view_library_copies;
mod view_library_documents;
mod view_library_sources;
mod workspace_symbol_index_contract;
mod workspace_symbols;
