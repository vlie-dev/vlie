// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Work bounds for package lookups during file moves.

use vlie_test_mocks::TestDb;

use smol_str::SmolStr;
use vlie_core::Language;
use vlie_ide_edit::{formatting::ImportLayout, transaction::RefactoringTransaction};
use vlie_ide_rename::{file_moves::*, rename::RenameError};
use vlie_salsa::SourceFile;

/// The text of each of `files` once `transaction` is applied.
fn applied(db: &TestDb, transaction: &RefactoringTransaction, files: &[SourceFile]) -> Vec<String> {
    files
        .iter()
        .map(|file| {
            let id = file.file_id(db.db());
            let text = file.content(db.db());
            match transaction.file_edits.iter().find(|e| e.file == id) {
                Some(edit) => vlie_ide_edit::transaction::apply(text, &edit.edits),
                None => text.to_string(),
            }
        })
        .collect()
}

/// Apply file moves and collect the resulting texts, or why a move fails.
fn try_moved_texts_in(
    layout: ImportLayout,
    lang: Language,
    files: &[(&str, &str)],
    moves: &[(usize, Option<&str>, Option<&str>)],
) -> Result<Vec<String>, RenameError> {
    let mut db = TestDb::new();
    let sources: Vec<SourceFile> = files
        .iter()
        .map(|(path, text)| {
            let lang = if path.ends_with(".java") {
                Language::Java
            } else {
                lang
            };
            db.add_file_at(path, text, lang).0
        })
        .collect();
    db.seal_workspace();
    let moves: Vec<FileMove> = moves
        .iter()
        .map(|&(index, package, stem)| FileMove {
            file: sources[index],
            package: package
                .map(|name| PackageName::for_source(db.db(), sources[index], name).unwrap()),
            stem: stem.map(SmolStr::from),
        })
        .collect();
    let moved = moved_files(db.db(), &moves, &|_| layout)?;
    Ok(applied(&db, &moved, &sources))
}

/// Whether the files of `moves` can go to the packages these name.
fn can_move(files: &[(&str, &str)], moves: &[(usize, &str)]) -> bool {
    let moves: Vec<_> = moves
        .iter()
        .map(|&(file, package)| (file, Some(package), None))
        .collect();
    match try_moved_texts_in(ImportLayout::default(), Language::Kotlin, files, &moves) {
        Ok(_) => true,
        Err(RenameError::NotRenamable { .. }) => false,
        Err(error) => panic!("{files:?}: {error}"),
    }
}

/// Where each class goes is looked up, however many move, and so is each
/// package a file could keep.
#[test]
fn a_cycle_of_moves_reads_each_move_once() {
    let work = |count: usize| {
        let files: Vec<(String, String)> = (0..count)
            .map(|index| {
                (
                    format!("src/p{index}/A.java"),
                    format!("package p{index};\npublic class A {{}}\n"),
                )
            })
            .collect();
        let files: Vec<(&str, &str)> = files
            .iter()
            .map(|(path, text)| (path.as_str(), text.as_str()))
            .collect();
        let packages: Vec<String> = (0..count)
            .map(|index| format!("p{}", (index + 1) % count))
            .collect();
        let moves: Vec<_> = packages
            .iter()
            .enumerate()
            .map(|(index, package)| (index, package.as_str()))
            .collect();
        LOOKED_UP.set(0);
        assert!(can_move(&files, &moves));
        LOOKED_UP.get()
    };
    let (few, many) = (work(4), work(40));
    assert!(few > 0 && many <= few * 10, "{few} {many}");
}

/// The words of the files that leave a package are read once, not for each
/// declaration they part from.
#[test]
fn files_that_part_from_many_declarations_are_read_once() {
    let work = |count: usize| {
        let texts: Vec<(String, String)> = (0..count)
            .flat_map(|index| {
                let class = |name: &str, body: &str| {
                    (
                        format!("src/p/{name}{index}.java"),
                        format!("package p;\npublic class {name}{index} {{ {body} }}\n"),
                    )
                };
                [
                    class("Goes", &format!("Stays{index} a;")),
                    class("Stays", ""),
                    class("Other", ""),
                ]
            })
            .collect();
        let files: Vec<(&str, &str)> = texts
            .iter()
            .map(|(path, text)| (path.as_str(), text.as_str()))
            .collect();
        let moves: Vec<_> = (0..count)
            .map(|index| (index * 3, Some("q"), None))
            .collect();
        LOOKED_UP.set(0);
        let moved =
            try_moved_texts_in(ImportLayout::default(), Language::Kotlin, &files, &moves).unwrap();
        let read = LOOKED_UP.get();
        for index in 0..count {
            let text = &moved[index * 3];
            assert!(text.contains(&format!("import p.Stays{index};")), "{text}");
            assert!(!text.contains("import p.Other"), "{text}");
        }
        read
    };
    let (few, many) = (work(4), work(40));
    assert!(few > 0 && many <= few * 10, "{few} {many}");
}
