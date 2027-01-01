// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;
use vlie_salsa::TestDb;

mod constants;
mod movement;

fn range(text: &str, expression: &str) -> TextRange {
    TextRange::at(
        (text.find(expression).unwrap() as u32).into(),
        rowan::TextSize::of(expression),
    )
}
