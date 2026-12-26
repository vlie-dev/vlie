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

pub(super) fn merge(
    run: &Run,
    db: &VlieDatabase,
    primitives: Vec<Primitive>,
    format: &FxHashSet<FileId>,
    organize: &FxHashSet<FileId>,
    mode: MergeMode,
) -> Result<RefactoringTransaction, String> {
    let mut tx = RefactoringTransaction::new("Script transform");
    let mut provenance: FxHashMap<FileId, Vec<String>> = FxHashMap::default();
    let mut moves: FxHashMap<FileId, String> = FxHashMap::default();
    for primitive in primitives {
        tx.creates.extend(primitive.transaction.creates);
        tx.deletes.extend(primitive.transaction.deletes);
        for mut file in primitive.transaction.file_edits {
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
            if let Some(existing) = tx.file_edits.iter_mut().find(|f| f.file == file.file) {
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
    for id in postprocess {
        let file = db.lookup_file(id).ok_or("the file is gone")?;
        let original = file.content(db);
        let mut text = tx
            .file_edits
            .iter()
            .find(|edit| edit.file == id)
            .map_or_else(|| original.to_string(), |edit| apply(original, &edit.edits));
        let options = run.analysis().format_options(db, id);
        if organize.contains(&id) {
            let block = ImportBlock::from_text(file.path(db), &text, file.language(db));
            if let Some((range, new_text)) = block.organize(&text, &[], options.imports) {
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
            text = vlie_service::formatting::format_text(
                file.path(db),
                &text,
                file.language(db),
                &options,
            )
            .map_err(|error| error.to_string())?;
        }
        tx.file_edits.retain(|edit| edit.file != id);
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
    let patched = apply(text, &selected);
    let suffix = text.len() - usize::from(range.end());
    let layout = run.analysis().format_options(db, file.file).imports;
    let updated = ImportBlock::from_text(source.path(db), &patched, source.language(db));
    let organized = match updated.organize(&patched, &[], layout) {
        Some((edit_range, new_text))
            if edit_range.start() >= range.start()
                && usize::from(edit_range.end()) <= patched.len() - suffix =>
        {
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
}
