// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API contract tests for `Query::Outline`, `Query::Hover`, and
//! `Query::TypeAt` in `vlied-navigation`.

use std::io::Write as _;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

use vlie_core::Language;
use vlie_salsa::{ClasspathInput, JarEntry};
use vlie_test_mocks::TestDb;
use vlied_navigation::navigation::{
    Answer, Declaration, Location, Omitted, Query, Request, Row, answer,
};

const ROOT: &str = "/work/project";

fn outline_request(path: impl Into<PathBuf>, limit: Option<usize>) -> Request {
    Request {
        query: Query::Outline { path: path.into() },
        limit: limit.and_then(NonZeroUsize::new),
    }
}

fn hover_request(target: &str) -> Request {
    Request {
        query: Query::Hover {
            target: target.to_owned(),
        },
        limit: None,
    }
}

fn type_at_request(target: &str) -> Request {
    Request {
        query: Query::TypeAt {
            target: target.to_owned(),
        },
        limit: None,
    }
}

fn declarations_of(answer: &Answer) -> Vec<Declaration> {
    answer
        .rows
        .iter()
        .map(|row| match row {
            Row::Declaration(decl) => decl.clone(),
            other => panic!("expected Row::Declaration, got {other:?}"),
        })
        .collect()
}

fn library_class_bytes(
    internal_name: &str,
    source_file: &str,
    methods: &[(&str, &str)],
) -> Vec<u8> {
    let utf8 = |s: &str| {
        let mut entry = vec![1u8];
        entry.extend((s.len() as u16).to_be_bytes());
        entry.extend(s.as_bytes());
        entry
    };
    let mut pool = vec![
        utf8(internal_name),
        vec![7, 0, 1],
        utf8("java/lang/Object"),
        vec![7, 0, 3],
        utf8("SourceFile"),
        utf8(source_file),
    ];
    for &(method, descriptor) in methods {
        pool.push(utf8(method));
        pool.push(utf8(descriptor));
    }
    let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 61];
    out.extend((pool.len() as u16 + 1).to_be_bytes());
    for entry in &pool {
        out.extend(entry);
    }
    out.extend(0x0421u16.to_be_bytes());
    out.extend([0, 2, 0, 4, 0, 0, 0, 0]);
    out.extend((methods.len() as u16).to_be_bytes());
    for index in (7u16..).step_by(2).take(methods.len()) {
        out.extend(0x0401u16.to_be_bytes());
        out.extend(index.to_be_bytes());
        out.extend((index + 1).to_be_bytes());
        out.extend([0, 0]);
    }
    out.extend([0, 1, 0, 5, 0, 0, 0, 2, 0, 6]);
    out
}

type ClassSpec<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)]);

fn build_jar(dir: &Path, jar_name: &str, classes: &[ClassSpec<'_>]) -> JarEntry {
    let path = dir.join(jar_name);
    let options = zip::write::SimpleFileOptions::default();
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).expect("create jar"));
    for &(internal_name, source_file, methods) in classes {
        zip.start_file(format!("{internal_name}.class"), options)
            .expect("start class entry");
        zip.write_all(&library_class_bytes(internal_name, source_file, methods))
            .expect("write class bytes");
    }
    zip.finish().expect("finish jar");
    let digest = vlie_runtime::hash_classpath_entry_cached(&path).expect("hash jar");
    JarEntry::new(path, *digest.as_bytes())
}

#[test]
fn outline_preserves_preorder_nesting_depths_and_constructors() {
    let java = concat!(
        "package out;\n",
        "public class Outer {\n",
        "    int field;\n",
        "    Outer() {}\n",
        "    static class Inner {\n",
        "        void deep() {}\n",
        "    }\n",
        "    void tail() {}\n",
        "}\n",
    );
    let mut db = TestDb::new();
    db.add_file_at(&format!("{ROOT}/src/Outer.java"), java, Language::Java);
    db.seal_workspace();

    let res = answer(
        db.db(),
        Path::new(ROOT),
        &outline_request("src/Outer.java", None),
    );
    assert_eq!(res.code, 0, "error: {:?}", res.error);
    assert_eq!(res.omitted, Omitted::default());

    let summary: Vec<(&str, &str, Option<usize>)> = res
        .rows
        .iter()
        .map(|row| match row {
            Row::Declaration(d) => (d.name.as_str(), d.kind, d.depth),
            other => panic!("expected Declaration, got {other:?}"),
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            ("Outer", "class", Some(0)),
            ("field", "field", Some(1)),
            ("Outer", "constructor", Some(1)),
            ("Inner", "class", Some(1)),
            ("deep", "method", Some(2)),
            ("tail", "method", Some(1)),
        ]
    );

    // Every declaration carries the relative path and a canonical target.
    for decl in declarations_of(&res) {
        assert_eq!(decl.path, "src/Outer.java");
        assert!(decl.target.is_some(), "missing target on {decl:?}");
    }
}

#[test]
fn outline_limit_counts_skipped_descendants_and_sets_omitted_files_to_one() {
    let java = concat!(
        "package out;\n",
        "public class Outer {\n",
        "    static class Inner {\n",
        "        void a() {}\n",
        "        void b() {}\n",
        "    }\n",
        "    void c() {}\n",
        "}\n",
    );
    let mut db = TestDb::new();
    db.add_file_at(&format!("{ROOT}/src/Outer.java"), java, Language::Java);
    db.seal_workspace();

    // Total declarations = 5: Outer, Inner, a, b, c.
    let full = answer(
        db.db(),
        Path::new(ROOT),
        &outline_request("src/Outer.java", None),
    );
    assert_eq!(full.rows.len(), 5);
    assert_eq!(full.omitted, Omitted::default());

    // Limit=1 stops at Outer, yet still counts Inner, a, b, c -> 4 omitted in 1 file.
    let cut = answer(
        db.db(),
        Path::new(ROOT),
        &outline_request("src/Outer.java", Some(1)),
    );
    assert_eq!(cut.code, 0);
    assert_eq!(cut.rows.len(), 1);
    assert_eq!(
        cut.omitted,
        Omitted {
            results: 4,
            files: 1
        }
    );

    // Limit=2 stops at Inner, omits a, b, c -> 3 omitted in 1 file.
    let cut2 = answer(
        db.db(),
        Path::new(ROOT),
        &outline_request("src/Outer.java", Some(2)),
    );
    assert_eq!(cut2.code, 0);
    assert_eq!(cut2.rows.len(), 2);
    assert_eq!(
        cut2.omitted,
        Omitted {
            results: 3,
            files: 1
        }
    );
}

#[test]
fn outline_normalizes_dot_paths_handles_empty_and_missing_files_and_symlinks() {
    let mut db = TestDb::new();
    db.add_file_at(
        &format!("{ROOT}/src/Dot.java"),
        "package d;\npublic class Dot {}\n",
        Language::Java,
    );
    db.add_file_at(
        &format!("{ROOT}/src/Empty.java"),
        "// only a comment\n",
        Language::Java,
    );
    db.seal_workspace();

    // Relative `./` and under-root `{ROOT}/./` both normalize to the DB path.
    for spelling in [
        "src/Dot.java",
        "./src/Dot.java",
        "/work/project/src/Dot.java",
        "/work/project/./src/Dot.java",
    ] {
        let res = answer(db.db(), Path::new(ROOT), &outline_request(spelling, None));
        assert_eq!(res.code, 0, "spelling={spelling}, error={:?}", res.error);
        let decls = declarations_of(&res);
        assert_eq!(decls.len(), 1, "spelling={spelling}");
        assert_eq!(decls[0].name, "Dot");
        assert_eq!(decls[0].path, "src/Dot.java");
    }

    // Empty file has exit code 0 and zero rows.
    let empty = answer(
        db.db(),
        Path::new(ROOT),
        &outline_request("src/Empty.java", None),
    );
    assert_eq!(empty.code, 0);
    assert!(empty.rows.is_empty());
    assert_eq!(empty.omitted, Omitted::default());

    // Missing file returns exit code 3 with the contract message.
    let missing = answer(
        db.db(),
        Path::new(ROOT),
        &outline_request("src/Missing.java", None),
    );
    assert_eq!(missing.code, 3);
    assert_eq!(
        missing.error.as_deref(),
        Some("no source file of the workspace at this path")
    );
    assert!(missing.rows.is_empty());

    // On Unix, test the canonical-path fallback in `outline` via a symlink.
    #[cfg(unix)]
    {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = vlie_vfs::Vfs::canonical_path(dir.path());
        let real_dir = root.join("real");
        std::fs::create_dir_all(&real_dir).expect("create real");
        let real_file = real_dir.join("Real.java");
        let text = "package s;\npublic class Real {}\n";
        std::fs::write(&real_file, text).expect("write Real.java");
        let link_file = root.join("Alias.java");
        std::os::unix::fs::symlink(&real_file, &link_file).expect("create symlink");

        let mut sym_db = TestDb::new();
        sym_db.add_file_at(&vlie_core::logical_path(&real_file), text, Language::Java);
        sym_db.seal_workspace();

        let sym_res = answer(sym_db.db(), &root, &outline_request("Alias.java", None));
        assert_eq!(sym_res.code, 0, "error: {:?}", sym_res.error);
        let decls = declarations_of(&sym_res);
        assert_eq!(decls.len(), 1);
        assert_eq!(decls[0].name, "Real");
        assert_eq!(decls[0].path, "real/Real.java");
    }
}

#[test]
fn outline_json_omits_none_target_and_depth_fields() {
    let kotlin = concat!(
        "package kt\n",
        "class Box {\n",
        "    companion object {\n",
        "        val v: Int = 1\n",
        "    }\n",
        "}\n",
    );
    let mut db = TestDb::new();
    db.add_file_at(&format!("{ROOT}/src/Box.kt"), kotlin, Language::Kotlin);
    db.seal_workspace();

    let res = answer(
        db.db(),
        Path::new(ROOT),
        &outline_request("src/Box.kt", None),
    );
    assert_eq!(res.code, 0, "error: {:?}", res.error);
    let decls = declarations_of(&res);
    assert!(decls.iter().any(|d| d.name == "Box" && d.depth == Some(0)));
    assert!(decls.iter().any(|d| d.name == "v" && d.kind == "property"));

    // Check serde skip_serializing_if on Declaration with None fields.
    let without_optionals = Row::Declaration(Declaration {
        path: "src/Box.kt".to_owned(),
        line: 1,
        column: 1,
        kind: "object",
        name: "Companion".to_owned(),
        target: None,
        depth: None,
    });
    let value = serde_json::to_value(&without_optionals).expect("serialize declaration");
    assert!(value.get("target").is_none(), "{value}");
    assert!(value.get("depth").is_none(), "{value}");

    let with_optionals = Row::Declaration(Declaration {
        path: "src/Box.kt".to_owned(),
        line: 2,
        column: 7,
        kind: "class",
        name: "Box".to_owned(),
        target: Some("kt.Box".to_owned()),
        depth: Some(0),
    });
    let value_full = serde_json::to_value(&with_optionals).expect("serialize declaration");
    assert_eq!(value_full["target"], "kt.Box");
    assert_eq!(value_full["depth"], 0);
}

#[test]
fn hover_covers_position_name_unnamed_companion_library_and_errors() {
    let jar_dir = tempfile::tempdir().expect("tempdir");
    let jar = build_jar(
        jar_dir.path(),
        "hover.jar",
        &[("ext/Api", "Api.java", &[("ping", "()I")])],
    );

    let mut db = TestDb::new();
    db.add_file_at(
        &format!("{ROOT}/src/Service.java"),
        concat!(
            "package hv;\n",
            "/** Service doc. */\n",
            "public class Service {\n",
            "    public int answer() { return 42; }\n",
            "}\n",
        ),
        Language::Java,
    );
    db.add_file_at(
        &format!("{ROOT}/src/Holder.kt"),
        concat!(
            "package hv\n",
            "class Holder {\n",
            "    companion object {\n",
            "        val tag: String = \"ok\"\n",
            "    }\n",
            "}\n",
        ),
        Language::Kotlin,
    );
    db.add_file_at(
        &format!("{ROOT}/src/a/Clash.java"),
        "package a;\npublic class Clash {}\n",
        Language::Java,
    );
    db.add_file_at(
        &format!("{ROOT}/src/b/Clash.java"),
        "package b;\npublic class Clash {}\n",
        Language::Java,
    );
    db.seal_workspace();
    let cp = ClasspathInput::new(db.db(), vec![jar].into());
    db.db_mut().set_classpath(cp);

    // 1. Hover by position on Java class name (relative and under-root `./` paths).
    for target in [
        "src/Service.java:3:14",
        "/work/project/./src/Service.java:3:14",
    ] {
        let res = answer(db.db(), Path::new(ROOT), &hover_request(target));
        assert_eq!(res.code, 0, "target={target}, error={:?}", res.error);
        match res.rows.as_slice() {
            [Row::Hover { markdown, text }] => {
                assert!(markdown.contains("Service"), "{markdown}");
                assert!(text.contains("Service"), "{text}");
            }
            other => panic!("expected one Hover row for {target}, got {other:?}"),
        }
    }

    // 2. Hover by qualified name on workspace Java method.
    let by_name = answer(
        db.db(),
        Path::new(ROOT),
        &hover_request("hv.Service#answer()"),
    );
    assert_eq!(by_name.code, 0, "error: {:?}", by_name.error);
    match by_name.rows.as_slice() {
        [Row::Hover { markdown, text }] => {
            assert!(markdown.contains("answer"), "{markdown}");
            assert!(text.contains("answer"), "{text}");
        }
        other => panic!("expected one Hover row, got {other:?}"),
    }

    // 3. Hover on unnamed Kotlin `companion` keyword exercises the
    //    `declaration_at_position` fallback when normal `hover` returns `None`.
    let companion = answer(
        db.db(),
        Path::new(ROOT),
        &hover_request("src/Holder.kt:3:5"),
    );
    assert_eq!(companion.code, 0, "error: {:?}", companion.error);
    match companion.rows.as_slice() {
        [Row::Hover { markdown, text }] => {
            assert!(
                markdown.contains("Companion") || markdown.contains("companion"),
                "{markdown}"
            );
            assert!(!text.is_empty());
        }
        other => panic!("expected one Hover row on companion keyword, got {other:?}"),
    }

    // 4. Hover on library declaration by name.
    let lib_hover = answer(db.db(), Path::new(ROOT), &hover_request("ext.Api#ping()"));
    assert_eq!(lib_hover.code, 0, "error: {:?}", lib_hover.error);
    match lib_hover.rows.as_slice() {
        [Row::Hover { markdown, .. }] => {
            assert!(markdown.contains("ping"), "{markdown}");
        }
        other => panic!("expected one Hover row on library method, got {other:?}"),
    }

    // 5. Hover on comment/whitespace position returns exit code 3 (NotFound).
    let blank = answer(
        db.db(),
        Path::new(ROOT),
        &hover_request("src/Service.java:2:1"),
    );
    assert_eq!(blank.code, 3);
    assert!(blank.error.is_some());
    assert!(blank.rows.is_empty());

    // 6. Hover on ambiguous name returns exit code 2 with candidate locations.
    let ambig = answer(db.db(), Path::new(ROOT), &hover_request("Clash"));
    assert_eq!(ambig.code, 2);
    assert_eq!(ambig.error.as_deref(), Some("ambiguous declaration target"));
    assert_eq!(ambig.rows.len(), 2);
    assert!(
        ambig
            .rows
            .iter()
            .all(|r| matches!(r, Row::Location(Location { .. })))
    );

    // 7. Hover on malformed position or unknown symbol returns expected exit codes.
    let invalid = answer(
        db.db(),
        Path::new(ROOT),
        &hover_request("src/Service.java:0:1"),
    );
    assert_eq!(invalid.code, 2);
    assert!(invalid.rows.is_empty());

    let missing = answer(db.db(), Path::new(ROOT), &hover_request("NoSuchType"));
    assert_eq!(missing.code, 3);
    assert!(missing.rows.is_empty());
}

#[test]
fn type_at_renders_java_kotlin_library_fallback_and_error_cases() {
    let jar_dir = tempfile::tempdir().expect("tempdir");
    let jar = build_jar(
        jar_dir.path(),
        "types.jar",
        &[("ext/Boxed", "Boxed.java", &[("count", "()I")])],
    );

    let mut db = TestDb::new();
    db.add_file_at(
        &format!("{ROOT}/src/Sample.java"),
        concat!(
            "package ty;\n",
            "public class Sample {\n",
            "    int count = 7;\n",
            "    int read() {\n",
            "        int local = count;\n",
            "        return local;\n",
            "    }\n",
            "}\n",
        ),
        Language::Java,
    );
    db.add_file_at(
        &format!("{ROOT}/src/KtSample.kt"),
        concat!(
            "package ty\n",
            "class KtSample {\n",
            "    val number: Int = 1\n",
            "    fun read(): Int {\n",
            "        val local = number\n",
            "        return local\n",
            "    }\n",
            "    companion object {\n",
            "        val flag: Boolean = true\n",
            "    }\n",
            "}\n",
        ),
        Language::Kotlin,
    );
    db.add_file_at(
        &format!("{ROOT}/src/a/Same.java"),
        "package a;\npublic class Same {}\n",
        Language::Java,
    );
    db.add_file_at(
        &format!("{ROOT}/src/b/Same.java"),
        "package b;\npublic class Same {}\n",
        Language::Java,
    );
    db.seal_workspace();
    let cp = ClasspathInput::new(db.db(), vec![jar].into());
    db.db_mut().set_classpath(cp);

    // 1. Java expression position -> Java primitive spelling `int`.
    let java_pos = answer(
        db.db(),
        Path::new(ROOT),
        &type_at_request("src/Sample.java:6:16"),
    );
    assert_eq!(java_pos.code, 0, "error: {:?}", java_pos.error);
    assert_eq!(
        java_pos.rows,
        vec![Row::Type {
            ty: "int".to_owned()
        }]
    );

    // 2. Java declaration by name (and via `/work/project/./` position).
    let java_field = answer(
        db.db(),
        Path::new(ROOT),
        &type_at_request("ty.Sample#count"),
    );
    assert_eq!(java_field.code, 0, "error: {:?}", java_field.error);
    assert_eq!(
        java_field.rows,
        vec![Row::Type {
            ty: "int".to_owned()
        }]
    );

    let java_dot = answer(
        db.db(),
        Path::new(ROOT),
        &type_at_request("/work/project/./src/Sample.java:6:16"),
    );
    assert_eq!(java_dot.code, 0, "error: {:?}", java_dot.error);
    assert_eq!(
        java_dot.rows,
        vec![Row::Type {
            ty: "int".to_owned()
        }]
    );

    // 3. Kotlin expression position -> Kotlin type spelling `kotlin.Int`.
    let kt_pos = answer(
        db.db(),
        Path::new(ROOT),
        &type_at_request("src/KtSample.kt:6:16"),
    );
    assert_eq!(kt_pos.code, 0, "error: {:?}", kt_pos.error);
    assert_eq!(
        kt_pos.rows,
        vec![Row::Type {
            ty: "kotlin.Int".to_owned()
        }]
    );

    // 4. Kotlin declaration by name -> Kotlin spelling `Int`.
    let kt_prop = answer(
        db.db(),
        Path::new(ROOT),
        &type_at_request("ty.KtSample#number"),
    );
    assert_eq!(kt_prop.code, 0, "error: {:?}", kt_prop.error);
    assert_eq!(
        kt_prop.rows,
        vec![Row::Type {
            ty: "Int".to_owned()
        }]
    );

    // 5. Kotlin unnamed companion keyword falls back to `declaration_at_position`
    //    -> `declaration_type` with Kotlin language formatting.
    let kt_comp = answer(
        db.db(),
        Path::new(ROOT),
        &type_at_request("src/KtSample.kt:8:5"),
    );
    assert_eq!(kt_comp.code, 0, "error: {:?}", kt_comp.error);
    match kt_comp.rows.as_slice() {
        [Row::Type { ty }] => assert!(ty.contains("Companion"), "{ty}"),
        other => panic!("expected one Type row for companion, got {other:?}"),
    }

    // 6. Library declaration by name uses `Destination::Library` language.
    let lib_ty = answer(
        db.db(),
        Path::new(ROOT),
        &type_at_request("ext.Boxed#count()"),
    );
    assert_eq!(lib_ty.code, 0, "error: {:?}", lib_ty.error);
    match lib_ty.rows.as_slice() {
        [Row::Type { ty }] => assert!(ty.contains("int"), "{ty}"),
        other => panic!("expected one Type row for library method, got {other:?}"),
    }

    // 7. Position on empty/comment spot with no expression or declaration -> code 3.
    let none_pos = answer(
        db.db(),
        Path::new(ROOT),
        &type_at_request("src/Sample.java:1:1"),
    );
    assert_eq!(none_pos.code, 3);
    assert!(none_pos.error.is_some());
    assert!(none_pos.rows.is_empty());

    // 8. Ambiguous, invalid, and missing targets match contract exit codes.
    let ambig = answer(db.db(), Path::new(ROOT), &type_at_request("Same"));
    assert_eq!(ambig.code, 2);
    assert_eq!(ambig.error.as_deref(), Some("ambiguous declaration target"));
    assert_eq!(ambig.rows.len(), 2);

    let invalid = answer(
        db.db(),
        Path::new(ROOT),
        &type_at_request("src/Sample.java:0:1"),
    );
    assert_eq!(invalid.code, 2);
    assert!(invalid.rows.is_empty());

    let missing = answer(db.db(), Path::new(ROOT), &type_at_request("UnknownType"));
    assert_eq!(missing.code, 3);
    assert!(missing.rows.is_empty());
}
