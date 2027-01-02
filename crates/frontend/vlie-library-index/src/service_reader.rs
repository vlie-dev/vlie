// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The outside-system port for the service providers listed by a binary
//! archive or class directory.

use smol_str::SmolStr;
use vlie_salsa::{Db, JarEntry};

/// Reads the providers of a service from one archive, in descriptor order.
/// An absent archive or service has no providers. Each name appears once.
pub trait ArchiveServiceReader: Send + Sync {
    /// Read the service from the scanned archive entry.
    fn providers(&self, db: &dyn Db, archive: &JarEntry, service: &str) -> Vec<SmolStr>;
}

/// Production adapter using the library index's tracked, content-identified
/// service descriptor query.
pub struct IndexedArchiveServiceReader;

impl ArchiveServiceReader for IndexedArchiveServiceReader {
    fn providers(&self, db: &dyn Db, archive: &JarEntry, service: &str) -> Vec<SmolStr> {
        crate::service_providers(db, archive.jar_id(db), service)
    }
}
