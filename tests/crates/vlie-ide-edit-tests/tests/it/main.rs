// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public unit tests for refactoring transactions, formatting, splicing, on-type indentation, and code-action options.

use vlie_test_support as _;

mod add_override_actions;
mod code_action_api_contracts;
mod code_action_options;
mod code_action_provider_dispatch;
mod diagnostic_correspondence;
mod diagnostic_correspondence_edges;
mod edit_file_edits;
mod edit_formatting;
mod edit_imports;
mod edit_on_type;
mod edit_placeholders;
mod edit_transactions;
mod expand_static_import;
mod file_edit_work_contract;
mod formatting_and_on_type;
mod import_block_and_expand_edges;
mod imports_and_expand_on_demand;
mod replace_text_actions;
mod splice;
mod splice_and_targets_edges;
mod transaction_admit_and_splice_scenarios;
mod transaction_core_and_validation;
mod transaction_origin_contract;
mod transaction_target_spellings;
