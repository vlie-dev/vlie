// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The store's format version, in a file of its own because the build script
//! in the root package compiles it into the `build_id` both executables use.

/// The store layout, key and value framing, and publication protocol.
///
/// A table's own value format is versioned apart from this, by the crate that
/// writes it, through [`Store::use_table_version`](crate::Store::use_table_version). The environment lives in a
/// `format-<N>` subdirectory of this version, so a change to it opens a new
/// environment beside the old one rather than clearing it.
pub const STORE_FORMAT_VERSION: u32 = if option_env!("VLIE_TEST_UPGRADE_BUILD").is_some() {
    // Reserved for the alternate build in the platform upgrade fixture.
    u32::MAX
} else {
    // Format 4 writers reserve the file extent before committing metadata.
    // Format 3 writers can publish a short file, incompatible with that
    // integrity invariant, so they must use a separate environment.
    4
};
