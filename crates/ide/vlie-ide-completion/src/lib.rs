// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Code completion, override stub insertion, and inline suggestions for Vlie.

#[cfg(test)]
use vlie_test_support as _;

pub mod completion;

pub use completion::{
    CompletionItem, CompletionKind, Completions, InlineSuggestion, OverrideInsertion, completion,
    inline_suggestion, override_insertion,
};

use vlie_ide_core::{
    access, callables, cursor_scope, expression_types, identifier as rename, implementation,
    structure, symbol,
};
use vlie_ide_edit::{formatting, importable, member_stub};
use vlie_ide_view::{render, signature, workspace_symbols};

/// Internal navigation bridge combining core and library-aware destinations.
pub(crate) mod navigation {
    pub use vlie_ide_core::navigation::*;
}

#[cfg(test)]
#[path = "../../../../tests/crates/vlie-service-tests/tests/it/library_jar.rs"]
mod library_jar;
#[cfg(test)]
#[path = "../../vlie-service/src/test_jar.rs"]
mod test_jar;
