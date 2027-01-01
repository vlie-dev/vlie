// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Full Change Signature transactions across families and call sites.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | An item of a changed parameter or argument list keeps its comments, and the list its lines. | a pure data structure or algorithm | REQ-1442 | `tests/crates/vlie-ide-tests/tests/it/signature_list_text_contract.rs::items_keep_their_comments_and_the_list_its_lines` |

#[path = "signature/mod.rs"]
pub mod refactor_signature;

use vlie_ide_edit::{formatting, transaction};
use vlie_ide_source_generation::member_stub;
use {
    vlie_ide_symbol_queries::{
        access, cursor_scope, expression_types, file_references, implementation, references, symbol,
    },
    vlie_source_index::word_filter::may_spell,
};

/// Internal code action API bridge.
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

/// Internal hierarchy bridge.
pub(crate) mod hierarchy {
    pub use vlie_ide_symbol_queries::hierarchy::*;
}

/// Internal refactor bridge for paths inside `refactor_signature`.
pub(crate) mod refactor {
    pub use vlie_ide_parameter_edits::change_signature;
    pub use vlie_ide_parameter_edits::helpers as extract;
    pub use vlie_ide_source_generation::types;
}
