// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Servers behind the in-memory wire, shared by session and feature tests.

mod wire_server;

use std::time::Duration;

use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};
use serde_json::Value;

pub use vlie_test_mocks::lsp::Wire;
pub use vlie_test_mocks::scheduling::hold_until_cancelled;
pub use wire_server::ServeWire;

/// How long one wait for the server lasts before the test fails.
const PATIENCE: Duration = Duration::from_secs(30);

/// Test request reporting whether the latest usage collection runs.
pub enum UsageCollectionRunning {}

impl Request for UsageCollectionRunning {
    type Params = Value;
    type Result = bool;
    const METHOD: LspRequestMethod<'static> =
        LspRequestMethod::Custom("test/usageCollectionRunning");
    const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
}
