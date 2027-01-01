// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Read-only workspace navigation, symbol search, outline, hover and type-at query answers.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Source locations handle CR, CRLF and LF as line boundaries. | boundary condition | REQ-0730 | `tests/crates/vlied-tests/tests/it/navigation_locations_contract.rs::scalar_locations_recognize_cr_crlf_and_lf` |

pub mod navigation;
