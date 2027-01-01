// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Extract Local refactoring and expression selection.

#[cfg(test)]
use vlie_test_support as _;

pub mod refactor {
    pub mod extract;
    pub mod selection;

    pub use extract::ExtractLocal;
    use vlie_ide_edit::types;
    use vlie_ide_parameter_edits::change_signature;
}

use vlie_ide_edit::{formatting, transaction};
use vlie_ide_symbol_queries::{cursor_scope, expression_types, implementation, navigation};

#[cfg(test)]
mod fixes {
    use vlie_ide_edit::code_action_api::{CodeActionData, CodeActionProvider, compute_refactoring_with_options};
    use vlie_salsa::{SourceFile, VlieDatabase};

    use crate::formatting::FormatOptions;
    use crate::refactor::ExtractLocal;
    use crate::transaction::{RefactoringTransaction, TransactionError};

    const PROVIDERS: &[&dyn CodeActionProvider] = &[&ExtractLocal];

    pub(crate) fn compute_code_action_with_options(
        db: &VlieDatabase,
        file: SourceFile,
        data: &CodeActionData,
        options: &FormatOptions,
        refactor_options: &[(String, String)],
    ) -> Result<RefactoringTransaction, TransactionError> {
        compute_refactoring_with_options(PROVIDERS, db, file, data, options, refactor_options)
    }
}
