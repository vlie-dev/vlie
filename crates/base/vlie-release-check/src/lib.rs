// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! User-scoped release notice worker with injectable ReleaseTransport,
//! ReleaseStateStore, Clock, and ConfigSource ports (SPC-0884).
//!
//! User-scoped release notices with explicit [`ReleaseTransport`], [`Clock`]
//! and [`ReleaseStateStore`] ports for the release-check policy.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A release lookup selects the latest version in each channel and shares the daily result without duplicate notices. | a pure data structure or algorithm | REQ-0797 | `tests/crates/vlie-release-check-tests/tests/it/release.rs::release_notice_uses_channel_and_is_once_per_version` |
//! | User and environment opt-outs prevent release lookups. | configuration, project-model or command-line parsing | REQ-0797 | `tests/crates/vlie-release-check-tests/tests/it/release_notice_policy.rs::release_notice_opt_outs_are_absolute` |
//! | A release is looked up once a day. | a pure data structure or algorithm | REQ-0797 | `tests/crates/vlie-release-check-tests/tests/it/release.rs::a_release_is_looked_up_once_a_day` |
//! | A check recorded in the future is repeated. | a pure data structure or algorithm | REQ-0797 | `tests/crates/vlie-release-check-tests/tests/it/release.rs::a_check_recorded_in_the_future_is_repeated` |
//! | Only a well-formed release of the channel is announced. | a pure data structure or algorithm | REQ-0797 | `tests/crates/vlie-release-check-tests/tests/it/release.rs::only_a_well_formed_release_of_the_channel_is_announced` |
//! | A notice gives the upgrade command of the installer. | a pure data structure or algorithm | REQ-0797 | `tests/crates/vlie-release-check-tests/tests/it/release.rs::release_notice_upgrade_commands` |
//! | A state that cannot be written prevents a lookup. | an error path that no source file can reach | REQ-0797 | `tests/crates/vlie-release-check-tests/tests/it/release.rs::release_state_failure_prevents_a_lookup` |
//! | A failed cache publication preserves the daily attempt and delivers no notice. | an error path that no source file can reach | REQ-0797 | `tests/crates/vlie-release-check-tests/tests/it/release.rs::failure_to_publish_a_release_keeps_the_attempt` |
//! | File and memory stores exclude competitors and publish complete state across sessions. | concurrency or cancellation | REQ-0797 | `tests/crates/vlie-test-mocks-tests/tests/it/ports.rs::release_state_contract_holds_for_mock_and_disk_adapter` |
//! | A malformed answer is a failed lookup. | an error path that no source file can reach | REQ-0797 | `tests/crates/vlie-release-check-tests/tests/it/release.rs::a_malformed_answer_is_a_failed_lookup` |
//! | An oversized response is refused as a whole. | an error path that no source file can reach | REQ-0797 | `tests/crates/vlie-release-check-tests/tests/it/release.rs::oversized_release_response_is_not_a_valid_prefix` |
//!
//! [`check_and_notify`] is left out: it only joins the process environment,
//! the system clock and the public release feed to [`check_with`], and a run
//! of it asks the network.

mod release;

pub use release::{
    Clock, FileReleaseStateStore, ReleaseStateSession, ReleaseStateStore, ReleaseTransport,
    SystemClock, UreqReleaseTransport, WORKER_ARG, check_and_notify, check_with, check_with_store,
    enabled, enabled_from, environment_enabled,
};
