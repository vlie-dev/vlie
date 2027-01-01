// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Daemon listeners, canonical root grants, confined path translation,
//! pipes, and stream forwarding.

#[cfg(test)]
use vlie_test_support as _;

pub mod listen;
pub mod path_stream;
pub mod paths;
pub mod pipes;
pub mod streams;
