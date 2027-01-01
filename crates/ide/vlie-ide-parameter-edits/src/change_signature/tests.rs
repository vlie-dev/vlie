// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whole files before and after each rewrite, and the reason of each
//! refusal.

use vlie_core::Language;
use vlie_gold::GoldWriter;

use super::*;

mod defaults;

const RIGHT: &str = "right";

/// A workspace whose first file is `A.java` or `A.kt`, after a line
/// `// file: name` starts each further one.
fn workspace(name: &str, source: &str) -> GoldWriter {
    let source = source.replace("// file: ", "// ===== file: ");
    let source: Vec<String> = source
        .split('\n')
        .map(|line| {
            if line.starts_with("// ===== file: ") {
                format!("{line} =====")
            } else {
                line.to_owned()
            }
        })
        .collect();
    let source = format!("// ===== file: {name} =====\n{}", source.join("\n"));
    let language = Language::from_extension(name.rsplit('.').next().unwrap());
    GoldWriter::new(&source, name, language)
}

/// The actions at the first occurrence of `at` in the first file.
fn actions(workspace: &GoldWriter, at: &str) -> Vec<(String, CodeActionData)> {
    let db = workspace.test_db().db();
    let file = workspace.source_file(0);
    let start = file.content(db).find(at).unwrap();
    let range = TextRange::empty(rowan::TextSize::try_from(start).unwrap());
    let mut actions = RemoveParameter.offer_range(db, file, range);
    actions.extend(MoveParameter.offer_range(db, file, range));
    actions
}

/// The titles offered at `at`.
fn titles(name: &str, source: &str, at: &str) -> Vec<String> {
    actions(&workspace(name, source), at)
        .into_iter()
        .map(|(title, _)| title)
        .collect()
}
