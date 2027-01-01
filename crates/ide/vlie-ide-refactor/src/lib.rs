// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Extract-local refactoring, expression selection analysis, and the built-in
//! code-action / quick-fix registry for Vlie.

#[cfg(test)]
use vlie_test_support as _;

pub mod fixes;

/// Refactoring primitives and entry points across extract-local, parameter
/// changes, and full signature changes.
pub mod refactor {
    pub mod extract;
    pub mod selection;

    pub use vlie_ide_change_sig::change_signature;
    pub use vlie_ide_edit::types;
    pub use vlie_ide_refactor_sig::refactor_signature as signature;

    pub use change_signature::{
        MoveDirection, MoveParameter, Refusal, RemoveParameter, add_default_parameter,
    };
    pub use extract::ExtractLocal;
    pub use signature::{
        ChangeSignature, ChangeSignatureOptions, change_signature as change_method_signature,
    };
}

use vlie_ide_core::{callables, cursor_scope, expression_types, implementation, semantic};
use vlie_ide_edit::{add_override, formatting, importable, imports, replace_text, transaction};
use vlie_ide_rename::rename;
use vlie_ide_view::workspace_symbols;

/// Internal navigation bridge.
pub(crate) mod navigation {
    pub use vlie_ide_core::navigation::*;
}

/// Internal moniker bridge.
pub(crate) mod moniker {
}

/// Internal hierarchy bridge.
pub(crate) mod hierarchy {
}
