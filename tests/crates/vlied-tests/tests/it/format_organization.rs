// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use vlie_core::{ContentHash, Language};
use vlie_diagnostics::DiagnosticKind;
use vlie_salsa::{SourceFile, VlieDatabase};
use vlie_vfs::{FileLanguage, Vfs};
use vlied_format::organize::analyzed_file;
use vlied_format::{FmtOptions, run_fmt_with_analysis};

#[test]
fn omitted_formatter_copies_check_only_matching_content() {
    let tmp = tempfile::TempDir::new().unwrap();
    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let mut expected = Vec::new();
    for index in 0..128 {
        let path = tmp.path().join(format!("File{index}.java"));
        let text = format!("class A{index} {{}}");
        let id = vfs.intern_file(&path, FileLanguage::Java);
        let file = SourceFile::new(
            &db,
            id,
            vlie_salsa::SourceText::from(text.as_str()),
            ContentHash::of(&text),
            Language::Java,
            Default::default(),
        );
        db.insert_file(id, file);
        expected.push((file, text));
    }
    let mut twins = None;
    for (index, (file, text)) in expected.iter().enumerate().rev() {
        let copy = tmp.path().join(format!("Copy{index}.java"));
        assert!(analyzed_file(&mut db, &mut vfs, &mut twins, &copy, Language::Java, text) == *file);
    }
    let unique = tmp.path().join("Outside.java");
    let text = "class Outside {}";
    let outside = analyzed_file(&mut db, &mut vfs, &mut twins, &unique, Language::Java, text);
    assert!(
        analyzed_file(
            &mut db,
            &mut vfs,
            &mut twins,
            &tmp.path().join("OutsideCopy.java"),
            Language::Java,
            text
        ) == outside
    );
    // Different language with identical content must not reuse the Java file.
    let kt_copy = tmp.path().join("OutsideCopy.kt");
    let kt_file = analyzed_file(
        &mut db,
        &mut vfs,
        &mut twins,
        &kt_copy,
        Language::Kotlin,
        text,
    );
    assert!(kt_file != outside);
}

#[test]
fn formatter_leaves_java_and_kotlin_untouched_on_capped_analysis() {
    let tmp = tempfile::TempDir::new().unwrap();
    for (name, text) in [
        (
            "A.java",
            "import java.util.Set;\nimport java.util.List;\nclass A{int x;}\n",
        ),
        (
            "A.kt",
            "import kotlin.collections.Set\nimport kotlin.collections.List\nclass A{val x=1}\n",
        ),
    ] {
        let path = tmp.path().join(name);
        std::fs::write(&path, text).unwrap();
        let options = FmtOptions {
            paths: vec![path.clone()],
            organize_imports: true,
            ..Default::default()
        };
        let report = vlie_analysis::DiagnosticReport {
            diagnostics: Arc::from([]),
            partial: false,
            capped: true,
        };
        let outcome =
            run_fmt_with_analysis(&options, std::io::empty(), |_, _| report.clone()).unwrap();
        assert_eq!(outcome.files_checked, 1);
        assert!(outcome.files_changed.is_empty(), "{name}: {outcome:?}");
        assert_eq!(std::fs::read_to_string(path).unwrap(), text);
    }
}

#[test]
fn formatter_leaves_file_untouched_on_a_partial_report() {
    let tmp = tempfile::TempDir::new().unwrap();
    let path = tmp.path().join("A.java");
    let text = "import java.util.Set;\nimport java.util.List;\n\nclass A{int x;}\n";
    std::fs::write(&path, text).unwrap();
    let options = FmtOptions {
        paths: vec![path.clone()],
        organize_imports: true,
        ..Default::default()
    };
    let report = vlie_analysis::DiagnosticReport {
        diagnostics: Arc::from([vlie_diagnostics::Diagnostic::new(
            DiagnosticKind::JInternalError,
            rowan::TextRange::up_to(21.into()),
        )]),
        partial: true,
        capped: false,
    };
    let outcome = run_fmt_with_analysis(&options, std::io::empty(), |_, _| report.clone()).unwrap();
    assert_eq!(outcome.files_checked, 1);
    assert!(outcome.files_changed.is_empty());
    assert_eq!(std::fs::read_to_string(path).unwrap(), text);
}
