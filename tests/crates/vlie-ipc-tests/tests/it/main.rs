// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public local daemon endpoint and JSON-RPC framing tests.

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
mod raw_handshake_contract;
mod wire_admission_contract;
#[cfg(unix)]
mod unix_transport_contract;
#[cfg(windows)]
mod windows_transport_contract;
mod frame_work_contract;
