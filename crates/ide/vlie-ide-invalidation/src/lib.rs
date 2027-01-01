// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Declaration fingerprints, dependency closures, affected-file
//! selection, and portable index representation.

#[cfg(test)]
use vlie_test_support as _;

pub mod declarations;
pub mod dependencies;
pub mod dependents;
pub mod portable;

pub use declarations::{DeclarationHash, file_declaration_hash};
pub use dependents::{ChangedFile, Dependents, WholeWorkspaceReason, dependent_files};

/// Size declaration-fingerprint memos for the workspace budget.
pub fn set_memo_capacity(db: &mut dyn vlie_salsa::Db, budget: vlie_core::MemoBudget) {
    if let Some(cap) = budget.capacity(128, 8) {
        declarations::set_memo_capacity(db, cap);
    }
}
