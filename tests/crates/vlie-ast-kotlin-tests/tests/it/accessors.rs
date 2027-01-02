// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Generated accessors on incomplete and error-wrapped nodes.

#[path = "../../../vlie-parser-tests/tests/it/ast_accessors/recovery.rs"]
mod recovery;
#[path = "../../../vlie-parser-tests/tests/it/ast_accessors/kotlin.rs"]
mod table;
#[path = "../../../vlie-parser-tests/tests/it/ast_accessors/types.rs"]
mod types;

use types::{Node, all, one};

#[test]
fn every_generated_accessor_accepts_missing_and_error_wrapped_children() {
    recovery::check(table::NODES);
}
