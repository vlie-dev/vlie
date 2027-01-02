// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API contract tests for `vlied_navigation::navigation::answer`
//! navigation operations, coordinate mapping, path relativization, limits,
//! and target-resolution error paths.

use std::io::Write as _;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

use vlie::cli::NavigationOperation;
use vlie_core::Language;
use vlie_salsa::{ClasspathInput, JarEntry};
use vlie_test_mocks::TestDb;
use vlied_navigation::navigation::{Answer, Location, Omitted, Query, Request, Row, answer};

const ROOT: &str = "/work/project";

fn nav_request(operation: NavigationOperation, target: &str, limit: Option<usize>) -> Request {
    Request {
        query: Query::Navigate {
            operation,
            target: target.to_owned(),
        },
        limit: limit.and_then(NonZeroUsize::new),
    }
}

fn locations_of(answer: &Answer) -> Vec<Location> {
    answer
        .rows
        .iter()
        .map(|row| match row {
            Row::Location(loc) => loc.clone(),
            other => panic!("expected Row::Location, got {other:?}"),
        })
        .collect()
}

fn single_file_db(rel_path: &str, language: Language, content: &str) -> TestDb {
    let mut db = TestDb::new();
    db.add_file_at(&format!("{ROOT}/{rel_path}"), content, language);
    db.seal_workspace();
    db
}

fn multi_file_db(files: &[(&str, Language, &str)]) -> TestDb {
    let mut db = TestDb::new();
    for &(rel_path, language, content) in files {
        db.add_file_at(&format!("{ROOT}/{rel_path}"), content, language);
    }
    db.seal_workspace();
    db
}

/// Build a minimal valid Java class file with public abstract methods so the
/// library index exposes declarations and overloads for navigation tests.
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
    // public abstract class
    out.extend(0x0421u16.to_be_bytes());
    // this=#2, super=#4, 0 interfaces, 0 fields
    out.extend([0, 2, 0, 4, 0, 0, 0, 0]);
    out.extend((methods.len() as u16).to_be_bytes());
    for index in (7u16..).step_by(2).take(methods.len()) {
        out.extend(0x0401u16.to_be_bytes());
        out.extend(index.to_be_bytes());
        out.extend((index + 1).to_be_bytes());
        out.extend([0, 0]);
    }
    // SourceFile attribute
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
fn scalar_locations_recognize_cr_crlf_and_lf() {
    // Mix CR, CRLF, LF and non-BMP Unicode scalars (emoji) before identifiers
    // in a single Kotlin file; every declaration shares one cached LineIndex.
    let source = "/* α */\r/* 😀 */ class A {\r\n    /* ç */ fun f() {}\n    val x = 1\n}\n";
    let db = single_file_db("src/Source.kt", Language::Kotlin, source);

    let (result, builds) = crate::count_trace_target("vlied_navigation::location_index", || {
        answer(
            db.db(),
            Path::new(ROOT),
            &Request {
                query: Query::Outline {
                    path: PathBuf::from("src/Source.kt"),
                },
                limit: None,
            },
        )
    });

    assert_eq!(result.code, 0, "error: {:?}", result.error);
    assert_eq!(builds, 1);

    let coords: Vec<(String, usize, usize)> = result
        .rows
        .iter()
        .map(|row| match row {
            Row::Declaration(d) => (d.name.clone(), d.line, d.column),
            other => panic!("expected Declaration, got {other:?}"),
        })
        .collect();
    // Line 2 has `/* 😀 */ class A {`: `/* 😀 */ class ` is 14 Unicode scalars -> col 15.
    // Line 3 has `    /* ç */ fun f() {}`: `    /* ç */ fun ` is 16 scalars -> col 17.
    // Line 4 has `    val x = 1`: `    val ` is 8 scalars -> col 9.
    assert_eq!(
        coords,
        vec![
            ("A".to_owned(), 2, 15),
            ("f".to_owned(), 3, 17),
            ("x".to_owned(), 4, 9),
        ]
    );
}

#[test]
fn verbatim_windows_logical_paths_are_relative() {
    let win_root = r"\\?\C:/work/project";
    let file_path = format!("{win_root}/src/A.java");
    let sibling_path = r"\\?\C:/work/project-other/B.java";

    let mut db = TestDb::new();
    db.add_file_at(
        &file_path,
        "package p;\npublic class A {\n    void run() {}\n}\n",
        Language::Java,
    );
    db.add_file_at(
        sibling_path,
        "package q;\npublic class B {\n    p.A field;\n}\n",
        Language::Java,
    );
    db.seal_workspace();

    // Definition inside the verbatim root is rendered relative to root.
    let def = answer(
        db.db(),
        Path::new(win_root),
        &nav_request(NavigationOperation::Definition, "p.A", None),
    );
    assert_eq!(def.code, 0, "error: {:?}", def.error);
    let locs = locations_of(&def);
    assert_eq!(locs.len(), 1);
    assert_eq!(locs[0].path, "src/A.java");
    assert_eq!(locs[0].line, 2);
    assert_eq!(locs[0].column, 14);
    assert_eq!(locs[0].target, "p.A");

    // References span both the verbatim root and a sibling directory sharing a
    // string prefix; the sibling path must NOT be stripped.
    let refs = answer(
        db.db(),
        Path::new(win_root),
        &nav_request(NavigationOperation::References, "p.A", None),
    );
    assert_eq!(refs.code, 0, "error: {:?}", refs.error);
    let ref_locs = locations_of(&refs);
    assert_eq!(ref_locs.len(), 1);
    assert_eq!(ref_locs[0].path, sibling_path);

    // A position target under the verbatim root resolves via relative path too.
    let pos_def = answer(
        db.db(),
        Path::new(win_root),
        &nav_request(NavigationOperation::Definition, "src/A.java:2:14", None),
    );
    assert_eq!(pos_def.code, 0, "error: {:?}", pos_def.error);
    assert_eq!(locations_of(&pos_def), locs);

    // A position target with an unstripped verbatim path also resolves and
    // relativizes the returned location and target.
    let abs_def = answer(
        db.db(),
        Path::new(win_root),
        &nav_request(
            NavigationOperation::Definition,
            &format!("{file_path}:2:14"),
            None,
        ),
    );
    assert_eq!(abs_def.code, 0, "error: {:?}", abs_def.error);
    assert_eq!(locations_of(&abs_def), locs);
}

#[test]
fn location_limit_preserves_prefix_and_counts_distinct_omitted_paths() {
    let mut db = TestDb::new();
    db.add_file_at(
        &format!("{ROOT}/src/Target.java"),
        "package p;\npublic class Target {}\n",
        Language::Java,
    );
    // 6 distinct files, each referencing Target twice (12 references total).
    for file_idx in 0..6 {
        let content = format!(
            "package p;\nclass Use{file_idx} {{\n    Target first;\n    Target second;\n}}\n"
        );
        db.add_file_at(
            &format!("{ROOT}/src/Use{file_idx:02}.java"),
            &content,
            Language::Java,
        );
    }
    db.seal_workspace();

    let all_answer = answer(
        db.db(),
        Path::new(ROOT),
        &nav_request(NavigationOperation::References, "p.Target", None),
    );
    assert_eq!(all_answer.code, 0, "error: {:?}", all_answer.error);
    assert_eq!(all_answer.omitted, Omitted::default());
    let all = locations_of(&all_answer);
    assert_eq!(all.len(), 12);

    // Verify deterministic sorted order by path then line.
    let mut sorted = all.clone();
    sorted.sort();
    assert_eq!(all, sorted);

    for (limit, expected_shown, expected_omitted_files) in [
        (None, 12, 0),
        (Some(20), 12, 0),
        (Some(12), 12, 0),
        (Some(1), 1, 6),
        (Some(2), 2, 5),
        (Some(5), 5, 4),
        (Some(11), 11, 1),
    ] {
        let res = answer(
            db.db(),
            Path::new(ROOT),
            &nav_request(NavigationOperation::References, "p.Target", limit),
        );
        assert_eq!(res.code, 0, "limit={limit:?}");
        assert_eq!(
            res.omitted,
            Omitted {
                results: 12 - expected_shown,
                files: expected_omitted_files,
            },
            "limit={limit:?}"
        );
        assert_eq!(locations_of(&res), all[..expected_shown], "limit={limit:?}");
    }
}

#[test]
fn definition_resolves_java_and_kotlin_targets_and_relative_paths() {
    let db = multi_file_db(&[
        (
            "src/Greeter.java",
            Language::Java,
            "package demo;\npublic class Greeter {\n    public int count;\n    public void hello() {}\n}\n",
        ),
        (
            "src/Helper.kt",
            Language::Kotlin,
            "package demo\nclass Helper {\n    val label: String = \"hi\"\n    fun greet() {}\n}\ntypealias AliasGreeter = Greeter\n",
        ),
    ]);

    for (target, expected_path, expected_line, expected_target) in [
        ("demo.Greeter", "src/Greeter.java", 2, "demo.Greeter"),
        ("Greeter", "src/Greeter.java", 2, "demo.Greeter"),
        (
            "demo.Greeter#count",
            "src/Greeter.java",
            3,
            "demo.Greeter#count",
        ),
        (
            "demo.Greeter#hello()",
            "src/Greeter.java",
            4,
            "demo.Greeter#hello",
        ),
        (
            "src/Greeter.java:2:14",
            "src/Greeter.java",
            2,
            "demo.Greeter",
        ),
        (
            "./src/Greeter.java:2:14",
            "src/Greeter.java",
            2,
            "demo.Greeter",
        ),
        (
            "/work/project/./src/Greeter.java:2:14",
            "src/Greeter.java",
            2,
            "demo.Greeter",
        ),
        ("demo.Helper", "src/Helper.kt", 2, "demo.Helper"),
        ("demo.Helper#label", "src/Helper.kt", 3, "demo.Helper#label"),
        (
            "demo.Helper#greet()",
            "src/Helper.kt",
            4,
            "demo.Helper#greet",
        ),
        ("demo.AliasGreeter", "src/Helper.kt", 6, "demo.AliasGreeter"),
    ] {
        let res = answer(
            db.db(),
            Path::new(ROOT),
            &nav_request(NavigationOperation::Definition, target, None),
        );
        assert_eq!(res.code, 0, "target={target}, error={:?}", res.error);
        let locs = locations_of(&res);
        assert_eq!(locs.len(), 1, "target={target}");
        assert_eq!(locs[0].path, expected_path, "target={target}");
        assert_eq!(locs[0].line, expected_line, "target={target}");
        assert_eq!(locs[0].target, expected_target, "target={target}");
    }
}

#[test]
fn definition_resolves_parent_dir_segments_via_filesystem_canonicalization() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = vlie_vfs::Vfs::canonical_path(dir.path());
    let src_dir = root.join("src");
    std::fs::create_dir_all(&src_dir).expect("create src");
    let file_disk = src_dir.join("Alpha.java");
    let text = "package p;\npublic class Alpha {}\n";
    std::fs::write(&file_disk, text).expect("write Alpha.java");

    let logical = vlie_core::logical_path(&file_disk);
    let mut db = TestDb::new();
    db.add_file_at(&logical, text, Language::Java);
    db.seal_workspace();

    // Relative path with `..` exercises the `up` branch of `Workspace::logical`.
    let res = answer(
        db.db(),
        &root,
        &nav_request(
            NavigationOperation::Definition,
            "src/../src/Alpha.java:2:14",
            None,
        ),
    );
    assert_eq!(res.code, 0, "error: {:?}", res.error);
    let locs = locations_of(&res);
    assert_eq!(locs.len(), 1);
    assert_eq!(locs[0].path, "src/Alpha.java");
    assert_eq!(locs[0].target, "p.Alpha");
}

#[test]
fn type_definition_navigates_workspace_and_library_types() {
    let jar_dir = tempfile::tempdir().expect("tempdir");
    let jar = build_jar(
        jar_dir.path(),
        "lib.jar",
        &[
            ("ext/Widget", "Widget.java", &[]),
            (
                "ext/Factory",
                "Factory.java",
                &[("create", "()Lext/Widget;")],
            ),
        ],
    );

    let mut db = TestDb::new();
    db.add_file_at(
        &format!("{ROOT}/src/Model.java"),
        "package app;\npublic class Model {}\n",
        Language::Java,
    );
    db.add_file_at(
        &format!("{ROOT}/src/Holder.java"),
        "package app;\nimport ext.Widget;\npublic class Holder {\n    Model model;\n    Widget widget;\n    int primitive;\n}\n",
        Language::Java,
    );
    db.seal_workspace();
    let cp = ClasspathInput::new(db.db(), vec![jar].into());
    db.db_mut().set_classpath(cp);

    // Workspace field -> workspace class type definition.
    let ws_res = answer(
        db.db(),
        Path::new(ROOT),
        &nav_request(
            NavigationOperation::TypeDefinition,
            "app.Holder#model",
            None,
        ),
    );
    assert_eq!(ws_res.code, 0, "error: {:?}", ws_res.error);
    let ws_locs = locations_of(&ws_res);
    assert_eq!(ws_locs.len(), 1);
    assert_eq!(ws_locs[0].path, "src/Model.java");
    assert_eq!(ws_locs[0].target, "app.Model");

    // Workspace field with library type -> library document location.
    let lib_field = answer(
        db.db(),
        Path::new(ROOT),
        &nav_request(
            NavigationOperation::TypeDefinition,
            "app.Holder#widget",
            None,
        ),
    );
    assert_eq!(lib_field.code, 0, "error: {:?}", lib_field.error);
    let lib_locs = locations_of(&lib_field);
    assert_eq!(lib_locs.len(), 1);
    assert_eq!(lib_locs[0].target, "ext.Widget");

    // Library method -> library return type via Destination::Library branch.
    let lib_method = answer(
        db.db(),
        Path::new(ROOT),
        &nav_request(
            NavigationOperation::TypeDefinition,
            "ext.Factory#create()",
            None,
        ),
    );
    assert_eq!(lib_method.code, 0, "error: {:?}", lib_method.error);
    let lib_method_locs = locations_of(&lib_method);
    assert_eq!(lib_method_locs.len(), 1);
    assert_eq!(lib_method_locs[0].target, "ext.Widget");

    // Primitive field has no class type definition -> empty rows, exit 0.
    let prim = answer(
        db.db(),
        Path::new(ROOT),
        &nav_request(
            NavigationOperation::TypeDefinition,
            "app.Holder#primitive",
            None,
        ),
    );
    assert_eq!(prim.code, 0, "error: {:?}", prim.error);
    assert!(prim.rows.is_empty());
}

#[test]
fn implementations_subtypes_and_supertypes_cover_inheritance_and_typealiases() {
    let db = multi_file_db(&[
        (
            "src/Base.java",
            Language::Java,
            "package h;\npublic interface Base {\n    void work();\n}\n",
        ),
        (
            "src/Mid.java",
            Language::Java,
            "package h;\npublic abstract class Mid implements Base {}\n",
        ),
        (
            "src/LeafA.java",
            Language::Java,
            "package h;\npublic class LeafA extends Mid {\n    public void work() {}\n}\n",
        ),
        (
            "src/LeafB.java",
            Language::Java,
            "package h;\npublic class LeafB implements Base {\n    public void work() {}\n}\n",
        ),
        (
            "src/Alias.kt",
            Language::Kotlin,
            "package h\ntypealias BaseAlias = Base\n",
        ),
    ]);

    // Implementations of interface Base.
    let impls = answer(
        db.db(),
        Path::new(ROOT),
        &nav_request(NavigationOperation::Implementations, "h.Base", None),
    );
    assert_eq!(impls.code, 0, "error: {:?}", impls.error);
    let impl_targets: Vec<String> = locations_of(&impls).into_iter().map(|l| l.target).collect();
    assert!(
        impl_targets.contains(&"h.LeafA".to_owned()),
        "{impl_targets:?}"
    );
    assert!(
        impl_targets.contains(&"h.LeafB".to_owned()),
        "{impl_targets:?}"
    );

    // Implementations through Kotlin typealias expand via `expanded_type`.
    let alias_impls = answer(
        db.db(),
        Path::new(ROOT),
        &nav_request(NavigationOperation::Implementations, "h.BaseAlias", None),
    );
    assert_eq!(alias_impls.code, 0, "error: {:?}", alias_impls.error);
    assert_eq!(locations_of(&alias_impls), locations_of(&impls));

    // Subtypes of Base and BaseAlias.
    let subtypes = answer(
        db.db(),
        Path::new(ROOT),
        &nav_request(NavigationOperation::Subtypes, "h.Base", None),
    );
    assert_eq!(subtypes.code, 0, "error: {:?}", subtypes.error);
    let sub_targets: Vec<String> = locations_of(&subtypes)
        .into_iter()
        .map(|l| l.target)
        .collect();
    assert!(sub_targets.contains(&"h.Mid".to_owned()), "{sub_targets:?}");
    assert!(
        sub_targets.contains(&"h.LeafB".to_owned()),
        "{sub_targets:?}"
    );

    let alias_subtypes = answer(
        db.db(),
        Path::new(ROOT),
        &nav_request(NavigationOperation::Subtypes, "h.BaseAlias", None),
    );
    assert_eq!(alias_subtypes.code, 0);
    assert_eq!(locations_of(&alias_subtypes), locations_of(&subtypes));

    // Supertypes of LeafA include Mid.
    let supertypes = answer(
        db.db(),
        Path::new(ROOT),
        &nav_request(NavigationOperation::Supertypes, "h.LeafA", None),
    );
    assert_eq!(supertypes.code, 0, "error: {:?}", supertypes.error);
    let super_targets: Vec<String> = locations_of(&supertypes)
        .into_iter()
        .map(|l| l.target)
        .collect();
    assert!(
        super_targets.contains(&"h.Mid".to_owned()),
        "{super_targets:?}"
    );

    // Non-type declaration (method) yields empty subtypes/supertypes with code 0.
    for op in [
        NavigationOperation::Subtypes,
        NavigationOperation::Supertypes,
    ] {
        let non_type = answer(
            db.db(),
            Path::new(ROOT),
            &nav_request(op, "h.Base#work()", None),
        );
        assert_eq!(non_type.code, 0);
        assert!(non_type.rows.is_empty());
    }
}

#[test]
fn incoming_and_outgoing_calls_report_sorted_callers_and_callees() {
    let db = multi_file_db(&[
        (
            "src/Calls.java",
            Language::Java,
            concat!(
                "package c;\n",
                "public class Calls {\n",
                "    void entry() { mid(); }\n",
                "    void mid() { leaf(); }\n",
                "    void leaf() {}\n",
                "}\n",
            ),
        ),
        (
            "src/OtherCaller.java",
            Language::Java,
            concat!(
                "package c;\n",
                "public class OtherCaller {\n",
                "    void trigger(Calls calls) { calls.mid(); }\n",
                "}\n",
            ),
        ),
    ]);

    let incoming = answer(
        db.db(),
        Path::new(ROOT),
        &nav_request(NavigationOperation::IncomingCalls, "c.Calls#mid()", None),
    );
    assert_eq!(incoming.code, 0, "error: {:?}", incoming.error);
    let caller_targets: Vec<String> = locations_of(&incoming)
        .into_iter()
        .map(|l| l.target)
        .collect();
    assert_eq!(
        caller_targets,
        vec![
            "c.Calls#entry".to_owned(),
            "c.OtherCaller#trigger".to_owned(),
        ]
    );

    let outgoing = answer(
        db.db(),
        Path::new(ROOT),
        &nav_request(NavigationOperation::OutgoingCalls, "c.Calls#mid()", None),
    );
    assert_eq!(outgoing.code, 0, "error: {:?}", outgoing.error);
    let callee_targets: Vec<String> = locations_of(&outgoing)
        .into_iter()
        .map(|l| l.target)
        .collect();
    assert_eq!(callee_targets, vec!["c.Calls#leaf".to_owned()]);

    // Leaf has no outgoing calls; entry has no incoming calls.
    let no_out = answer(
        db.db(),
        Path::new(ROOT),
        &nav_request(NavigationOperation::OutgoingCalls, "c.Calls#leaf()", None),
    );
    assert_eq!(no_out.code, 0);
    assert!(no_out.rows.is_empty());

    let no_in = answer(
        db.db(),
        Path::new(ROOT),
        &nav_request(NavigationOperation::IncomingCalls, "c.Calls#entry()", None),
    );
    assert_eq!(no_in.code, 0);
    assert!(no_in.rows.is_empty());
}

#[test]
fn ambiguous_not_found_and_invalid_targets_return_contract_exit_codes() {
    let db = multi_file_db(&[
        (
            "src/a/Dup.java",
            Language::Java,
            "package a;\npublic class Dup {}\n",
        ),
        (
            "src/b/Dup.java",
            Language::Java,
            "package b;\npublic class Dup {}\n",
        ),
        (
            "src/c/Dup.java",
            Language::Java,
            "package c;\npublic class Dup {}\n",
        ),
    ]);

    // Ambiguous target returns exit 2, sorted candidate rows, and ignores `limit`.
    let ambig = answer(
        db.db(),
        Path::new(ROOT),
        &nav_request(NavigationOperation::Definition, "Dup", Some(1)),
    );
    assert_eq!(ambig.code, 2);
    assert_eq!(ambig.error.as_deref(), Some("ambiguous declaration target"));
    assert_eq!(ambig.omitted, Omitted::default());
    let candidates = locations_of(&ambig);
    assert_eq!(candidates.len(), 3);
    let paths: Vec<&str> = candidates.iter().map(|c| c.path.as_str()).collect();
    assert_eq!(
        paths,
        vec!["src/a/Dup.java", "src/b/Dup.java", "src/c/Dup.java"]
    );
    let targets: Vec<&str> = candidates.iter().map(|c| c.target.as_str()).collect();
    assert_eq!(targets, vec!["a.Dup", "b.Dup", "c.Dup"]);

    // Missing target returns exit 3 and empty rows.
    for missing in [
        "NoSuchSymbol",
        "a.Missing",
        "src/a/Dup.java:99:1",
        "src/NoFile.java:1:1",
    ] {
        let res = answer(
            db.db(),
            Path::new(ROOT),
            &nav_request(NavigationOperation::Definition, missing, None),
        );
        assert_eq!(res.code, 3, "target={missing}, error={:?}", res.error);
        assert!(res.error.is_some(), "target={missing}");
        assert!(res.rows.is_empty(), "target={missing}");
    }

    // Malformed targets return exit 2 and empty rows.
    for invalid in [
        "",
        "   ",
        "src/a/Dup.java::",
        "::Dup",
        "src/a/Dup.java:0:1",
        "src/a/Dup.java:abc:1",
    ] {
        let res = answer(
            db.db(),
            Path::new(ROOT),
            &nav_request(NavigationOperation::Definition, invalid, None),
        );
        assert_eq!(res.code, 2, "target={invalid:?}, error={:?}", res.error);
        assert!(res.error.is_some(), "target={invalid:?}");
        assert!(res.rows.is_empty(), "target={invalid:?}");
    }
}

#[test]
fn references_exclude_declaration_and_deduplicate_locations() {
    let db = multi_file_db(&[
        (
            "src/Item.java",
            Language::Java,
            "package r;\npublic class Item {\n    public static int VALUE = 1;\n}\n",
        ),
        (
            "src/Reader.java",
            Language::Java,
            "package r;\nclass Reader {\n    int read() { return Item.VALUE + Item.VALUE; }\n}\n",
        ),
    ]);

    let res = answer(
        db.db(),
        Path::new(ROOT),
        &nav_request(NavigationOperation::References, "r.Item#VALUE", None),
    );
    assert_eq!(res.code, 0, "error: {:?}", res.error);
    let locs = locations_of(&res);
    assert_eq!(locs.len(), 2);
    assert!(
        locs.iter()
            .all(|l| l.path == "src/Reader.java" && l.line == 3)
    );
    assert!(locs[0].column < locs[1].column);
}

#[test]
fn row_json_serialization_matches_untagged_schema() {
    let loc = Row::Location(Location {
        path: "src/A.java".to_owned(),
        line: 2,
        column: 5,
        target: "p.A".to_owned(),
    });
    let loc_json = serde_json::to_value(&loc).expect("serialize location");
    assert_eq!(
        loc_json,
        serde_json::json!({
            "path": "src/A.java",
            "line": 2,
            "column": 5,
            "target": "p.A"
        })
    );

    let hover = Row::Hover {
        markdown: "```java\nclass A\n```".to_owned(),
        text: "class A".to_owned(),
    };
    let hover_json = serde_json::to_value(&hover).expect("serialize hover");
    assert_eq!(
        hover_json,
        serde_json::json!({
            "markdown": "```java\nclass A\n```"
        })
    );

    let ty = Row::Type {
        ty: "java.lang.String".to_owned(),
    };
    let ty_json = serde_json::to_value(&ty).expect("serialize type");
    assert_eq!(ty_json, serde_json::json!({ "type": "java.lang.String" }));
}

#[test]
fn cancelled_navigation_query_stops_at_salsa_cancellation_boundary() {
    let mut db = single_file_db(
        "src/Cancel.java",
        Language::Java,
        "package p;\npublic class Cancel { void run() { run(); } }\n",
    );
    let cancel = std::sync::Arc::new(vlie_salsa::CallCancellation::default());
    db.db_mut().set_call(Some(std::sync::Arc::clone(&cancel)));
    cancel.cancel();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        cancel.scoped(|| {
            answer(
                db.db(),
                Path::new(ROOT),
                &nav_request(NavigationOperation::References, "p.Cancel#run", None),
            )
        })
    }));
    assert!(
        result.is_err(),
        "pre-cancelled Salsa database must unwind with cancellation instead of running references"
    );
}
