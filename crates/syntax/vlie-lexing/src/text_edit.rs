// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Edits to source text, before token and CST updates.

use std::sync::Arc;

use rowan::TextRange;

/// One text edit: replace `range` of the old text with `new_text`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextEdit {
    /// The range of the old text the edit replaces.
    pub range: TextRange,
    /// The text that replaces it.
    pub new_text: Arc<str>,
}

impl TextEdit {
    /// An edit replacing `range` with `new_text`.
    pub fn new(range: TextRange, new_text: impl Into<Arc<str>>) -> Self {
        Self {
            range,
            new_text: new_text.into(),
        }
    }
}

/// The text `content` becomes after `edits`, applied in order of their start.
/// An edit overlapping one before it is skipped.
pub fn apply_edits(content: &str, edits: &[TextEdit]) -> String {
    if edits.is_empty() {
        return content.to_string();
    }

    let mut sorted_edits = edits.to_vec();
    sorted_edits.sort_by_key(|e| e.range.start());

    let mut result = String::with_capacity(content.len());
    let mut pos = 0u32;

    for edit in &sorted_edits {
        let start = u32::from(edit.range.start());
        let end = u32::from(edit.range.end());

        if start < pos {
            continue;
        }

        result.push_str(&content[pos as usize..start as usize]);
        result.push_str(&edit.new_text);
        pos = end;
    }

    result.push_str(&content[pos as usize..]);
    result
}
