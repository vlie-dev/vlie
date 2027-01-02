// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public runtime scheduler, cancellation, confined filesystem, and
//! telemetry tests.

use vlie_test_support as _;

mod archive_hash;
mod archive_memo;
mod atomic_files;
mod cancellation;
mod context;
mod counters;
mod depth;
#[cfg(target_os = "linux")]
#[path = "../shared/disk_errors.rs"]
mod disk_errors;
mod evaluation;
mod filesystem;
mod isolation;
mod jdk;
mod path_probe;
mod phase_spans;
mod publication;
mod scheduler;
mod stage_spans;
mod windows_filesystem;
