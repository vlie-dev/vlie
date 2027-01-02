// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Parameter removal, reordering, and default parameter edits.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Removing an unused Java or Kotlin parameter updates every Java and Kotlin call site. | a pure data structure or algorithm | REQ-1440 | `tests/crates/vlie-ide-parameter-edits-tests/tests/it/parameter_edits/remove.rs::a_java_parameter_leaves_every_java_and_kotlin_call` |
//! | Removing a side-effecting argument hoists it into a statement before the enclosing call. | a pure data structure or algorithm | REQ-1440 | `tests/crates/vlie-ide-parameter-edits-tests/tests/it/parameter_edits/remove.rs::an_argument_with_side_effects_becomes_a_statement` |
//! | Reordering a parameter preserves evaluation order across Java and Kotlin positional and named calls. | a pure data structure or algorithm | REQ-1440 | `tests/crates/vlie-ide-parameter-edits-tests/tests/it/parameter_edits/moves.rs::a_kotlin_call_keeps_its_evaluation_order_with_names` |
//! | Adding a defaulted Kotlin parameter validates default expressions, scope, and overload collisions. | a pure data structure or algorithm | REQ-1440 | `tests/crates/vlie-ide-parameter-edits-tests/tests/it/parameter_edits/defaults.rs::an_added_default_reads_only_the_parameters_before_it` |

pub mod change_signature;
pub mod helpers;

use vlie_ide_edit::{formatting, transaction};
use vlie_ide_symbol_queries::{
    access, callables, expression_types, file_references, implementation, references, symbol,
};

/// Internal fixes bridge for the parameter-change providers.
pub(crate) mod fixes {
    pub use vlie_ide_edit::code_action_api::*;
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

/// Internal refactor bridge for paths inside `change_signature`.
pub(crate) mod refactor {
    pub use crate::helpers as selection;
}
