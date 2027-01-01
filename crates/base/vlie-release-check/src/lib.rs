// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! User-scoped release notice worker with injectable ReleaseTransport
//! and Clock ports (SPC-0884).
//!
//! User-scoped release notices with explicit [`ReleaseTransport`] and [`Clock`]
//! ports so release-check policy can be unit tested without live HTTP or wall
//! clock access.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A release lookup selects the latest version in each channel and shares the daily result without duplicate notices. | a pure data structure or algorithm | REQ-0797 | `tests/crates/vlie-release-check-tests/tests/it/release.rs::release_notice_uses_channel_and_is_once_per_version` |
//! | User and environment opt-outs prevent release lookups. | configuration, project-model or command-line parsing | REQ-0797 | `tests/crates/vlie-release-check-tests/tests/it/release_notice_policy.rs::release_notice_opt_outs_are_absolute` |

/// Release check policy and transport.
pub mod release;

pub use release::{
    Clock, ReleaseTransport, SystemClock, UreqReleaseTransport, WORKER_ARG, check_and_notify,
    check_with, enabled, environment_enabled,
};
