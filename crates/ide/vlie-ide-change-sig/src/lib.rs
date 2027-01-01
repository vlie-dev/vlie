// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Parameter removal, parameter reordering, and Kotlin default-parameter
//! insertion refactorings for Vlie.

#[cfg(test)]
use vlie_test_support as _;

pub mod change_signature;
pub mod helpers;

use vlie_ide_core::{
    access, callables, expression_types, file_references, implementation, references, symbol,
};
use vlie_ide_edit::{formatting, transaction};

/// Internal fixes bridge exposing `fix_api` plus a test-only `compute_fix`
/// over this crate's own parameter-change providers.
pub(crate) mod fixes {
    pub use vlie_ide_edit::fix_api::*;

    #[cfg(test)]
    pub(crate) fn compute_fix(
        db: &vlie_salsa::VlieDatabase,
        file: vlie_salsa::SourceFile,
        data: &FixData,
        options: &crate::formatting::FormatOptions,
    ) -> Result<crate::transaction::RefactoringTransaction, crate::transaction::TransactionError>
    {
        let providers: &[&dyn FixProvider] = &[
            &crate::change_signature::RemoveParameter,
            &crate::change_signature::MoveParameter,
        ];
        compute_refactoring_with_options(providers, db, file, data, options, &[])
    }
}
use vlie_ide_rename::rename;
use vlie_ide_view::signature;

/// Internal navigation bridge.
pub(crate) mod navigation {
    pub use vlie_ide_core::navigation::*;
}

/// Internal moniker bridge.
pub(crate) mod moniker {
    pub use vlie_ide_core::moniker::*;
}

/// Internal hierarchy bridge.
pub(crate) mod hierarchy {}

/// Internal refactor bridge for paths inside `change_signature`.
pub(crate) mod refactor {
    pub use crate::helpers as selection;
}
