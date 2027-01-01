// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Parameter removal, parameter reordering, and Kotlin default-parameter
//! insertion refactorings for Vlie.

#[cfg(test)]
use vlie_test_support as _;

pub mod change_signature;
pub mod helpers;

use vlie_ide_symbol_queries::{access, callables, expression_types, file_references, implementation, references, symbol};
use vlie_ide_edit::{formatting, transaction};

/// Internal fixes bridge for the parameter-change providers.
pub(crate) mod fixes {
    pub use vlie_ide_edit::fix_api::*;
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
pub(crate) mod hierarchy {}

/// Internal refactor bridge for paths inside `change_signature`.
pub(crate) mod refactor {
    pub use crate::helpers as selection;
}
