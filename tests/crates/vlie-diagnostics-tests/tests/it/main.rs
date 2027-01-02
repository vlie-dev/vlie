// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public diagnostic model, configuration, and compiler key tests.

use vlie_diagnostics::Category;
use vlie_test_support as _;

mod baseline;
mod catalog;
mod category;
mod defaults;
mod diagnostic;
mod groups;
mod keymap;
mod path_lints;
mod severity;
mod severity_by_file;
mod suppression;

/// The number of a theme, which its directory name starts with, or `None` for
/// a category that is no theme. Themes from 40 on give advice no compiler
/// gives.
fn mm(category: &Category) -> Option<u8> {
    let name = category.dir_name()?;
    Some(name.split_once('-')?.0.parse().unwrap())
}
