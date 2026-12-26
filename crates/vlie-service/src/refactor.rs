// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What refactorings share to turn analysis results into source (REQ-8359).

pub mod types;

mod extract;
mod selection;
pub(crate) use extract::ExtractLocal;
