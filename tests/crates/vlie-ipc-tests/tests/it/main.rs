// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public local daemon endpoint and JSON-RPC framing tests.

use vlie_test_support as _;

mod local;
mod remote;

mod address_and_token;
mod directories;
mod error_contract;
mod jsonrpc_envelope;
mod jsonrpc_frame;
mod loopback;
mod public_endpoint_handshake;
mod raw_handshake_contract;
mod unix_endpoint_permissions;
#[cfg(unix)]
mod unix_transport_contract;
mod windows_endpoint_permissions;
#[cfg(windows)]
mod windows_transport_contract;
mod wire_admission_contract;
mod wire_fixture;
mod wire_public_frames;
