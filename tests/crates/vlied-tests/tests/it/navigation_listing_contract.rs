// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API contract tests for `Query::Symbols` in `vlied-navigation`:
//! workspace/dependency/source-root scopes, all `KindFilter` variants,
//! multi-compilation deduplication, library overload grouping and omission,
//! and scope/option validation errors.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

use vlie::cli::{KindFilter, SymbolScope};
use vlie_core::Language;
use vlie_salsa::{ClasspathInput, Compilation, CompilationId, FileCompilations, JarEntry};
use vlie_test_mocks::TestDb;
use vlied_navigation::navigation::{Answer, Declaration, Omitted, Query, Request, Row, answer};

const ROOT: &str = "/work/project";

fn symbols_request(
    query: &str,
    scope: SymbolScope,
    source_root: Option<PathBuf>,
    kind: Option<KindFilter>,
    limit: Option<usize>,
) -> Request {
    Request {
        query: Query::Symbols {
            query: query.to_owned(),
            scope,
            source_root,
            kind,
        },
        limit: limit.and_then(NonZeroUsize::new),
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
fn omitted_overloads_count_each_class_once_per_group() {
    let jar_dir = tempfile::tempdir().expect("tempdir");
    // Two library classes, one with 4 overloads of `compute` and one with 2,
    // plus two distinct methods in the same owning class (`compute` and `computeExtra`)
    // to verify same-owner deduplication and zero-omission exact limits.
    let jar = build_jar(
        jar_dir.path(),
        "overloads.jar",
        &[
            (
                "lib/Overloads",
                "Overloads.java",
                &[
                    ("compute", "()V"),
                    ("compute", "(I)V"),
                    ("compute", "(II)V"),
                    ("compute", "(III)V"),
                    ("computeExtra", "()V"),
                ],
            ),
            (
                "lib/Other",
                "Other.java",
                &[("compute", "()V"), ("compute", "(I)V")],
            ),
        ],
    );

    let mut db = TestDb::new();
    db.add_file_at(
        &format!("{ROOT}/src/Local.java"),
        "package app;\npublic class Local { void compute() {} }\n",
        Language::Java,
    );
    db.seal_workspace();
    let cp = ClasspathInput::new(db.db(), vec![jar].into());
    db.db_mut().set_classpath(cp);

    // Limit=1 shows the workspace match and omits all 7 library methods across
    // only 2 distinct owning classes (`lib.Overloads` appears once despite both
    // `compute` and `computeExtra` groups).
    let res = answer(
        db.db(),
        Path::new(ROOT),
        &symbols_request(
            "compute",
            SymbolScope::Deps,
            None,
            Some(KindFilter::Method),
            Some(1),
        ),
    );
    assert_eq!(res.code, 0, "error: {:?}", res.error);
    let decls = declarations_of(&res);
    assert_eq!(decls.len(), 1);
    assert_eq!(decls[0].path, "src/Local.java");
    assert_eq!(
        res.omitted,
        Omitted {
            results: 7,
            files: 2
        }
    );

    // Exact limit equal to total results yields zero omitted results and zero omitted files.
    let exact = answer(
        db.db(),
        Path::new(ROOT),
        &symbols_request(
            "compute",
            SymbolScope::Deps,
            None,
            Some(KindFilter::Method),
            Some(8),
        ),
    );
    assert_eq!(exact.code, 0, "error: {:?}", exact.error);
    assert_eq!(declarations_of(&exact).len(), 8);
    assert_eq!(
        exact.omitted,
        Omitted {
            results: 0,
            files: 0
        }
    );
}

#[test]
fn symbols_library_partial_limit_splits_overload_group_deterministically() {
    let jar_dir = tempfile::tempdir().expect("tempdir");
    let jar = build_jar(
        jar_dir.path(),
        "partial.jar",
        &[(
            "lib/Calc",
            "Calc.java",
            &[
                ("eval", "()V"),
                ("eval", "(I)V"),
                ("eval", "(II)V"),
                ("eval", "(III)V"),
            ],
        )],
    );

    let mut db = TestDb::new();
    db.add_file_at(
        &format!("{ROOT}/src/Empty.java"),
        "package app;\nclass Empty {}\n",
        Language::Java,
    );
    db.seal_workspace();
    let cp = ClasspathInput::new(db.db(), vec![jar].into());
    db.db_mut().set_classpath(cp);

    // Full list gives all 4 overloads in sorted position/target order.
    let all = answer(
        db.db(),
        Path::new(ROOT),
        &symbols_request(
            "eval",
            SymbolScope::Deps,
            None,
            Some(KindFilter::Method),
            None,
        ),
    );
    assert_eq!(all.code, 0, "error: {:?}", all.error);
    let all_decls = declarations_of(&all);
    assert_eq!(all_decls.len(), 4);
    assert_eq!(all.omitted, Omitted::default());

    // Limit=2 shows the first 2 of the group and omits the remaining 2 in 1 owning class.
    let partial = answer(
        db.db(),
        Path::new(ROOT),
        &symbols_request(
            "eval",
            SymbolScope::Deps,
            None,
            Some(KindFilter::Method),
            Some(2),
        ),
    );
    assert_eq!(partial.code, 0, "error: {:?}", partial.error);
    assert_eq!(declarations_of(&partial), all_decls[..2]);
    assert_eq!(
        partial.omitted,
        Omitted {
            results: 2,
            files: 1
        }
    );

    // Workspace scope excludes dependency symbols completely.
    let ws_only = answer(
        db.db(),
        Path::new(ROOT),
        &symbols_request(
            "eval",
            SymbolScope::Workspace,
            None,
            Some(KindFilter::Method),
            None,
        ),
    );
    assert_eq!(ws_only.code, 0);
    assert!(ws_only.rows.is_empty());
    assert_eq!(ws_only.omitted, Omitted::default());
}

#[test]
fn symbols_scope_and_source_root_validation_rejects_invalid_combinations() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = vlie_vfs::Vfs::canonical_path(dir.path());
    let mod_a = root.join("modA");
    let mod_b = root.join("modB");
    std::fs::create_dir_all(&mod_a).expect("create modA");
    std::fs::create_dir_all(&mod_b).expect("create modB");
    let not_a_dir = root.join("plain.txt");
    std::fs::write(&not_a_dir, "hello").expect("write plain.txt");

    let logical_a = vlie_core::logical_path(&mod_a.join("Alpha.java"));
    let logical_b = vlie_core::logical_path(&mod_b.join("Beta.java"));
    let mut db = TestDb::new();
    db.add_file_at(
        &logical_a,
        "package a;\npublic class Alpha {}\n",
        Language::Java,
    );
    db.add_file_at(
        &logical_b,
        "package b;\npublic class Beta {}\n",
        Language::Java,
    );
    db.seal_workspace();

    // --source-root with Workspace or Deps is a usage error (code 2).
    for scope in [SymbolScope::Workspace, SymbolScope::Deps] {
        let res = answer(
            db.db(),
            &root,
            &symbols_request("Alpha", scope, Some(PathBuf::from("modA")), None, None),
        );
        assert_eq!(res.code, 2, "scope={scope:?}");
        assert_eq!(
            res.error.as_deref(),
            Some("--source-root goes with --scope source-root")
        );
        assert!(res.rows.is_empty());
    }

    // SourceRoot without --source-root is a usage error (code 2).
    let missing_root = answer(
        db.db(),
        &root,
        &symbols_request("Alpha", SymbolScope::SourceRoot, None, None, None),
    );
    assert_eq!(missing_root.code, 2);
    assert_eq!(
        missing_root.error.as_deref(),
        Some("--source-root goes with --scope source-root")
    );

    // SourceRoot pointing at a missing directory or a regular file returns code 2.
    for bad in [PathBuf::from("does-not-exist"), PathBuf::from("plain.txt")] {
        let res = answer(
            db.db(),
            &root,
            &symbols_request(
                "Alpha",
                SymbolScope::SourceRoot,
                Some(bad.clone()),
                None,
                None,
            ),
        );
        assert_eq!(res.code, 2, "bad={bad:?}");
        assert!(
            res.error
                .as_deref()
                .is_some_and(|e| e.contains("is not a directory")),
            "bad={bad:?}, error={:?}",
            res.error
        );
    }

    // Valid relative source root restricts matches strictly to modA.
    let scoped = answer(
        db.db(),
        &root,
        &symbols_request(
            "",
            SymbolScope::SourceRoot,
            Some(PathBuf::from("modA")),
            Some(KindFilter::Class),
            None,
        ),
    );
    assert_eq!(scoped.code, 0, "error: {:?}", scoped.error);
    let names: Vec<String> = declarations_of(&scoped)
        .into_iter()
        .map(|d| d.name)
        .collect();
    assert_eq!(names, vec!["Alpha".to_owned()]);

    // Valid `.` source root selects the whole workspace root without spurious slash.
    let dot_scoped = answer(
        db.db(),
        &root,
        &symbols_request(
            "",
            SymbolScope::SourceRoot,
            Some(PathBuf::from(".")),
            Some(KindFilter::Class),
            None,
        ),
    );
    assert_eq!(dot_scoped.code, 0, "error: {:?}", dot_scoped.error);
    let mut dot_names: Vec<String> = declarations_of(&dot_scoped)
        .into_iter()
        .map(|d| d.name)
        .collect();
    dot_names.sort();
    assert_eq!(dot_names, vec!["Alpha".to_owned(), "Beta".to_owned()]);

    // Absolute directory path under root also works.
    let abs_scoped = answer(
        db.db(),
        &root,
        &symbols_request(
            "",
            SymbolScope::SourceRoot,
            Some(mod_b),
            Some(KindFilter::Class),
            None,
        ),
    );
    assert_eq!(abs_scoped.code, 0, "error: {:?}", abs_scoped.error);
    let abs_names: Vec<String> = declarations_of(&abs_scoped)
        .into_iter()
        .map(|d| d.name)
        .collect();
    assert_eq!(abs_names, vec!["Beta".to_owned()]);
}

#[test]
fn symbols_kind_filters_cover_every_java_and_kotlin_declaration_kind() {
    let mut db = TestDb::new();
    db.add_file_at(
        &format!("{ROOT}/src/module-info.java"),
        "module demo.mod {}\n",
        Language::Java,
    );
    db.add_file_at(
        &format!("{ROOT}/src/Kinds.java"),
        concat!(
            "package k;\n",
            "public class SampleClass {\n",
            "    public int sampleField;\n",
            "    public SampleClass() {}\n",
            "    public void sampleMethod() {}\n",
            "}\n",
            "interface SampleInterface {}\n",
            "enum SampleEnum { SAMPLE_CONST }\n",
            "record SampleRecord(int v) {}\n",
            "@interface SampleAnno {}\n",
        ),
        Language::Java,
    );
    db.add_file_at(
        &format!("{ROOT}/src/KotlinKinds.kt"),
        concat!(
            "package k\n",
            "object SampleObject {\n",
            "    val sampleProp: Int = 1\n",
            "}\n",
            "fun sampleFun() {}\n",
            "typealias SampleAlias = SampleClass\n",
        ),
        Language::Kotlin,
    );
    db.seal_workspace();

    let cases: &[(KindFilter, &str, &str)] = &[
        (KindFilter::Class, "SampleClass", "class"),
        (KindFilter::Interface, "SampleInterface", "interface"),
        (KindFilter::Enum, "SampleEnum", "enum"),
        (KindFilter::Record, "SampleRecord", "record"),
        (KindFilter::Annotation, "SampleAnno", "annotation"),
        (KindFilter::Object, "SampleObject", "object"),
        (KindFilter::Method, "sampleMethod", "method"),
        (KindFilter::Field, "sampleField", "field"),
        (KindFilter::Property, "sampleProp", "property"),
        (KindFilter::EnumConstant, "SAMPLE_CONST", "enum-constant"),
        (KindFilter::Function, "sampleFun", "function"),
        (KindFilter::TypeAlias, "SampleAlias", "type-alias"),
        (KindFilter::Module, "demo.mod", "module"),
    ];

    for &(filter, expected_name, expected_kind) in cases {
        let res = answer(
            db.db(),
            Path::new(ROOT),
            &symbols_request(
                expected_name,
                SymbolScope::Workspace,
                None,
                Some(filter),
                None,
            ),
        );
        assert_eq!(
            res.code, 0,
            "filter={filter:?}, name={expected_name}, error={:?}",
            res.error
        );
        let decls = declarations_of(&res);
        assert!(
            decls
                .iter()
                .any(|d| d.name == expected_name && d.kind == expected_kind && d.depth.is_none()),
            "filter={filter:?}, expected ({expected_name}, {expected_kind}), got {decls:?}"
        );
    }

    // Verify kind filter excludes other kinds of the same query prefix.
    let only_enums = answer(
        db.db(),
        Path::new(ROOT),
        &symbols_request(
            "Sample",
            SymbolScope::Workspace,
            None,
            Some(KindFilter::Enum),
            None,
        ),
    );
    assert_eq!(only_enums.code, 0);
    let enum_decls = declarations_of(&only_enums);
    assert_eq!(enum_decls.len(), 1);
    assert_eq!(enum_decls[0].name, "SampleEnum");
    assert_eq!(enum_decls[0].kind, "enum");
}

#[test]
fn symbols_deduplicates_files_compiled_in_multiple_compilations_and_limits_workspace() {
    let mut db = TestDb::new();
    let shared_path = format!("{ROOT}/src/Shared.java");
    let shared_text =
        "package multi;\npublic class Shared {\n    void alpha() {}\n    void beta() {}\n}\n";
    let (_, shared_view_a) = db.add_file_at(&shared_path, shared_text, Language::Java);
    let (_, shared_view_b) = db.add_file_at(&shared_path, shared_text, Language::Java);
    let (_, extra_id) = db.add_file_at(
        &format!("{ROOT}/src/Extra.java"),
        "package multi;\npublic class Extra {\n    void gamma() {}\n}\n",
        Language::Java,
    );
    db.seal_workspace();

    // Register two distinct compilations that both compile Shared.java.
    let comp_a = CompilationId {
        module: ":a".into(),
        name: "main".into(),
    };
    let comp_b = CompilationId {
        module: ":b".into(),
        name: "test".into(),
    };
    let table = FileCompilations::builder(
        BTreeMap::from([
            (shared_view_a, comp_a.clone()),
            (extra_id, comp_a.clone()),
            (shared_view_b, comp_b.clone()),
        ]),
        BTreeMap::from([
            (comp_a, Compilation::default()),
            (comp_b, Compilation::default()),
        ]),
    )
    .new(db.db());
    db.db_mut().set_file_compilations(table);

    let res = answer(
        db.db(),
        Path::new(ROOT),
        &symbols_request(
            "Shared",
            SymbolScope::Workspace,
            None,
            Some(KindFilter::Class),
            None,
        ),
    );
    assert_eq!(res.code, 0, "error: {:?}", res.error);
    let decls = declarations_of(&res);
    assert_eq!(
        decls.len(),
        1,
        "Shared should appear once across compilations: {decls:?}"
    );
    assert_eq!(decls[0].path, "src/Shared.java");
    assert_eq!(decls[0].name, "Shared");

    // Workspace limit omits remaining workspace symbols and counts distinct files.
    let limited = answer(
        db.db(),
        Path::new(ROOT),
        &symbols_request(
            "",
            SymbolScope::Workspace,
            None,
            Some(KindFilter::Method),
            Some(1),
        ),
    );
    assert_eq!(limited.code, 0);
    assert_eq!(limited.rows.len(), 1);
    assert_eq!(limited.omitted.results, 2);
    assert!(limited.omitted.files >= 1 && limited.omitted.files <= 2);
}

#[test]
fn symbols_no_matches_returns_empty_answer_with_zero_exit_code() {
    let mut db = TestDb::new();
    db.add_file_at(
        &format!("{ROOT}/src/One.java"),
        "package p;\nclass One {}\n",
        Language::Java,
    );
    db.seal_workspace();

    let res = answer(
        db.db(),
        Path::new(ROOT),
        &symbols_request(
            "DefinitelyNotPresent",
            SymbolScope::Workspace,
            None,
            None,
            None,
        ),
    );
    assert_eq!(res.code, 0);
    assert!(res.error.is_none());
    assert!(res.rows.is_empty());
    assert_eq!(res.omitted, Omitted::default());
}
