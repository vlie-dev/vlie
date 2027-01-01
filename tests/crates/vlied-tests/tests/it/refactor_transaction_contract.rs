// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use rowan::TextRange;
use vlie_vfs::Vfs;
use vlie_workspace_writes::write::{WriteError, WriteOptions};
use vlie_ide_edit::transaction::{RefactoringTransaction, admit};
use vlied_edit_commands::refactor::*;
use vlie_core::{ContentHash, Language};
use vlie_salsa::{SourceFile, VlieDatabase};
use vlie_vfs::FileLanguage;

fn add_disk_file(
    db: &mut VlieDatabase,
    vfs: &mut Vfs,
    path: &Path,
    text: &str,
) -> vlie_core::FileId {
    let id = vfs.intern_file(path, FileLanguage::Java);
    let file = SourceFile::new(
        &*db,
        id,
        vlie_salsa::SourceText::from(text),
        ContentHash::of(text),
        Language::Java,
        vlie_core::logical_path(vfs.file_path(id)),
    );
    db.insert_file(id, file);
    id
}

#[test]
fn parses_cursor_and_explicit_ranges_with_hyphens_and_drive_letters() {
    let _cache = crate::engine_test_cache();
    assert_eq!(
        parse_range_spec("src/my-pkg/My-File.java:4:10").unwrap(),
        RangeSpec {
            path: PathBuf::from("src/my-pkg/My-File.java"),
            start: Position {
                line: 4,
                column: 10
            },
            end: None,
        }
    );
    assert_eq!(
        parse_range_spec("src/my-pkg/My-File.java:4:10-4:18").unwrap(),
        RangeSpec {
            path: PathBuf::from("src/my-pkg/My-File.java"),
            start: Position {
                line: 4,
                column: 10
            },
            end: Some(Position {
                line: 4,
                column: 18
            }),
        }
    );
    assert_eq!(
        parse_range_spec(r"C:\work\my-app\Main.kt:2:5-3:9").unwrap(),
        RangeSpec {
            path: PathBuf::from(r"C:\work\my-app\Main.kt"),
            start: Position { line: 2, column: 5 },
            end: Some(Position { line: 3, column: 9 }),
        }
    );
}

#[test]
fn rejects_malformed_and_inverted_ranges() {
    let _cache = crate::engine_test_cache();
    for bad in [
        "Main.java",
        "Main.java:1",
        ":1:1",
        "Main.java:0:1",
        "Main.java:1:0",
        "Main.java:4:10-4:5",
        "Main.java:5:1-4:9",
        "Main.java:1:a",
    ] {
        assert!(parse_range_spec(bad).is_err(), "input: {bad:?}");
    }
}

#[test]
fn refactor_ranges_include_cr_and_a_trailing_empty_line() {
    let _cache = crate::engine_test_cache();
    let text = "α\r😀x\r\n";
    let spec = parse_range_spec("A.kt:2:2-3:1").unwrap();
    let range = resolve_text_range(text, &spec, "A.kt:2:2-3:1").unwrap();
    assert_eq!(
        &text[usize::from(range.start())..usize::from(range.end())],
        "x\r\n"
    );
    let empty = parse_range_spec("A.java:1:1").unwrap();
    assert!(
        resolve_text_range("", &empty, "A.java:1:1")
            .unwrap()
            .is_empty()
    );
}

#[test]
fn resolves_unicode_columns_and_line_end_positions() {
    let _cache = crate::engine_test_cache();
    let text = "val s = \"αβ\"\nval x = 1 + 2\n";
    let spec = parse_range_spec("A.kt:2:9-2:14").unwrap();
    let range = resolve_text_range(text, &spec, "A.kt:2:9-2:14").unwrap();
    assert_eq!(
        &text[usize::from(range.start())..usize::from(range.end())],
        "1 + 2"
    );
    let unicode_spec = parse_range_spec("A.kt:1:9-1:13").unwrap();
    let unicode_range = resolve_text_range(text, &unicode_spec, "A.kt:1:9-1:13").unwrap();
    assert_eq!(
        &text[usize::from(unicode_range.start())..usize::from(unicode_range.end())],
        "\"αβ\""
    );
}

#[test]
fn exit_three_guidance_retains_options_of_each_offered_provider() {
    let _cache = crate::engine_test_cache();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let source = "class A { Object f() { return new Object() {}; } }";
    let path = root.join("A.java");
    std::fs::write(&path, source).unwrap();
    std::fs::write(
        root.join(".vlie.toml"),
        "[project]\njava_version = 21\n[refactor.extract_local_variable]\nuse_var = false\n",
    )
    .unwrap();
    let selection = "new Object() {}";
    let start = source.find(selection).unwrap() + 1;
    let range = format!("{}:1:{start}-1:{}", path.display(), start + selection.len());
    let options = [
        ("use_var".to_owned(), "true".to_owned()),
        ("name".to_owned(), "extracted".to_owned()),
    ];
    let request = RefactorRequest {
        list: false,
        kind: Some("not-offered"),
        range: &range,
        apply: false,
        allow_dirty: false,
        options: &options,
        root: Some(root),
        config_path: None,
        no_sync: true,
    };
    let guidance = run_refactor(&request, |_| {}).unwrap();
    assert_eq!(guidance.exit_code, NO_MATCH_EXIT, "{guidance:?}");
    let command = guidance
        .stderr
        .lines()
        .find(|line| line.contains("extract-local-variable"))
        .unwrap();
    assert!(command.contains("--option 'use_var=true'"), "{command}");
    assert!(command.contains("--option 'name=extracted'"), "{command}");
    let retry = run_refactor(
        &RefactorRequest {
            kind: Some("extract-local-variable"),
            ..request
        },
        |_| {},
    )
    .unwrap();
    assert_eq!(retry.exit_code, 0, "{retry:?}");
    assert!(retry.stdout.contains("final var extracted"), "{retry:?}");
    let name = source.find("f()").unwrap() + 1;
    let method_range = format!("{}:1:{name}", path.display());
    let guidance = run_refactor(
        &RefactorRequest {
            range: &method_range,
            ..request
        },
        |_| {},
    )
    .unwrap();
    let command = guidance
        .stderr
        .lines()
        .find(|line| line.contains("change-signature"))
        .unwrap();
    assert!(command.contains("--option 'name=extracted'"), "{command}");
    assert!(!command.contains("use_var"), "{command}");
    assert_eq!(std::fs::read_to_string(path).unwrap(), source);

    let kotlin = "fun f(): Int { return 1 + 2 }";
    let path = root.join("A.kt");
    std::fs::write(&path, kotlin).unwrap();
    let start = kotlin.find("1 + 2").unwrap() + 1;
    let range = format!("{}:1:{start}-1:{}", path.display(), start + 5);
    let guidance = run_refactor(
        &RefactorRequest {
            range: &range,
            ..request
        },
        |_| {},
    )
    .unwrap();
    let command = guidance
        .stderr
        .lines()
        .find(|line| line.contains("extract-local-variable"))
        .unwrap();
    assert!(command.contains("--option 'name=extracted'"), "{command}");
    assert!(!command.contains("use_var"), "{command}");
}

#[test]
fn formats_commands_with_shell_quoting_and_context_flags() {
    let _cache = crate::engine_test_cache();
    let root = PathBuf::from("/tmp/my workspace");
    let cfg = PathBuf::from("/tmp/my config/vlie.toml");
    let req = RefactorRequest {
        list: true,
        kind: None,
        range: "my dir/Calc.java:3:16-3:23",
        apply: false,
        allow_dirty: false,
        options: &[],
        root: Some(&root),
        config_path: Some(&cfg),
        no_sync: true,
    };
    assert_eq!(
        format_refactor_command("extract-local-variable", &req, |_| false),
        "vlie refactor --config '/tmp/my config/vlie.toml' --root '/tmp/my workspace' \
         --no-sync extract-local-variable 'my dir/Calc.java:3:16-3:23'"
    );
}

#[test]
fn preview_renders_moves_alongside_edits() {
    let _cache = crate::engine_test_cache();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Old.java");
    let text = "class Old {}\n";
    std::fs::write(&path, text).unwrap();
    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let id = add_disk_file(&mut db, &mut vfs, &path, text);
    let mut tx = RefactoringTransaction::new("move");
    tx.moves.push((id, "New.java".to_owned()));
    PREVIEW_ROOT_LOOKUPS.with(|steps| steps.set(0));
    let preview = render_preview(&db, &tx, dir.path()).unwrap();
    assert_eq!(PREVIEW_ROOT_LOOKUPS.with(std::cell::Cell::get), 1);
    assert!(preview.contains("rename from Old.java\n"), "{preview}");
    assert!(preview.contains("rename to New.java\n"), "{preview}");
}

#[test]
fn apply_refuses_stale_disk_and_admit_rejects_generated_files() {
    let _cache = crate::engine_test_cache();
    let dirty = WriteOptions {
        allow_dirty: true,
        ..WriteOptions::default()
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("A.java");
    let text = "class A {}\n";
    std::fs::write(&path, text).unwrap();
    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let id = add_disk_file(&mut db, &mut vfs, &path, text);
    let mut tx = RefactoringTransaction::new("edit");
    tx.edit(&db, id, TextRange::new(0.into(), 5.into()), "final class")
        .unwrap();
    std::fs::write(&path, "class A { int x; }\n").unwrap();
    let err = write_to_disk(&db, &vfs.disk_reader(), dir.path(), &tx, &dirty);
    assert!(
        matches!(
            err,
            Err(RefactorError::Write(WriteError::HashMismatch { .. }))
        ),
        "{err:?}"
    );

    let gen_dir = dir.path().join("build/generated/src");
    std::fs::create_dir_all(&gen_dir).unwrap();
    let gen_file = gen_dir.join("Gen.java");
    std::fs::write(&gen_file, text).unwrap();
    let gen_id = add_disk_file(&mut db, &mut vfs, &gen_file, text);
    let mut gen_tx = RefactoringTransaction::new("gen");
    gen_tx
        .edit(
            &db,
            gen_id,
            TextRange::new(0.into(), 5.into()),
            "public class",
        )
        .unwrap();
    assert!(admit(&db, &gen_tx).is_err());
}

#[test]
fn apply_handles_create_delete_move_and_rolls_back_on_failure() {
    let _cache = crate::engine_test_cache();
    let dirty = WriteOptions {
        allow_dirty: true,
        ..WriteOptions::default()
    };
    let dir = tempfile::tempdir().unwrap();
    let root = Vfs::canonical_path(dir.path());
    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let [a, b, c, e] = ["A", "B", "C", "E"].map(|name| {
        let path = root.join(format!("{name}.java"));
        let text = format!("class {name} {{}}\n");
        std::fs::write(&path, &text).unwrap();
        add_disk_file(&mut db, &mut vfs, &path, &text)
    });
    let read = |name: &str| std::fs::read_to_string(root.join(name)).ok();
    let created = root.join("D.java").to_string_lossy().into_owned();

    let mut tx = RefactoringTransaction::new("multi");
    tx.edit(&db, a, TextRange::new(0.into(), 5.into()), "public class")
        .unwrap();
    tx.creates.push((created, "class D {}\n".to_owned()));
    tx.deletes.push(b);
    tx.moves.push((c, "C2.java".to_owned()));

    // The second move fails under a parent that is a file, after the edit,
    // the create and the first move have been made.
    let mut failing = tx.clone();
    failing.moves.push((e, "D.java/E.java".to_owned()));
    let err = write_to_disk(&db, &vfs.disk_reader(), &root, &failing, &dirty);
    assert!(
        matches!(
            err,
            Err(RefactorError::Write(WriteError::RolledBack { .. }))
        ),
        "{err:?}"
    );
    for name in ["A", "B", "C", "E"] {
        let original = format!("class {name} {{}}\n");
        assert_eq!(read(&format!("{name}.java")), Some(original));
    }
    assert_eq!(read("C2.java"), None);
    assert_eq!(read("D.java"), None);

    write_to_disk(&db, &vfs.disk_reader(), &root, &tx, &dirty).unwrap();
    assert_eq!(read("A.java").as_deref(), Some("public class A {}\n"));
    assert_eq!(read("B.java"), None);
    assert_eq!(read("C.java"), None);
    assert_eq!(read("C2.java").as_deref(), Some("class C {}\n"));
    assert_eq!(read("D.java").as_deref(), Some("class D {}\n"));
}
