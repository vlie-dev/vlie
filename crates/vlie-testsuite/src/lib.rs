// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Theme-organized gold test suite for the Vlie platform.
//!
//! This crate is test-only (`publish = false`). Its discovery runner drives the
//! full pipeline (`vlie_analysis::all_diagnostics`) per fixture over two gold
//! trees at the workspace root — `tests/diagnostics/<lang>/<MM-slug>/` (grouped
//! by diagnostic theme) and `tests/pipeline/<lang>/<feature>/` (valid programs
//! grouped by language feature) — rendering every pipeline layer per fixture.
//!
//! The crate's library target is the end-to-end harness: [`EndToEnd`] puts the
//! real `vlie` binary, its `vlied`, a scripted language server client
//! ([`LspClient`]) and an MCP client ([`McpClient`]) on one workspace. The root
//! package's `tests/it/daemon_e2e.rs` holds its scenarios. The gold suites are
//! integration tests under `tests/`; see `tests/diagnostics/README.md`.

mod end_to_end;
mod lsp;
mod mcp;
mod runtime;

pub use end_to_end::{EndToEnd, Running};
pub use lsp::{LspClient, SESSION_BOUND, file_uri, read_message, read_message_body, wait_within};
pub use mcp::McpClient;
pub use runtime::RuntimeDir;
