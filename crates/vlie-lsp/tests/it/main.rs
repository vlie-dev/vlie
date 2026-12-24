// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The language server's integration tests, built as one test binary so a
//! change relinks one executable instead of one per file.

mod conformance;
mod delivery;
mod invalidation;
mod lifecycle;
mod search;
mod session;
mod window;
