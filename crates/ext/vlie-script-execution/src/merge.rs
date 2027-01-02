// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Provenance-aware union of the primitive transactions.

use rowan::{TextRange, TextSize};
use rustc_hash::{FxHashMap, FxHashSet};
use vlie_core::FileId;
use vlie_ide_edit::imports::ImportBlock;
use vlie_ide_edit::transaction::{
    FileEdit, FileEdits, RefactoringTransaction, TextEdit, TransactionError, apply,
};
use vlie_salsa::{SourceFile, VlieDatabase};

use crate::edit_set::Primitive;
use crate::run::Run;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum MergeMode {
    /// Mid-script preview for staged reads and `tx.check`: validates structural
    /// invariants without refusing syntax errors or double-charging ticks.
    Preview,
    /// End-of-run validation honoring the configured `verify` mode.
    Final,
}

/// Groups `FileEdit` entries targeting the same physical `FileId` in first-seen
/// order, concatenating their edit lists.
///
/// # Errors
/// Refuses edits of one file that name different source snapshots.
pub fn group_file_edits(file_edits: FileEdits) -> Result<FileEdits, TransactionError> {
    let mut grouped = FileEdits::default();
    for file in file_edits {
        grouped.join(file)?;
    }
    Ok(grouped)
}

pub fn merge(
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
        // A single primitive may normalize edits from multiple compilation
        // views of one physical file onto the same `FileId`; group them
        // before checking overlaps against earlier primitives.
        for mut file in
            group_file_edits(primitive.transaction.file_edits).map_err(|error| error.to_string())?
        {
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
            if let Some(existing) = tx.file_edits.edits_of_mut(file.file) {
                for edit in &file.edits {
                    if let Some((index, previous)) = existing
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
            }
            owners.extend(std::iter::repeat_n(
                primitive.name.clone(),
                file.edits.len(),
            ));
            tx.file_edits
                .join(file)
                .map_err(|error| error.to_string())?;
        }
        for (file, name) in primitive.transaction.moves {
            if let Some(previous) = moves.insert(file, primitive.name.clone()) {
                return Err(overlap(run, db, file, 0.into(), &previous, &primitive.name));
            }
            tx.moves.push((file, name));
        }
    }
    let mut organized = FileEdits::default();
    for mut file in std::mem::take(&mut tx.file_edits) {
        file.edits
            .sort_by_key(|edit| (edit.range.start(), edit.range.end()));
        let source = db.lookup_file(file.file).ok_or("the file is gone")?;
        organize_imports(run, db, source, &mut file);
        organized.push(file);
    }
    tx.file_edits = organized;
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
    tx.file_edits = kept.into();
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
            let formatted = vlie_ide_edit::formatting::format_text(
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
            .is_none_or(|(_, verify)| verify != vlie_runtime::evaluation::Verify::None);
    let tx = tx
        .validate_with_syntax(db, syntax)
        .map_err(|e| e.to_string())?;
    vlie_ide_edit::transaction::admit(db, &tx).map_err(|e| e.to_string())?;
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
pub fn match_line_endings(text: &str, crlf: bool) -> String {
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
