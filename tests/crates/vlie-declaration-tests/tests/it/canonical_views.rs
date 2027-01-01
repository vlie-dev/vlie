// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::sync::Arc;

use smol_str::SmolStr;
use vlie_salsa::{Compilation, FileCompilations, TestDb};

use vlie_declaration_index::{ClassViewKey, canonical_in_view};
use vlie_salsa::{CompilationId, DeclOrigin, FqName, TypeId};

/// A source-path file, of its module and of no compilation, looks names
/// up as the `main` view it reads through, so neither sees a class only
/// `test` compiles (SPC-0600).
#[test]
fn a_file_outside_every_compilation_sees_as_its_modules_main() {
    let mut fixture = TestDb::new();
    let (_, shared) = fixture.add_java("package p; public class Shared {}");
    let (_, only) = fixture.add_java("package p; public class TestOnly {}");
    let (_, path) = fixture.add_java("package p; class OnPath {}");
    fixture.seal_workspace();
    let module = |name: &str| CompilationId {
        module: "m".into(),
        name: name.into(),
    };
    let assignments = vlie_salsa::ModuleAssignments::new(
        fixture.db(),
        [shared, only, path].map(|file| (file, "m".into())).into(),
        BTreeMap::new(),
    );
    fixture.db_mut().set_module_assignments(assignments);
    let compilation = |depends_on| Compilation {
        archives: None,
        depends_on,
        platform: None,
        patches: Arc::default(),
        ..Compilation::default()
    };
    let compilations = FileCompilations::new(
        fixture.db(),
        BTreeMap::from([(shared, module("main")), (only, module("test"))]),
        BTreeMap::from([
            (module("main"), compilation(Vec::new())),
            (module("test"), compilation(vec![module("main")])),
        ]),
    );
    fixture.db_mut().set_file_compilations(compilations);
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, path);
    assert_eq!(view.compilation(db), Some(&module("main")));
    let index = vlie_declaration_index::ScopedTypeIndex::new(db, path);
    for (class, visible) in [("Shared", true), ("TestOnly", false), ("OnPath", true)] {
        let from = vlie_declaration_index::resolve_type_id_from(db, path, "p", class);
        assert_eq!(from.is_some(), visible, "{class}");
        assert_eq!(
            vlie_declaration_index::resolve_type_id_in_view(db, view, "p", class),
            from,
            "{class}"
        );
        let listed = index.types_in_package("p").iter().any(|(n, _)| n == class);
        assert_eq!(listed, visible, "{class}");
    }
    for (declaring, visible) in [(shared, true), (only, false), (path, true)] {
        assert_eq!(vlie_declaration_index::compilation_sees(db, path, declaring), visible);
    }
}

/// A common compilation without `kotlin-stdlib` and a refining platform
/// compilation with it resolve builtins to different origins;
/// `canonical_in_view` maps every builtin to the reader's own identity,
/// `KotlinBuiltinDecl` resolves its supertypes in the reader's view, and
/// `has_divergent_kotlin_builtins` tracks classpath changes cleanly.
#[test]
fn kotlin_builtins_canonicalize_to_each_compilations_view() {
    use std::path::PathBuf;

    use salsa::Setter;
    use vlie_salsa::{ClasspathInput, JarEntry};

    let stdlib = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../vlie-binary-library-tests/tests/fixtures/stdlib-slice.jar");
    let mut fixture = TestDb::new();
    let (_, common_file) = fixture.add_kotlin("package p\nclass C(val n: Int, val s: String)");
    let (_, jvm_file) = fixture.add_kotlin("package p\nfun read(c: C): Int = c.n");
    fixture.seal_workspace();

    let pool = ClasspathInput::new(
        fixture.db(),
        Arc::from([JarEntry::new(stdlib.clone(), [0; 16])]),
    );
    fixture.db_mut().set_classpath(pool);

    let comp = |archives: Vec<PathBuf>, parents: Vec<CompilationId>| Compilation {
        archives: Some(archives.into()),
        kmp_depends_on: parents,
        ..Compilation::default()
    };
    let id = |compilation: &str| CompilationId {
        module: SmolStr::new_static("app"),
        name: SmolStr::new(compilation),
    };
    let common_id = id("commonMain");
    let jvm_id = id("jvmMain");
    let table = FileCompilations::new(
        fixture.db(),
        BTreeMap::from([(common_file, common_id.clone()), (jvm_file, jvm_id.clone())]),
        BTreeMap::from([
            (common_id.clone(), comp(vec![stdlib.clone()], Vec::new())),
            (
                jvm_id.clone(),
                comp(vec![stdlib.clone()], vec![common_id.clone()]),
            ),
        ]),
    );
    fixture.db_mut().set_file_compilations(table);

    // Uniform stdlib across both compilations: fast path stays off.
    assert!(!has_divergent_kotlin_builtins(fixture.db()));

    // Remove stdlib from `commonMain`: views now diverge on Kotlin builtins.
    table.set_compilations(fixture.db_mut()).to(BTreeMap::from([
        (common_id.clone(), comp(Vec::new(), Vec::new())),
        (jvm_id.clone(), comp(vec![stdlib], vec![common_id.clone()])),
    ]));
    let db = fixture.db();
    assert!(has_divergent_kotlin_builtins(db));
    assert!(has_reader_dependent_sources(db));

    let common_view = ClassViewKey::of_compilation(db, common_id);
    let jvm_view = ClassViewKey::of_compilation(db, jvm_id);

    for name in ["Int", "String", "Number", "List"] {
        let common_tid = vlie_declaration_index::kotlin_builtin_type_id_in_view(db, common_view, name).unwrap();
        let jvm_tid = vlie_declaration_index::kotlin_builtin_type_id_in_view(db, jvm_view, name).unwrap();
        assert_eq!(common_tid.origin(db), DeclOrigin::Error, "{name}");
        assert_eq!(jvm_tid.origin(db), DeclOrigin::Bytecode, "{name}");
        assert_eq!(canonical_in_view(db, jvm_view, common_tid), jvm_tid);
        assert_eq!(canonical_in_view(db, common_view, jvm_tid), common_tid);
    }

    // `KotlinBuiltinDecl` resolves `Int`'s supertypes in the reader's own view.
    let common_int = vlie_declaration_index::kotlin_builtin_type_id_in_view(db, common_view, "Int").unwrap();
    let common_number =
        vlie_declaration_index::kotlin_builtin_type_id_in_view(db, common_view, "Number").unwrap();
    assert_eq!(
        vlie_declaration_index::type_decl_in(db, common_view, common_int)
            .binary_supertypes(db)
            .and_then(|s| s.superclass),
        Some(common_number)
    );
    let jvm_number = vlie_declaration_index::kotlin_builtin_type_id_in_view(db, jvm_view, "Number").unwrap();
    assert_eq!(
        vlie_declaration_index::type_decl_in(db, jvm_view, common_int)
            .binary_supertypes(db)
            .and_then(|s| s.superclass),
        Some(jvm_number)
    );

    // Nested builtin members (`Int.Companion`, `Map.Entry`) canonicalize
    // when the reading compilation declares that nested member; a reader
    // without stdlib keeps the incoming identity because stand-in builtins
    // declare no nested types.
    for (pkg, outer, nested) in [
        ("kotlin", "Int", "Companion"),
        ("kotlin.collections", "Map", "Entry"),
    ] {
        let jvm_outer = vlie_declaration_index::kotlin_builtin_type_id_in_view(db, jvm_view, outer).unwrap();
        let jvm_nested =
            vlie_declaration_index::declared_nested_type_id_in(db, jvm_view, jvm_outer, nested).unwrap();
        assert_eq!(jvm_nested.origin(db), DeclOrigin::Bytecode);
        let error_nested = TypeId::new(
            db,
            DeclOrigin::Error,
            FqName::from_segments(pkg, &[outer, nested]),
        );
        assert_eq!(canonical_in_view(db, jvm_view, error_nested), jvm_nested);
        assert_eq!(canonical_in_view(db, common_view, jvm_nested), jvm_nested);
    }
}
