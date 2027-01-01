// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Daemon and command logging, bounded relay, and request tracing.

#[cfg(test)]
use vlie_test_support as _;

pub mod log;
pub mod logging;
pub mod trace;

pub use logging::{LogMode, init_command, init_daemon, record_stop, request_of, stack_warning};
