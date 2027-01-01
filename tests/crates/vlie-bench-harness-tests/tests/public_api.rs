// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public benchmark harness contracts.

use vlie_test_support as _;

#[path = "public_api/comparison_api.rs"]
mod comparison_api;
#[path = "public_api/facts_checks_api.rs"]
mod facts_checks_api;
#[path = "public_api/facts_documents_api.rs"]
mod facts_documents_api;
#[path = "public_api/facts_edits_api.rs"]
mod facts_edits_api;
#[path = "public_api/facts_parse_api.rs"]
mod facts_parse_api;
#[path = "public_api/facts_positions_api.rs"]
mod facts_positions_api;
#[path = "public_api/facts_rename_api.rs"]
mod facts_rename_api;
#[path = "public_api/lsp_client_api.rs"]
mod lsp_client_api;
#[path = "public_api/lsp_in_flight_api.rs"]
mod lsp_in_flight_api;
#[path = "public_api/lsp_process_api.rs"]
mod lsp_process_api;
#[path = "public_api/sampler_api.rs"]
mod sampler_api;
