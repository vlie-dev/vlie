// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Provenance-aware union of the primitive transactions.

use rowan::{TextRange, TextSize};
use rustc_hash::{FxHashMap, FxHashSet};
use vlie_common::FileId;
use vlie_salsa::{SourceFile, VlieDatabase};
use vlie_service::imports::ImportBlock;
use vlie_service::transaction::{FileEdit, RefactoringTransaction, TextEdit, apply};

use super::Primitive;
use crate::run::Run;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum MergeMode {
    /// Mid-script preview for staged reads and `tx.check`: validates structural
    /// invariants without refusing syntax errors or double-charging ticks.
    Preview,
    /// End-of-run validation honoring the configured `verify` mode.
    Final,
}

/// Groups `FileEdit` entries targeting the same physical `FileId` in first-seen
/// order, concatenating their edit lists.
pub(super) fn group_file_edits(file_edits: Vec<FileEdit>) -> Vec<FileEdit> {
    let mut grouped: Vec<FileEdit> = Vec::with_capacity(file_edits.len());
    let mut indices: FxHashMap<FileId, usize> = FxHashMap::default();
    for file in file_edits {
        if let Some(&idx) = indices.get(&file.file) {
            grouped[idx].edits.extend(file.edits);
        } else {
            indices.insert(file.file, grouped.len());
            grouped.push(file);
        }
    }
    grouped
}

pub(super) fn merge(
    run: &Run,
    db: &VlieDatabase,
    primitives: Vec<Primitive>,
    format: &FxHashSet<FileId>,
    organize: &FxHashSet<FileId>,
    mode: MergeMode,
) -> Result<RefactoringTransaction, String> {
    let mut tx = RefactoringTransaction::new("Script transform");
    let mut file_indices: FxHashMap<FileId, usize> = FxHashMap::default();
    let mut provenance: FxHashMap<FileId, Vec<String>> = FxHashMap::default();
    let mut moves: FxHashMap<FileId, String> = FxHashMap::default();
    for primitive in primitives {
        tx.creates.extend(primitive.transaction.creates);
        tx.deletes.extend(primitive.transaction.deletes);
        // A single primitive may normalize edits from multiple compilation
        // views of one physical file onto the same `FileId`; group them
        // before checking overlaps against earlier primitives.
        for mut file in group_file_edits(primitive.transaction.file_edits) {
            absorb_contained(&mut file.edits);
            file.edits
                .sort_by_key(|edit| (edit.range.start(), edit.range.end()));
            file.edits.dedup();
            if let Some(pair) = file
                .edits
                .windows(2)
                .find(|pair| pair[0].overlaps(&pair[1]))
            {
                return Err(overlap(
                    run,
                    db,
                    file.file,
                    pair[1].range.start(),
                    &primitive.name,
                    &primitive.name,
                ));
            }
            let owners = provenance.entry(file.file).or_default();
            if let Some(&file_idx) = file_indices.get(&file.file) {
                let existing = &mut tx.file_edits[file_idx];
                for edit in &file.edits {
                    if let Some((index, previous)) = existing
                        .edits
                        .iter()
                        .enumerate()
                        .find(|(_, previous)| previous.overlaps(edit))
                    {
                        return Err(overlap(
                            run,
                            db,
                            file.file,
                            previous.range.start().max(edit.range.start()),
                            &owners[index],
                            &primitive.name,
                        ));
                    }
                }
                owners.extend(std::iter::repeat_n(
                    primitive.name.clone(),
                    file.edits.len(),
                ));
                existing.edits.extend(file.edits);
            } else {
                owners.extend(std::iter::repeat_n(
                    primitive.name.clone(),
                    file.edits.len(),
                ));
                file_indices.insert(file.file, tx.file_edits.len());
                tx.file_edits.push(file);
            }
        }
        for (file, name) in primitive.transaction.moves {
            if let Some(previous) = moves.insert(file, primitive.name.clone()) {
                return Err(overlap(run, db, file, 0.into(), &previous, &primitive.name));
            }
            tx.moves.push((file, name));
        }
    }
    for file in &mut tx.file_edits {
        file.edits
            .sort_by_key(|edit| (edit.range.start(), edit.range.end()));
        let source = db.lookup_file(file.file).ok_or("the file is gone")?;
        organize_imports(run, db, source, file);
    }
    // Check the union before replacing any ranges with formatter output.
    let mut postprocess: Vec<_> = format.union(organize).copied().collect();
    if !postprocess.is_empty() {
        tx = tx
            .validate_with_syntax(db, false)
            .map_err(|e| e.to_string())?;
    }
    postprocess.sort_unstable();
    let (rewritten, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut tx.file_edits)
        .into_iter()
        .partition(|edit| postprocess.binary_search(&edit.file).is_ok());
    tx.file_edits = kept;
    let rewritten: FxHashMap<FileId, FileEdit> = rewritten
        .into_iter()
        .map(|edit| (edit.file, edit))
        .collect();
    for id in postprocess {
        let file = db.lookup_file(id).ok_or("the file is gone")?;
        let original = file.content(db);
        let crlf = original.contains("\r\n");
        let mut text = rewritten
            .get(&id)
            .map_or_else(|| original.to_string(), |edit| apply(original, &edit.edits));
        let options = run.analysis().format_options(db, id);
        if organize.contains(&id) {
            let block = ImportBlock::from_text(file.path(db), &text, file.language(db));
            if let Some((range, new_text)) = block.organize(&text, &[], options.imports) {
                let new_text = match_line_endings(&new_text, crlf);
                text = apply(
                    &text,
                    &[TextEdit {
                        range,
                        new_text: new_text.into(),
                    }],
                );
            }
        }
        if format.contains(&id) {
            let formatted = vlie_service::formatting::format_text(
                file.path(db),
                &text,
                file.language(db),
                &options,
            )
            .map_err(|error| error.to_string())?;
            text = match_line_endings(&formatted, crlf);
        }
        if text != original.as_ref() {
            if mode == MergeMode::Final {
                run.charge_items(1 + text.len() as u64);
            }
            tx.edit(
                db,
                id,
                TextRange::up_to(TextSize::of(original.as_ref())),
                text,
            )
            .map_err(|e| e.to_string())?;
        }
    }
    let path = |id| db.lookup_file(id).map(|file| file.path(db).clone());
    tx.file_edits.sort_by_key(|file| path(file.file));
    tx.moves.sort_by_key(|(file, _)| path(*file));
    tx.deletes.sort_by_key(|id| path(*id));
    tx.creates.sort_by(|a, b| a.0.cmp(&b.0));
    let syntax = mode == MergeMode::Final
        && run
            .evaluation
            .is_none_or(|(_, verify)| verify != vlie_common::evaluation::Verify::None);
    let tx = tx
        .validate_with_syntax(db, syntax)
        .map_err(|e| e.to_string())?;
    vlie_service::transaction::admit(db, &tx).map_err(|e| e.to_string())?;
    Ok(tx)
}

/// Whole-block edits from one primitive already contain its inner edits.
fn absorb_contained(edits: &mut Vec<TextEdit>) {
    edits.sort_by_key(|edit| (edit.range.start(), std::cmp::Reverse(edit.range.end())));
    let mut kept: Vec<TextEdit> = Vec::new();
    // The edit ending furthest to the right remains the containing candidate
    // even if an insertion at its start has already been retained.
    let mut furthest: Option<usize> = None;
    for edit in edits.drain(..) {
        if furthest.is_some_and(|index| {
            let outer = &kept[index];
            outer.range != edit.range
                && outer.range.contains_range(edit.range)
                && outer.overlaps(&edit)
        }) {
            continue;
        }
        if furthest.is_none_or(|index| kept[index].range.end() < edit.range.end()) {
            furthest = Some(kept.len());
        }
        kept.push(edit);
    }
    *edits = kept;
}

fn overlap(
    run: &Run,
    db: &VlieDatabase,
    id: FileId,
    offset: TextSize,
    first: &str,
    second: &str,
) -> String {
    let place = db
        .lookup_file(id)
        .map(|file| {
            let (line, _) = run.lines(db, file).line_col(offset.into());
            format!("{}:{}", run.shown_path(file.path(db)), line + 1)
        })
        .unwrap_or_else(|| "a missing file".to_owned());
    format!("edits overlap: {first} and {second} both change {place}")
}

/// Union disjoint edits of existing imports into one block, then organize
/// the resulting block using the same service as the editor. This occurs
/// after overlap refusal, so no edit from another primitive can disappear.
fn organize_imports(run: &Run, db: &VlieDatabase, source: SourceFile, file: &mut FileEdit) {
    let block = ImportBlock::of(db, source);
    let (Some(first), Some(last)) = (block.imports().first(), block.imports().last()) else {
        return;
    };
    let range = TextRange::new(first.line.start(), last.line.end());
    let mut selected = Vec::new();
    let mut other = Vec::new();
    for edit in &file.edits {
        if edit.range.start() >= range.start() && edit.range.end() <= range.end() {
            selected.push(edit.clone());
        } else if edit.range.start() < range.end() && range.start() < edit.range.end() {
            // A text edit straddles the block. The validator handles it as written.
            return;
        } else {
            other.push(edit.clone());
        }
    }
    if selected.is_empty() {
        return;
    }
    let text: &str = source.content(db);
    if selected.iter().any(|edit| {
        text.get(std::ops::Range::<usize>::from(edit.range))
            .is_none()
    }) {
        return;
    }
    let crlf = text.contains("\r\n");
    let patched = apply(text, &selected);
    let suffix = text.len() - usize::from(range.end());
    let layout = run.analysis().format_options(db, file.file).imports;
    let updated = ImportBlock::from_text(source.path(db), &patched, source.language(db));
    let organized = match updated.organize(&patched, &[], layout) {
        Some((edit_range, new_text))
            if edit_range.start() >= range.start()
                && usize::from(edit_range.end()) <= patched.len() - suffix =>
        {
            let new_text = match_line_endings(&new_text, crlf);
            apply(
                &patched,
                &[TextEdit {
                    range: edit_range,
                    new_text: new_text.into(),
                }],
            )
        }
        _ => patched,
    };
    let replacement = &organized[usize::from(range.start())..organized.len() - suffix];
    other.push(TextEdit {
        range,
        new_text: replacement.into(),
    });
    file.edits = other;
}

/// Converts LF-only generated text to CRLF when the target file uses CRLF.
pub(super) fn match_line_endings(text: &str, crlf: bool) -> String {
    if !crlf {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    for (i, ch) in text.char_indices() {
        if ch == '\n' && (i == 0 || bytes[i - 1] != b'\r') {
            out.push('\r');
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_primitive_absorbs_only_contained_overlaps() {
        let edit = |start: u32, end: u32, text: &str| TextEdit {
            range: TextRange::new(start.into(), end.into()),
            new_text: text.into(),
        };
        let outer = edit(2, 8, "whole block");
        let before = edit(2, 2, "before");
        let after = edit(8, 8, "after");
        let mut edits = vec![
            edit(3, 5, "inside"),
            after.clone(),
            before.clone(),
            outer.clone(),
        ];
        absorb_contained(&mut edits);
        assert_eq!(edits, vec![outer, before, after]);
    }

    #[test]
    fn merge_groups_and_deduplicates_multiple_file_edits_within_one_primitive() {
        use crate::limits::Limits;
        use crate::snapshot::{Analysis, Fixes, Snapshot};
        use std::sync::Arc;
        use vlie_common::{ContentHash, Language};
        use vlie_salsa::TestDb;

        struct Noop;
        impl Analysis for Noop {
            fn diagnostics(
                &self,
                _: &VlieDatabase,
                _: &[FileId],
                _: Fixes,
            ) -> Option<Vec<serde_json::Value>> {
                Some(Vec::new())
            }
        }

        let mut db = TestDb::new();
        let text = "class A { int x = 1; int y = 2; }\n";
        let (_, file_id) = db.add_file_at("/w/A.java", text, Language::Java);
        db.seal_workspace();
        let hash = ContentHash::of(text);
        let run = Run::new(
            Snapshot {
                db: db.db().clone(),
                root: "/w".into(),
                analysis: Arc::new(Noop),
                scripts: crate::packaged_scripts(Vec::new),
            },
            vlie_starlark::Stability::Experimental,
            Limits::default(),
            false,
            None,
            None,
        );
        let edit_x = TextEdit {
            range: TextRange::new(14.into(), 15.into()),
            new_text: "a".into(),
        };
        let edit_y = TextEdit {
            range: TextRange::new(25.into(), 26.into()),
            new_text: "b".into(),
        };
        let mut tx = RefactoringTransaction::new("multi-view");
        tx.file_edits = vec![
            FileEdit {
                file: file_id,
                content_hash: hash,
                edits: vec![edit_x.clone()],
            },
            FileEdit {
                file: file_id,
                content_hash: hash,
                edits: vec![edit_x, edit_y],
            },
        ];
        let merged = merge(
            &run,
            db.db(),
            vec![Primitive {
                name: "rename".to_owned(),
                transaction: tx,
            }],
            &FxHashSet::default(),
            &FxHashSet::default(),
            MergeMode::Preview,
        )
        .unwrap();
        assert_eq!(merged.file_edits.len(), 1);
        assert_eq!(merged.file_edits[0].edits.len(), 2);
    }
}
