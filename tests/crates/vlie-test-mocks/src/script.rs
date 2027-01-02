// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! In-memory diagnostics at the script execution's analysis port.

use rustc_hash::FxHashSet;
use serde_json::{Value, json};
use vlie_core::FileId;
use vlie_salsa::{Db, VlieDatabase};
use vlie_script_execution::snapshot::{Analysis, CodeActionMode};

/// The diagnostics of selected source files and optionally of the workspace.
/// No analysis, disk reads, or code action calculation is performed.
#[derive(Default)]
pub struct MemoryScriptAnalysis {
    records: Vec<(Option<FileId>, Value)>,
}

impl MemoryScriptAnalysis {
    /// Seeds CLI-shaped diagnostic objects. `Some(file)` associates a
    /// finding with a source file and `None` supplies a workspace diagnostic.
    /// The records include the code actions the host would offer in
    /// `CodeActionMode::Include`.
    pub fn seeded(records: impl IntoIterator<Item = (Option<FileId>, Value)>) -> Self {
        Self {
            records: records.into_iter().collect(),
        }
    }
}

impl Analysis for MemoryScriptAnalysis {
    fn diagnostics(
        &self,
        db: &VlieDatabase,
        files: &[FileId],
        fixes: CodeActionMode,
    ) -> Option<Vec<Value>> {
        if db.call_cancelled() {
            return None;
        }
        let selected: FxHashSet<FileId> = files.iter().copied().collect();
        let mut found = Vec::new();
        let mut workspace = Vec::new();
        for (file, record) in &self.records {
            let Some(file) = file else {
                workspace.push(record);
                continue;
            };
            if !selected.contains(file) {
                continue;
            }
            let Some(source) = db.lookup_file(*file) else {
                continue;
            };
            let start = &record["range"]["start"];
            let line = start["line"].as_u64().unwrap_or_default();
            let column = start["character"].as_u64().unwrap_or_default();
            found.push((source.path(db), line, column, record));
        }
        found.sort_by(|a, b| (a.0, a.1, a.2).cmp(&(b.0, b.1, b.2)));
        Some(
            found
                .into_iter()
                .map(|(_, _, _, record)| record)
                .chain(workspace)
                .map(|record| {
                    let mut answer = record.clone();
                    if fixes == CodeActionMode::Omit
                        && let Some(fields) = answer.as_object_mut()
                    {
                        fields.insert("codeActions".to_owned(), json!([]));
                    }
                    answer
                })
                .collect(),
        )
    }
}
