// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Extract-local refactoring and expression-selection analysis.

#[cfg(test)]
use vlie_test_support as _;

pub mod refactor {
    pub mod extract;
    pub mod selection;

    pub use extract::ExtractLocal;
    use vlie_ide_parameter_edits::change_signature;
    use vlie_ide_edit::types;
}

use vlie_ide_core::{cursor_scope, expression_types, implementation, navigation};
use vlie_ide_edit::{formatting, transaction};

#[cfg(test)]
mod fixes {
    use vlie_ide_edit::fix_api::{FixData, FixProvider, compute_refactoring_with_options};
    use vlie_salsa::{SourceFile, VlieDatabase};

    use crate::formatting::FormatOptions;
    use crate::refactor::ExtractLocal;
    use crate::transaction::{RefactoringTransaction, TransactionError};

    const PROVIDERS: &[&dyn FixProvider] = &[&ExtractLocal];

    pub(crate) fn compute_fix(
        db: &VlieDatabase,
        file: SourceFile,
        data: &FixData,
        options: &FormatOptions,
    ) -> Result<RefactoringTransaction, TransactionError> {
        compute_fix_with_options(db, file, data, options, &[])
    }

    pub(crate) fn compute_fix_with_options(
        db: &VlieDatabase,
        file: SourceFile,
        data: &FixData,
        options: &FormatOptions,
        refactor_options: &[(String, String)],
    ) -> Result<RefactoringTransaction, TransactionError> {
        compute_refactoring_with_options(PROVIDERS, db, file, data, options, refactor_options)
    }
}
