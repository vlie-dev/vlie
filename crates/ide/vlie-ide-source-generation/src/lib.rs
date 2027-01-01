// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Generation of source type syntax, member declarations, import text, and formatting of generated source.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | An override stub writes the inherited signature as the overriding class and its language read it. | a pure data structure or algorithm | REQ-8774 | `tests/crates/vlie-ide-tests/tests/core/member_stub_tests.rs::a_method_type_parameter_does_not_capture_a_type_argument` |
//! | Ordering an import block preserves code and comment ownership. | a pure data structure or algorithm | REQ-9931 | `tests/crates/vlie-ide-tests/tests/it/edit_imports.rs::a_comment_after_the_last_import_stops_organize` |

pub mod formatting;
pub mod imports;
pub mod member_stub;
pub mod types;
