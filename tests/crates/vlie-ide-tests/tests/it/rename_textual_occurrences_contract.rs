// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_mocks::TestDb;

use rowan::TextSize;
use rustc_hash::FxHashSet;
use vlie_core::FileId;
use vlie_hir_queries::DefKind;
use vlie_ide_edit::transaction::RefactoringTransaction;
use vlie_ide_rename::rename::{accessors, occurrences::text_occurrences, rename};
use vlie_ide_symbol_queries::navigation::symbol_at;

fn at(text: &str, needle: &str, nth: usize) -> TextSize {
    TextSize::from(text.match_indices(needle).nth(nth).unwrap().0 as u32)
}

fn starts(edit: &RefactoringTransaction, file: FileId) -> Vec<TextSize> {
    edit.file_edits
        .iter()
        .find(|f| f.file == file)
        .map(|f| f.edits.iter().map(|e| e.range.start()).collect())
        .unwrap_or_default()
}

/// The edits in `file`, as the text each range spelled and the text it
/// gets.
fn texts(edit: &RefactoringTransaction, file: FileId, text: &str) -> Vec<(String, String)> {
    edit.file_edits
        .iter()
        .find(|f| f.file == file)
        .map(|f| {
            f.edits
                .iter()
                .map(|e| (text[e.range].to_owned(), e.new_text.to_string()))
                .collect()
        })
        .unwrap_or_default()
}

/// Overloaded trivial setters share text occurrences, which must each be edited once.
#[test]
fn java_field_rename_deduplicates_overloaded_setter_text() {
    let java = "class Box { int count; void setCount(int v) { this.count = v; } void setCount(short v) { this.count = v; } String text = \"setCount count\"; // setCount count\n }";
    let mut db = TestDb::new();
    let (file, id) = db.add_java(java);
    db.seal_workspace();
    db.db_mut()
        .set_rename_options(vlie_core::config_defaults::RenameOptions {
            rename_accessors: true,
            rename_in_strings_and_comments: true,
        });
    let DefKind::Field(field) = symbol_at(db.db(), file, at(java, "count", 0)).unwrap() else {
        panic!("expected a field");
    };
    let setters = accessors::field_accessors(db.db(), field, "total");
    assert_eq!(setters.len(), 2);
    let mut textual = RefactoringTransaction::new("Rename setters");
    let mut edited = FxHashSet::default();
    for (setter, new_name) in setters {
        text_occurrences(
            db.db(),
            file,
            &setter,
            "setCount",
            &new_name,
            &mut edited,
            &mut textual,
        )
        .unwrap();
    }
    assert_eq!(
        starts(&textual, id),
        [at(java, "setCount", 2), at(java, "setCount", 3)]
    );
    let edit = rename(db.db(), file, at(java, "count", 0), "total").unwrap();
    assert_eq!(
        texts(&edit, id, java),
        [
            ("count", "total"),
            ("setCount", "setTotal"),
            ("count", "total"),
            ("setCount", "setTotal"),
            ("count", "total"),
            ("setCount", "setTotal"),
            ("count", "total"),
            ("setCount", "setTotal"),
            ("count", "total"),
        ]
        .map(|(old, new)| (old.to_owned(), new.to_owned()))
    );
}
