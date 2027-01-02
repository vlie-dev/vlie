// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! LSP transport, middleware, capability, and conversion contract tests.

use vlie_test_support as _;

mod bridge;
mod cancellation;
mod capabilities;
mod capabilities_items;
mod capabilities_negotiated;
mod concurrency;
mod convert;
mod diagnostics;
mod diagnostics_message;
mod document_edits;
mod file_ops_guard;
mod library_uris;
mod lifecycle;
mod log;
mod logging;
mod logging_scope;
mod partial;
mod peer;
mod position;
mod protocol;
mod protocol_initialization;
mod recency;
mod registration;
mod registration_features;
mod router;
mod router_uinteger;
mod semantic_cache;
mod server_error;
mod settings;
mod text;
mod text_source;
mod transport;
mod transport_inlet;
mod transport_link;
mod uri;
mod uri_mapper;
mod window_log;
