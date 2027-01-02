// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Compiler-derived facts: the file's schema, its derivation, the sites drawn
//! from it and the checks that judge an answer.

use vlie_test_support as _;

#[path = "facts/answers.rs"]
mod answers;
#[path = "facts/cache.rs"]
mod cache;
#[path = "facts/derive.rs"]
mod derive;
#[path = "facts/documents.rs"]
mod documents;
#[path = "facts/edits.rs"]
mod edits;
#[path = "facts/positions.rs"]
mod positions;
#[path = "facts/schema.rs"]
mod schema;
#[path = "facts/support.rs"]
mod support;
