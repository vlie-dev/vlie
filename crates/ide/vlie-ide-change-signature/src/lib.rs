// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Full Change Signature transactions across families and call sites.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | An item of a changed parameter or argument list keeps its comments, and the list its lines. | a pure data structure or algorithm | REQ-1442 | `crates/ide/vlie-ide-change-signature/src/signature/list_text.rs::items_keep_their_comments_and_the_list_its_lines` |

#[cfg(test)]
use vlie_test_support as _;

#[path = "signature/mod.rs"]
pub mod refactor_signature;

use vlie_ide_edit::{formatting, member_stub, transaction};
use {
    vlie_ide_symbol_queries::{
        access, cursor_scope, expression_types, file_references, implementation, references, symbol,
    },
    vlie_source_index::word_filter::may_spell,
};

/// Internal fixes bridge exposing `code_action_api` and the test-only compute wrapper.
pub(crate) mod fixes {
    pub use vlie_ide_edit::code_action_api::*;

    #[cfg(test)]
    static PROVIDERS: &[&dyn CodeActionProvider] = &[&crate::refactor_signature::ChangeSignature];

    #[cfg(test)]
    pub(crate) fn compute_code_action(
        db: &vlie_salsa::VlieDatabase,
        file: vlie_salsa::SourceFile,
        data: &CodeActionData,
        options: &crate::formatting::FormatOptions,
    ) -> Result<crate::transaction::RefactoringTransaction, crate::transaction::TransactionError>
    {
        compute_refactoring_with_options(PROVIDERS, db, file, data, options, &[])
    }
}
use vlie_ide_rename::rename;
use vlie_ide_signature as signature;

/// Internal navigation bridge.
pub(crate) mod navigation {
    pub use vlie_ide_symbol_queries::navigation::*;
}

/// Internal moniker bridge.
pub(crate) mod moniker {
    pub use vlie_ide_symbol_queries::moniker::*;
}

/// Internal hierarchy bridge.
pub(crate) mod hierarchy {
    pub use vlie_ide_symbol_queries::hierarchy::*;
}

/// Internal refactor bridge for paths inside `refactor_signature`.
pub(crate) mod refactor {
    pub use vlie_ide_edit::types;
    pub use vlie_ide_parameter_edits::change_signature;
    pub use vlie_ide_parameter_edits::helpers as extract;
}
