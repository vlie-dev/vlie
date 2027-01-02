// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Port for reading raw entries from a classpath archive or class directory.

use std::path::Path;

/// Port for reading raw entries from a classpath archive or class directory.
///
/// Returning `None` from [`ClasspathReader::list_entries`] means this reader
/// does not claim `archive`, so the caller falls back to the host filesystem.
/// Returning `Some(entries)` claims `archive` completely: index, stub,
/// module, service, symbol, and class-reference queries read exclusively
/// through this reader without touching disk or shared caches.
pub trait ClasspathReader: Send + Sync {
    /// Lists relative entry paths (for example `p/Foo.class`,
    /// `module-info.class`, `META-INF/services/p.Svc`) in `archive`, or
    /// returns `None` when this reader does not serve `archive`.
    fn list_entries(&self, archive: &Path) -> Option<Vec<String>>;

    /// Reads the raw bytes of `entry_path` inside `archive`, or returns `None`
    /// when `archive` is not claimed or `entry_path` is absent.
    fn read_entry(&self, archive: &Path, entry_path: &str) -> Option<Vec<u8>>;
}
