// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Fix and refactor command execution, editor buffer checks, transaction preview and workspace writes.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Applying a stale edit is refused and generated sources are excluded. | error path | REQ-8755 | `tests/crates/vlied-tests/tests/it/refactor_transaction_contract.rs::apply_refuses_stale_disk_and_admit_rejects_generated_files` |

pub mod check_fix;
pub mod diagnostic_actions;
pub mod editor_session;
pub mod fix;
pub mod refactor;
pub mod transaction;

use vlied_check::{installed_diagnostics_config, load};
use vlied_output::{output, relativize};
