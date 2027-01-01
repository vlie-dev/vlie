// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;
use vlied_format::{FmtError, FmtOptions, run_fmt, write_unified_diff};

/// REQ-8661: formatting over an incomplete model says what it lacks.
#[test]
fn an_incomplete_model_is_returned_as_a_warning() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    std::fs::create_dir(root.join(".vlie")).unwrap();
    std::fs::write(
        root.join(".vlie/project.json"),
        r#"{"version":2,"modules":[],"failed_builds":[{"path":".",
            "error":"module :app: 1 unresolved","unresolved_only":true}]}"#,
    )
    .unwrap();
    let file = root.join("A.java");
    std::fs::write(&file, "class A {}\n").unwrap();
    let options = FmtOptions {
        paths: vec![file],
        ..FmtOptions::default()
    };
    let outcome = run_fmt(&options, std::io::empty()).unwrap();
    assert_eq!(outcome.warnings.len(), 1, "{:?}", outcome.warnings);
    assert!(outcome.warnings[0].contains("module :app: 1 unresolved"));
}

#[test]
fn binary_and_invalid_sources_are_rejected_without_writing() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("A.java");
    let opts = FmtOptions {
        paths: vec![file.clone()],
        ..FmtOptions::default()
    };
    for bytes in [b"class\0A{}".as_slice(), b"class A{}\xff"] {
        std::fs::write(&file, bytes).unwrap();
        let result = run_fmt(&opts, std::io::empty());
        assert_eq!(std::fs::read(&file).unwrap(), bytes);
        assert!(matches!(result, Err(FmtError::Io { .. })), "{result:?}");
    }
}

#[test]
fn quoted_globs_respect_ignores_and_deduplicate_explicit_targets() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir(root.join("sub")).unwrap();
    std::fs::create_dir(root.join("build")).unwrap();
    std::fs::write(root.join(".gitignore"), "Ignored.java\n").unwrap();
    for name in [
        "A.java",
        "sub/B.java",
        "Ignored.java",
        "build/Out.java",
        "C.kt",
    ] {
        std::fs::write(root.join(name), "class T{}").unwrap();
    }
    let opts = FmtOptions {
        paths: vec![
            root.join("*.java"),
            root.join("**/*.java"),
            root.join("A.java"),
        ],
        check: true,
        ..FmtOptions::default()
    };
    let out = run_fmt(&opts, std::io::empty()).unwrap();
    assert_eq!(out.exit_code, 1);
    assert_eq!(out.files_checked, 2);
    assert_eq!(
        out.files_changed,
        [root.join("A.java"), root.join("sub/B.java")]
    );
}

#[test]
fn stdin_read_failure_keeps_the_cause_out_of_the_context() {
    let options = FmtOptions {
        stdin: true,
        language: Some("java".to_owned()),
        ..FmtOptions::default()
    };
    let error = run_fmt(&options, &[0xff][..]).unwrap_err();
    let FmtError::Io { path, source } = &error else {
        panic!("expected an I/O failure, got {error:?}");
    };
    assert_eq!(path, "<stdin>");
    assert_eq!(source.kind(), std::io::ErrorKind::InvalidData);
    assert!(!error.to_string().contains(&source.to_string()), "{error}");
}

#[test]
fn unified_diff_reports_only_changed_hunk() {
    let mut out = String::new();
    write_unified_diff(
        &mut out,
        "A.java",
        "class A {\n    int x=1;\n}\n",
        "class A {\n    int x = 1;\n}\n",
    );
    assert!(out.contains("--- A.java\n+++ A.java\n"), "{out}");
    assert!(out.contains("-    int x=1;\n+    int x = 1;\n"), "{out}");
}

#[test]
fn stdin_formatting_supports_java_and_kotlin_and_rejects_bad_usage() {
    let opts = FmtOptions {
        stdin: true,
        language: Some("java".to_owned()),
        ..FmtOptions::default()
    };
    let out = run_fmt(&opts, "class A{int x=1;}\n".as_bytes()).unwrap();
    assert_eq!(out.exit_code, 0);
    assert_eq!(out.stdout, "class A {\n    int x = 1;\n}\n");

    let check_opts = FmtOptions {
        stdin: true,
        check: true,
        language: Some("kotlin".to_owned()),
        ..FmtOptions::default()
    };
    let unformatted = run_fmt(&check_opts, "class K{val x=1}\n".as_bytes()).unwrap();
    assert_eq!(unformatted.exit_code, 1);

    let missing_lang = FmtOptions {
        stdin: true,
        ..FmtOptions::default()
    };
    assert!(matches!(
        run_fmt(&missing_lang, &[][..]),
        Err(FmtError::Usage(_))
    ));
}

#[test]
fn stdin_whitespace_options_follow_project_configuration() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join(".vlie.toml");
    std::fs::write(&config, "[format]\ntrim_trailing_whitespace = false\ninsert_final_newline = false\ntrim_final_newlines = false").unwrap();
    for language in ["java", "kotlin"] {
        let options = FmtOptions {
            stdin: true,
            language: Some(language.to_owned()),
            config: Some(config.clone()),
            ..FmtOptions::default()
        };
        for (source, expected) in [
            ("class  A {}  ", "class A {}  "),
            ("class  A {}  \n\n", "class A {}  \n\n"),
        ] {
            let out = run_fmt(&options, source.as_bytes()).unwrap();
            assert_eq!(out.stdout, expected);
        }
    }
}

#[test]
fn stdin_filepath_names_the_language_and_rejects_bad_usage() {
    let from_path = FmtOptions {
        stdin: true,
        stdin_filepath: Some(PathBuf::from("does/not/exist/K.kt")),
        ..FmtOptions::default()
    };
    let out = run_fmt(&from_path, "class K{val x=1}\n".as_bytes()).unwrap();
    assert_eq!(out.stdout, "class K {\n    val x = 1\n}\n");

    let unknown = FmtOptions {
        stdin_filepath: Some(PathBuf::from("notes.txt")),
        ..from_path
    };
    assert!(matches!(
        run_fmt(&unknown, &[][..]),
        Err(FmtError::Usage(_))
    ));
    let with_language = FmtOptions {
        language: Some("java".to_owned()),
        ..unknown
    };
    let out = run_fmt(&with_language, "class A{}\n".as_bytes()).unwrap();
    assert_eq!(out.stdout, "class A {}\n");

    let without_stdin = FmtOptions {
        stdin_filepath: Some(PathBuf::from("A.java")),
        ..FmtOptions::default()
    };
    assert!(matches!(
        run_fmt(&without_stdin, &[][..]),
        Err(FmtError::Usage(_))
    ));
}

#[test]
fn stdin_module_descriptor_formats_as_the_same_file_on_disk() {
    let dir = tempfile::tempdir().unwrap();
    let format = |name: &str, source: &str| {
        let path = dir.path().join(name);
        let stdin = FmtOptions {
            stdin: true,
            stdin_filepath: Some(path.clone()),
            ..FmtOptions::default()
        };
        let printed = run_fmt(&stdin, source.as_bytes()).unwrap();
        std::fs::write(&path, source).unwrap();
        run_fmt(
            &FmtOptions {
                paths: vec![path.clone()],
                ..FmtOptions::default()
            },
            std::io::empty(),
        )
        .unwrap();
        let disk = std::fs::read_to_string(&path).unwrap();
        assert_eq!(printed.stdout, disk, "{name}: {source}");
        disk
    };

    for source in [
        "module m{requires transitive a;exports b to c,d;\
         uses a.Service;provides a.Service with b.Impl;}",
        "@Deprecated open module m{requires transitive a;exports b to c,d;}",
    ] {
        let disk = format("module-info.java", source);
        assert!(disk.contains("requires transitive a;"), "{disk}");
        assert!(disk.contains("exports b to c, d;"), "{disk}");
    }

    // Without a module declaration the descriptor parser falls back
    // to the ordinary compilation-unit body.
    let source = "class NotAModule{int field;}";
    assert_eq!(
        format("module-info.java", source),
        format("NotAModule.java", source)
    );

    // After a module declaration, descriptor recovery keeps trailing
    // tokens verbatim. Ordinary compilation-unit parsing reads the
    // class as a declaration and formats it.
    let source = "module m{requires a;}class X{int a;}";
    let descriptor = format("module-info.java", source);
    assert!(descriptor.contains("class X{int a;}"), "{descriptor}");
    let ordinary = format("X.java", source);
    assert!(ordinary.contains("class X {"), "{ordinary}");
    assert!(!ordinary.contains("class X{int a;}"), "{ordinary}");
}

#[test]
fn stdin_language_flag_overrides_the_path_extension() {
    let dir = tempfile::TempDir::new().unwrap();
    std::fs::create_dir(dir.path().join("other")).unwrap();
    std::fs::write(
        dir.path().join("other/.vlie.toml"),
        "[format.java]\nindent_width = 2\n[format.kotlin]\nindent_width = 3\n",
    )
    .unwrap();
    let options = FmtOptions {
        stdin: true,
        language: Some("java".to_owned()),
        stdin_filepath: Some(dir.path().join("other/A.kt")),
        ..FmtOptions::default()
    };
    let out = run_fmt(&options, "class A{int x;}\n".as_bytes()).unwrap();
    assert_eq!(out.stdout, "class A {\n  int x;\n}\n");
}

#[test]
fn organizing_imports_leaves_malformed_source_untouched() {
    let tmp = tempfile::TempDir::new().unwrap();
    for (name, text) in [
        (
            "A.java",
            "import java.util.List;\nclass A{int x; void f( { }}\n",
        ),
        (
            "A.kt",
            "import kotlin.collections.List\nclass A{val x=1; fun f( { }}\n",
        ),
    ] {
        let path = tmp.path().join(name);
        std::fs::write(&path, text).unwrap();
        let options = FmtOptions {
            paths: vec![path.clone()],
            organize_imports: true,
            ..Default::default()
        };
        let outcome = run_fmt(&options, std::io::empty()).unwrap();
        assert_eq!(outcome.files_checked, 1);
        assert!(outcome.files_changed.is_empty(), "{outcome:?}");
        assert_eq!(std::fs::read_to_string(path).unwrap(), text);
    }
}

/// A source changed while its formatting is being computed must survive the
/// attempted formatting, even if another file was ready to be rewritten.
#[test]
fn formatting_refuses_a_source_changed_since_it_was_read() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("A.java");
    let sibling = dir.path().join("B.java");
    std::fs::write(&file, "class A{int x;}\n").unwrap();
    std::fs::write(&sibling, "class B{int y;}\n").unwrap();
    let options = FmtOptions {
        paths: vec![dir.path().to_path_buf()],
        organize_imports: true,
        ..Default::default()
    };
    let result = vlied_format::run_fmt_with_analysis(&options, std::io::empty(), |_, _| {
        std::fs::write(&file, "class Edited {}\n").unwrap();
        vlie_analysis::DiagnosticReport::default()
    });
    assert!(
        matches!(
            result,
            Err(FmtError::Write(
                vlie_workspace_writes::write::WriteError::HashMismatch { .. }
            ))
        ),
        "{result:?}"
    );
    assert_eq!(std::fs::read_to_string(file).unwrap(), "class Edited {}\n");
    assert_eq!(
        std::fs::read_to_string(sibling).unwrap(),
        "class B{int y;}\n"
    );
}

#[test]
fn formatting_refuses_a_file_with_an_unsaved_editor_buffer() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("A.java");
    let text = "class A{int x;}\n";
    std::fs::write(&file, text).unwrap();
    let options = FmtOptions {
        paths: vec![file.clone()],
        ..Default::default()
    };
    let result = vlied_format::run_fmt_with_buffers(&options, std::io::empty(), |paths| {
        assert_eq!(paths, std::slice::from_ref(&file));
        Ok(vec![vlie_workspace_writes::write::UnsavedBuffer {
            path: file.clone(),
            session: "editor".to_owned(),
        }])
    });
    assert!(
        matches!(
            result,
            Err(FmtError::Write(
                vlie_workspace_writes::write::WriteError::UnsavedBuffers { .. }
            ))
        ),
        "{result:?}"
    );
    assert_eq!(std::fs::read_to_string(file).unwrap(), text);
}
