// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Completion and request scenario judge contracts.

use vlie_test_support as _;

#[path = "answers/completion.rs"]
mod completion;
#[path = "answers/formatting.rs"]
mod formatting;
#[path = "answers/hints.rs"]
mod hints;
#[path = "answers/navigation.rs"]
mod navigation;
#[path = "answers/refactoring.rs"]
mod refactoring;
#[path = "answers/requests.rs"]
mod requests;
#[path = "answers/scenarios.rs"]
mod scenarios;
#[path = "answers/support.rs"]
mod support;
#[path = "answers/symbols.rs"]
mod symbols;
#[path = "answers/syntax.rs"]
mod syntax;
