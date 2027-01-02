// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Source top-level tables and declaration receiver projection.

use std::collections::BTreeMap;
use std::sync::Arc;

use smol_str::SmolStr;
use vlie_core::Language;
use vlie_item_tree::TypeRef;
use vlie_salsa::{ClasspathInput, FileId, JarEntry, ModuleAssignments, SourceFile, VlieDatabase};
use vlie_test_mocks::TestDb;
use vlie_workspace_type_index::{SourceCallable, source_callables_named, source_package_members};

/// The names of the declarations `name` finds, each with its package and
/// what it is.
fn found(db: &VlieDatabase, name: &str) -> Vec<(SmolStr, &'static str)> {
    source_callables_named(db, name)
        .into_iter()
        .map(|callable| match callable {
            SourceCallable::Member(m) => {
                let kind = match (m.is_function, m.is_extension) {
                    (true, false) => "fun",
                    (true, true) => "extension fun",
                    (false, false) => "property",
                    (false, true) => "extension property",
                };
                (m.package.text(db), kind)
            }
            SourceCallable::TypeAlias(a) => (a.package.text(db), "typealias"),
        })
        .collect()
}

/// A database over `files`, each a module, a path and its text, whose
/// classpath is the fixture library and the slice of the standard
/// library.
fn workspace(files: &[(&str, &str, &str)]) -> (TestDb, Vec<SourceFile>) {
    let mut db = TestDb::new();
    let mut sources = Vec::new();
    let mut modules = BTreeMap::new();
    for (module, path, text) in files {
        let (source, file) = db.add_file_at(path, text, Language::Kotlin);
        sources.push(source);
        modules.insert(file, SmolStr::new(module));
    }
    db.seal_workspace();
    let assignments = ModuleAssignments::new(db.db(), modules, BTreeMap::new());
    db.db_mut().set_module_assignments(assignments);
    let jars = ["stdlib-slice.jar", "kotlin-callables.jar"].map(|name| {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../vlie-binary-library-tests/tests/fixtures")
            .join(name);
        let hash = *vlie_runtime::hash_classpath_entry_cached(&path)
            .unwrap()
            .as_bytes();
        JarEntry::new(path, hash)
    });
    let classpath = ClasspathInput::new(db.db(), Arc::from(jars));
    db.db_mut().set_classpath(classpath);
    (db, sources)
}

#[test]
fn a_name_is_found_in_every_package_that_declares_it() {
    let (db, _) = workspace(&[
        (
            "a",
            "a/A.kt",
            "package p\nval String.size2: Int get() = 1\ntypealias Rows = List<Int>\n\
             fun open() {}\nclass Rows2 { fun open() {} }\n",
        ),
        (
            "b",
            "b/B.kt",
            "package q.r\nval size2 = 1\ntypealias Rows = Set<Int>\nfun Int.open() {}\n",
        ),
    ]);
    let db = db.db();
    assert_eq!(
        found(db, "size2"),
        [
            ("p".into(), "extension property"),
            ("q.r".into(), "property")
        ]
    );
    assert_eq!(
        found(db, "Rows"),
        [("p".into(), "typealias"), ("q.r".into(), "typealias")]
    );
    assert_eq!(
        found(db, "open"),
        [("p".into(), "fun"), ("q.r".into(), "extension fun")]
    );
    assert!(found(db, "Rows2").is_empty());
    assert!(found(db, "").is_empty());
}

/// A library's `suspend () -> T` has no continuation parameter, though its
/// metadata records the JVM function type, which has one.
#[test]
fn a_library_suspend_function_type_is_read_as_kotlin_declares_it() {
    let (db, _) = workspace(&[]);
    let db = db.db();
    let view = vlie_declaration_index::ClassViewKey::POOL;
    let (facade, index) =
        vlie_declaration_index::classpath_package_members(db, view, "lib.calls", "begin")
            .next()
            .expect("begin");
    let receiver = vlie_declaration_index::type_decl(db, facade).kotlin_receiver_type(index);
    let Some(TypeRef::Function {
        params,
        ret,
        suspend: true,
        ..
    }) = receiver
    else {
        panic!("{receiver:?}");
    };
    assert!(params.is_empty(), "{params:?}");
    assert!(
        matches!(&*ret, TypeRef::Named { name, .. } | TypeRef::TypeVariable { name, .. }
            if name.as_str() == "T"),
        "{ret:?}"
    );
}

/// The members of a package come by facade class whichever modules hold
/// their files, so an overload set has one order.
#[test]
fn a_package_split_over_modules_gives_its_members_by_facade() {
    let (db, sources) = workspace(&[
        ("z", "z/A.kt", "package p\nfun f(a: Int) {}\n"),
        ("m", "m/B.kt", "package p\nfun f(b: Int) {}\n"),
        ("m", "m/C.kt", "package other\nfun f(c: Int) {}\n"),
    ]);
    let db = db.db();
    let files: Vec<FileId> = source_package_members(db, sources[0].file_id(db), "p", "f")
        .iter()
        .map(|m| m.file)
        .collect();
    assert_eq!(files, [sources[0].file_id(db), sources[1].file_id(db)]);
    assert!(source_package_members(db, sources[0].file_id(db), "none", "f").is_empty());
}
