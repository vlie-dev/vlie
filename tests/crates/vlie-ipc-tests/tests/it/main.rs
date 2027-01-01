// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The transport integration tests, built as one test binary so a change
//! relinks one executable instead of one per file.

use vlie_test_support as _;

mod local;
mod remote;

mod address_and_token;
mod jsonrpc_envelope;
mod jsonrpc_frame;
mod public_endpoint_handshake;
mod unix_endpoint_permissions;
mod windows_endpoint_permissions;
mod wire_fixture;
mod wire_public_frames;
