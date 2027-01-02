// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The editor service integration tests, built as one test binary so a change
//! relinks one executable instead of one per file. `scale` stays its own binary,
//! because it measures with the server's global allocator.

use vlie_test_support as _;

mod change_signature_refusal;
mod dataframe;
mod editor_legend;
mod invisible_reference;
mod kotlin_property_types;
mod mapped_member_completion;
mod overload_navigation;
mod rename_file_moves;
mod rename_java_names;
mod rename_kotlin_spelling;
mod rename_member_identity;
mod rename_package_names;
mod rename_public;
mod signature_help;
mod splice;
mod sweep;
mod usage_freshness;

mod change_signature_public;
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
mod parameter_docs;
mod parameter_edits;
mod view_document_links;
mod view_library_signature_docs;
mod view_signature;
mod view_signature_arguments;
mod view_signature_calls;

mod extract_local;
mod multiplatform_contract;
mod semantic_availability;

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
mod core_callables;
mod core_moniker_compiled;
mod diagnostic_correspondence;
mod file_edit_work_contract;
mod file_move_physical_contract;
mod file_move_work_contract;
mod library_symbol_identity_contract;
mod rename_textual_occurrences_contract;
mod signature_list_text_contract;
mod transaction_origin_contract;
mod transaction_target_spellings;
mod view_library_copies;
mod view_library_documents;
mod view_library_sources;
