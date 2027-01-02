// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public interactive benchmark sampling, record, report, and gate contracts.
//! Every server is an in-memory substitute behind the client's streams.

use vlie_test_support as _;

#[path = "session_api/gate.rs"]
mod gate;
#[path = "session_api/report.rs"]
mod report;
#[path = "session_api/sample.rs"]
mod sample;
#[path = "session_api/scripted.rs"]
mod scripted;
#[path = "session_api/session.rs"]
mod session;
#[path = "session_api/tokens.rs"]
mod tokens;
