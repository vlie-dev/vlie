// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Pure LSP 3.18 protocol types, custom extensions, transport, middleware,
//! URI/position/edit/diagnostic converters, and stateless caches for Vlie.

#[cfg(test)]
use vlie_test_support as _;

pub mod bridge;
pub mod cancellation;
pub mod capabilities;
pub mod concurrency;
pub mod convert;
pub mod diagnostics;
pub mod document_edits;
pub mod edits;
pub mod file_ops_guard;
pub mod format_configs;
pub mod library_uris;
pub mod lifecycle;
pub mod logging;
pub mod partial;
pub mod permits;
pub mod position;
pub mod protocol;
pub mod recency;
pub mod registration_features;
pub mod resolve;
pub mod router;
pub mod scan_hold;
pub mod semantic_cache;
pub mod settings;
pub mod text;
pub mod text_source;
pub mod transport;
pub mod uri;
pub mod uri_mapper;
pub mod window_log;
pub mod working_set;

/// The text a panic carried, for a log line or an error message.
pub fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
        .or_else(|| {
            payload
                .downcast_ref::<salsa::Cancelled>()
                .map(ToString::to_string)
        })
        .unwrap_or_else(|| "unknown panic".to_owned())
}

/// Why the server stopped other than by `exit`.
#[derive(Debug, thiserror::Error)]
pub enum ServerError {
    /// The transport failed or the client left without `exit`.
    #[error("language server transport: {0}")]
    Transport(#[from] async_lsp::Error),
    /// The client's messages can't be told apart any further.
    #[error("language server transport: {0}")]
    Framing(#[from] transport::FrameError),
    /// The runtime couldn't start, or stdio couldn't be taken.
    #[error("language server runtime: {0}")]
    Io(#[from] std::io::Error),
}
