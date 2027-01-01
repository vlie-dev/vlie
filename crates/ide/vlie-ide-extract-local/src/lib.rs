// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Extract Local refactoring and expression selection.

pub mod refactor {
    pub mod extract;
    pub mod selection;

    pub use extract::ExtractLocal;
    use vlie_ide_edit::types;
    use vlie_ide_parameter_edits::change_signature;
}

use vlie_ide_edit::{formatting, transaction};
use vlie_ide_symbol_queries::{cursor_scope, expression_types, implementation, navigation};
