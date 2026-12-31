// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod classpath;

use super::*;
use crate::queries::item_tree;
use vlie_salsa::TestDb;

/// A facade and a function's type-parameter declaration hold only their
/// own part of the file, so adding a member to another class of the file
/// leaves both equal, which is what lets Salsa backdate them.
#[test]
fn an_edit_to_another_class_leaves_a_facade_and_method_type_params_equal() {
    let before = "fun top() {}\nclass C { fun <T : Any> m(t: T) {} }\nclass D { fun x() {} }\n";
    let after =
        "fun top() {}\nclass C { fun <T : Any> m(t: T) {} }\nclass D { fun x() {} fun y() {} }\n";
    let mut db = TestDb::new();
    let (sf, file) = db.add_kotlin(before);
    let decls = |db: &TestDb| {
        let tree = crate::extensions::source_declarations(db.db(), sf);
        let header = crate::queries::file_header(db.db(), sf);
        let facade = TypeDecl::source_facade(file, tree, FqName::from_segments("", &["TestKt"]));
        let loc = ItemLoc {
            top_level: 1,
            nesting: Box::new([]),
        };
        let params = TypeDecl::method_type_params(
            header,
            tree,
            &loc,
            0,
            DeclOrigin::MethodTypeParams {
                file,
                top_level: loc.top_level,
                nesting: loc.nesting.clone(),
                member_index: 0,
            },
        );
        (facade, params)
    };
    let (facade_before, params_before) = decls(&db);
    assert_eq!(params_before.type_params(db.db()).len(), 1);
    db.set_file_text(sf, after);
    let (facade_after, params_after) = decls(&db);
    assert_eq!(facade_before, facade_after);
    assert_eq!(params_before, params_after);
}

#[test]
fn empty_workspace_gives_empty_index() {
    let db = TestDb::new();
    let index = workspace_type_index(db.db());
    assert!(index.lookup("java.lang", "String").is_empty());
}

/// Regression test: several `vlie-infer` call sites matched a `TypeId`'s
/// own `ClassItem` by comparing only the *first* segment of its class
/// path against each top-level item — correct for a top-level owner, but
/// silently wrong for a nested one, which would either match nothing or
/// (worse) the *enclosing* class's own item. `class_item_for_fqn` is the
/// shared, full-nesting-aware replacement for that pattern.
#[test]
fn class_item_for_fqn_finds_a_nested_owner() {
    let mut db = TestDb::new();
    db.add_java(
        r#"class Outer {
            interface Inner {
                default void m() {}
            }
        }"#,
    );
    db.seal_workspace();

    let index = workspace_type_index(db.db());
    let &(_, outer_id) = index
        .types_in_package("")
        .iter()
        .find(|(n, _)| n.as_str() == "Outer")
        .unwrap();
    let inner_id =
        declared_nested_type_id(db.db(), outer_id, "Inner").expect("Inner must be declared");

    let sf = db.db().lookup_file(match inner_id.origin(db.db()) {
        DeclOrigin::Source(f) => f,
        _ => panic!("Inner must be source-declared"),
    });
    let tree = crate::queries::item_tree(db.db(), sf.unwrap());
    let cls = class_item_for_fqn(tree, &inner_id.fqn(db.db()))
        .expect("class_item_for_fqn must find the nested Inner interface");
    assert_eq!(cls.name.as_ref().map(|n| n.as_str()), Some("Inner"));
    assert_eq!(cls.members.len(), 1);
}

/// ADR-0437: a module edge only `test` states leaves `main` blind to the
/// other module, as javac compiles `main` without the test classpath;
/// an edge to the other module's `main` reads every non-test
/// compilation sharing its output, and a module with unknown edges is
/// seen by all.
#[test]
fn a_module_only_test_reads_is_invisible_from_main() {
    use std::collections::{BTreeMap, BTreeSet};
    let mut db = TestDb::new();
    let (_, fixture) = db.add_java("package f; public class Fixture {}");
    let (_, extra) = db.add_java("package e; public class Extra {}");
    let (_, lib_main) = db.add_java("package l; public class Lib {}");
    let (_, loose) = db.add_java("package o; public class Loose {}");
    let (_, main) = db.add_java("package a; class Main {}");
    let (_, test) = db.add_java("package a; class MainTest {}");
    db.seal_workspace();
    let id = |module: &str, name: &str| vlie_salsa::CompilationId {
        module: SmolStr::new(module),
        name: SmolStr::new(name),
    };
    let compilation = |depends_on| vlie_salsa::Compilation {
        archives: None,
        depends_on,
        platform: None,
        patches: Default::default(),
        ..Default::default()
    };
    let by_file = BTreeMap::from([
        (fixture, id(":lib", "testFixtures")),
        (extra, id(":lib", "compile-extra")),
        (lib_main, id(":lib", "main")),
        (loose, id("loose", "main")),
        (main, id(":app", "main")),
        (test, id(":app", "test")),
    ]);
    let table = BTreeMap::from([
        (
            id(":lib", "testFixtures"),
            compilation(vec![id(":lib", "main")]),
        ),
        (
            id(":lib", "compile-extra"),
            compilation(vec![id(":lib", "main")]),
        ),
        (id(":lib", "main"), compilation(Vec::new())),
        (id("loose", "main"), compilation(Vec::new())),
        (id(":app", "main"), compilation(vec![id(":lib", "main")])),
        (
            id(":app", "test"),
            compilation(vec![id(":app", "main"), id(":lib", "testFixtures")]),
        ),
    ]);
    let compilations = vlie_salsa::FileCompilations::builder(by_file, table)
        .tests(BTreeSet::from([
            id(":lib", "testFixtures"),
            id(":app", "test"),
        ]))
        .new(db.db());
    db.db_mut().set_file_compilations(compilations);
    let modules = BTreeMap::from([
        (fixture, SmolStr::new(":lib")),
        (extra, SmolStr::new(":lib")),
        (lib_main, SmolStr::new(":lib")),
        (loose, SmolStr::new("loose")),
        (main, SmolStr::new(":app")),
        (test, SmolStr::new(":app")),
    ]);
    let dependencies = BTreeMap::from([
        (SmolStr::new(":lib"), Vec::new()),
        (SmolStr::new(":app"), vec![SmolStr::new(":lib")]),
    ]);
    let assignments = vlie_salsa::ModuleAssignments::new(db.db(), modules, dependencies);
    db.db_mut().set_module_assignments(assignments);

    let sees = |from, package, name| resolve_type_id_from(db.db(), from, package, name).is_some();
    assert!(!sees(main, "f", "Fixture"));
    assert!(sees(test, "f", "Fixture"));
    assert!(sees(main, "e", "Extra"));
    assert!(sees(test, "l", "Lib"));
    assert!(sees(main, "o", "Loose"));
    assert!(compilation_sees(db.db(), test, lib_main));
    assert!(compilation_sees(db.db(), test, extra));
    assert!(compilation_sees(db.db(), main, loose));
    assert!(!compilation_sees(db.db(), main, fixture));
}

/// ADR-0387: two build modules with no edge between them each declare
/// `p.X`, and a file in each resolves the name to its own module's
/// declaration; a module depending on one of them sees that one.
#[test]
fn unrelated_modules_each_resolve_their_own_declaration() {
    use std::collections::BTreeMap;
    let mut db = TestDb::new();
    let (_, a_x) = db.add_java("package p; public class X {}");
    let (_, b_x) = db.add_java("package p; public class X { int b; }");
    let (_, c_use) = db.add_java("package q; class Use {}");
    db.seal_workspace();
    let by_file = BTreeMap::from([
        (a_x, SmolStr::new(":a")),
        (b_x, SmolStr::new(":b")),
        (c_use, SmolStr::new(":c")),
    ]);
    let dependencies = BTreeMap::from([
        (SmolStr::new(":a"), Vec::new()),
        (SmolStr::new(":b"), Vec::new()),
        (SmolStr::new(":c"), vec![SmolStr::new(":b")]),
    ]);
    let assignments = vlie_salsa::ModuleAssignments::new(db.db(), by_file, dependencies);
    db.db_mut().set_module_assignments(assignments);

    let origin = |tid: Option<TypeId<'_>>| match tid.map(|t| t.origin(db.db())) {
        Some(DeclOrigin::Source(file)) => Some(file),
        _ => None,
    };
    assert_eq!(
        origin(resolve_type_id_from(db.db(), a_x, "p", "X")),
        Some(a_x)
    );
    assert_eq!(
        origin(resolve_type_id_from(db.db(), b_x, "p", "X")),
        Some(b_x)
    );
    assert_eq!(
        origin(resolve_type_id_from(db.db(), c_use, "p", "X")),
        Some(b_x)
    );
}

#[test]
fn workspace_type_index_finds_top_level_class() {
    let mut db = TestDb::new();
    db.add_java("package com.example; public class Foo {}");
    db.seal_workspace();
    let index = workspace_type_index(db.db());
    let hits = index.lookup("com.example", "Foo");
    assert_eq!(hits.len(), 1);
}

/// A convention module wins a collision with an earlier catch-all file
/// even when both files have incomplete classpaths.
#[test]
fn workspace_type_index_prefers_non_catch_all_file_on_fqn_collision() {
    use std::collections::{BTreeMap, BTreeSet};

    let mut db = TestDb::new();
    let (_, fixture_id) =
        db.add_java("package com.example; public class Foo { void fixture() {} }");
    let (_, real_id) = db.add_java("package com.example; public class Foo { void real() {} }");
    db.seal_workspace();

    let inner = db.db_mut();
    let assignments = vlie_salsa::ModuleAssignments::builder(
        BTreeMap::from([(real_id, "module".into())]),
        BTreeMap::new(),
    )
    .workspace_roots(BTreeSet::from(["/workspace".into()]))
    .new(inner);
    inner.set_module_assignments(assignments);
    let incomplete = BTreeSet::from([fixture_id, real_id]);
    let completeness = vlie_salsa::ClasspathCompleteness::new(inner, incomplete);
    inner.set_classpath_completeness(completeness);

    let index = workspace_type_index(db.db());
    let matches = index.lookup("com.example", "Foo");
    assert_eq!(
        matches.len(),
        1,
        "the catch-all-only duplicate must not add a second entry"
    );
    assert_eq!(
        matches[0].origin(db.db()),
        DeclOrigin::Source(real_id),
        "the non-catch-all file's declaration must win the slot"
    );
}

#[test]
fn workspace_type_index_multiple_files() {
    let mut db = TestDb::new();
    db.add_java("package com.example; public class Foo {}");
    db.add_java("package com.example; public class Bar {}");
    db.seal_workspace();
    let index = workspace_type_index(db.db());
    assert_eq!(index.lookup("com.example", "Foo").len(), 1);
    assert_eq!(index.lookup("com.example", "Bar").len(), 1);
    assert!(index.lookup("com.example", "Baz").is_empty());
}

#[test]
fn type_decl_roundtrip() {
    let mut db = TestDb::new();
    db.add_java("package com.example; public class Foo {}");
    db.seal_workspace();
    let index = workspace_type_index(db.db());
    let hits = index.lookup("com.example", "Foo");
    assert_eq!(hits.len(), 1);
    let decl = type_decl(db.db(), hits[0]);
    let fqn = decl.fqn(db.db());
    assert_eq!(fqn.package.as_str(), "com.example");
    assert_eq!(fqn.class_path[0].as_str(), "Foo");
}

#[test]
fn nested_type_declared_resolves_with_multi_segment_class_path() {
    let mut db = TestDb::new();
    db.add_java("package p; class Outer { static class Inner {} }");
    db.seal_workspace();
    let outer = resolve_type_id(db.db(), "p", "Outer").expect("Outer resolves");
    let inner = declared_nested_type_id(db.db(), outer, "Inner").expect("Inner resolves");
    let fqn = inner.fqn(db.db());
    assert_eq!(fqn.package.as_str(), "p");
    let path: Vec<_> = fqn.class_path.iter().map(|s| s.as_str()).collect();
    assert_eq!(path, ["Outer", "Inner"]);
    // The child TypeId must round-trip back to a real declaration.
    assert_eq!(type_decl(db.db(), inner).fqn(db.db()), fqn);
}

#[test]
fn type_decl_unknown_returns_error() {
    let db = TestDb::new();
    // Construct a TypeId with no real backing source
    let type_id = TypeId::new(
        db.db(),
        DeclOrigin::Error,
        FqName::from_segments("x", &["Y"]),
    );
    let decl = type_decl(db.db(), type_id);
    assert_eq!(
        decl.fqn(db.db()),
        FqName::empty(),
        "error decl should have empty fqn"
    );
}

/// Verifies a bytecode type resolves through the lazy classpath lookup when a
/// `ClasspathInput` containing a real JAR is registered on the database.
///
/// Classpath types are never eagerly interned into `workspace_type_index` (that
/// indexes source types only — see `workspace_type_index_jdk_includes_java_lang_string`
/// just above) — `resolve_type_id` is the correct API for a classpath type, and is
/// what this test actually exercises, over the Kotlin standard library jar.
/// Skips locally, and fails on CI, when no stdlib is found.
#[test]
fn workspace_type_index_includes_bytecode_types_from_classpath() {
    use std::sync::Arc;
    use vlie_salsa::{ClasspathInput, FileId, JarEntry, VlieDatabase, Workspace};

    let Some(jar_path) = vlie_stubs::detect_kotlin_stdlib() else {
        vlie_common::testing::lacks("the Kotlin standard library jar", false);
        return;
    };

    let entry = JarEntry::new(jar_path, [0u8; 16]);
    let jars: Arc<[JarEntry]> = Arc::from(vec![entry].as_slice());

    let mut db = VlieDatabase::new();
    let classpath = ClasspathInput::new(&db, jars);
    db.set_classpath(classpath);
    let empty_files: Arc<[FileId]> = Arc::from([]);
    db.set_workspace_handle(Workspace::new(&db, empty_files));

    // Not eagerly indexed…
    assert!(
        workspace_type_index(&db)
            .lookup("kotlin", "Deprecated")
            .is_empty(),
        "classpath types are not eagerly interned into workspace_type_index"
    );
    // …but resolvable lazily. kotlin.Any maps to java.lang.Object at the JVM
    // level and is not a class in the JAR; kotlin.Deprecated is a real
    // annotation class present in all stdlib versions.
    assert!(
        resolve_type_id(&db, "kotlin", "Deprecated").is_some(),
        "kotlin.Deprecated should resolve through the lazy classpath lookup"
    );
}

/// #164: JDK types (java.lang.String) resolve through the lazy classpath
/// lookup when the JDK is registered as a classpath entry. Classpath types are
/// no longer eagerly interned into `workspace_type_index` (that indexes source
/// types only); `resolve_type_id`/`classpath_type_id` resolve them on demand.
/// Skips locally, and fails on CI, when no JDK is detected.
#[test]
fn workspace_type_index_jdk_includes_java_lang_string() {
    use std::sync::Arc;
    use vlie_salsa::{ClasspathInput, FileId, JarEntry, VlieDatabase, Workspace};

    let jdk = vlie_stubs::detect_jdk();
    let Some(jdk_path) = jdk.path() else {
        vlie_common::testing::lacks("a JDK (JAVA_HOME)", false);
        return;
    };

    let entry = JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
    let jars: Arc<[JarEntry]> = Arc::from(vec![entry].as_slice());

    let mut db = VlieDatabase::new();
    let classpath = ClasspathInput::new(&db, jars);
    db.set_classpath(classpath);
    let empty_files: Arc<[FileId]> = Arc::from([]);
    db.set_workspace_handle(Workspace::new(&db, empty_files));

    // Not eagerly indexed…
    assert!(
        workspace_type_index(&db)
            .lookup("java.lang", "String")
            .is_empty(),
        "classpath types are not eagerly interned into workspace_type_index"
    );
    // …but resolvable lazily.
    assert!(
        resolve_type_id(&db, "java.lang", "String").is_some(),
        "java.lang.String should resolve through the lazy classpath lookup"
    );
}

#[test]
fn property_declarations_distinguish_custom_accessor_bodies() {
    let mut fixture = TestDb::new();
    let (_, file) = fixture.add_kotlin("package p\nclass C {\n var x: Int = 0\n get() = field\n set(v) { field = v }\n val y = 1\n}");
    fixture.seal_workspace();
    let db = fixture.db();
    let class = TypeId::new(
        db,
        DeclOrigin::Source(file),
        FqName::new("p".into(), Box::new(["C".into()])),
    );
    let decl = type_decl(db, class);
    let accessors = decl
        .members(db)
        .iter()
        .filter_map(|m| match m.kind {
            crate::MemberDeclKind::Property {
                has_custom_getter,
                has_custom_setter,
                ..
            } => Some((has_custom_getter, has_custom_setter)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(accessors, [(true, true), (false, false)]);
}

#[test]
fn kotlin_annotation_lookup_uses_raw_source_visibility() {
    use std::collections::BTreeMap;
    let mut fixture = TestDb::new();
    let (source, from) = fixture.add_file_at(
        "src/Same.kt",
        "package p\nannotation class Marker\n@Marker class Marked\nclass SameKt\nfun top() {}",
        vlie_salsa::Language::Kotlin,
    );
    let (_, facade) = fixture.add_file_at(
        "src/Facade.kt",
        "package p\nfun another() {}",
        vlie_salsa::Language::Kotlin,
    );
    let (_, hidden) = fixture.add_file_at(
        "src/Hidden.kt",
        "package p\ninternal annotation class Tag\ninternal class HiddenOnly",
        vlie_salsa::Language::Kotlin,
    );
    let (_, public) = fixture.add_file_at(
        "src/Public.kt",
        "package p\nannotation class Tag",
        vlie_salsa::Language::Kotlin,
    );
    let (_, java) = fixture.add_file_at(
        "src/Caller.java",
        "package p; class Caller {}",
        vlie_salsa::Language::Java,
    );
    fixture.seal_workspace();
    let modules = BTreeMap::from([
        (from, "app".into()),
        (facade, "app".into()),
        (hidden, "lib".into()),
        (public, "app".into()),
        (java, "app".into()),
    ]);
    let assignments = vlie_salsa::ModuleAssignments::new(fixture.db(), modules, BTreeMap::new());
    fixture.db_mut().set_module_assignments(assignments);
    let db = fixture.db();
    // Looking up Marker while augmenting its own file must never require
    // that file's augmented tree.
    let raw = item_tree(db, source);
    let declared = crate::extensions::source_declarations(db, source);
    assert!(Arc::ptr_eq(raw, declared));
    let index = ScopedTypeIndex::new(db, from);
    assert!(index.lookup("p", "FacadeKt").is_empty());
    let class = index.lookup("p", "SameKt");
    assert_eq!(class.len(), 1);
    assert_eq!(class[0].origin(db), DeclOrigin::Source(from));
    let candidates = index.lookup("p", "Tag");
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].origin(db), DeclOrigin::Source(public));
    let hidden_only = index.lookup("p", "HiddenOnly");
    assert_eq!(hidden_only.len(), 1);
    assert_eq!(hidden_only[0].origin(db), DeclOrigin::Source(hidden));
    let java_index = ScopedTypeIndex::new(db, java);
    let facade_types = java_index.lookup("p", "FacadeKt");
    assert_eq!(facade_types.len(), 1);
    assert_eq!(facade_types[0].origin(db), DeclOrigin::Source(facade));
}

#[test]
fn generated_serializer_companion_field_maps_to_type() {
    let mut fixture = TestDb::new();
    fixture.add_file_at(
        "src/kotlinx/serialization/Serialization.kt",
        "package kotlinx.serialization\nannotation class Serializable\ninterface KSerializer<T>",
        vlie_salsa::Language::Kotlin,
    );
    let (_, java_id) =
        fixture.add_file_at("src/User.java", "class User {}", vlie_salsa::Language::Java);
    let (_, file) = fixture.add_file_at(
        "src/R.kt",
        "import kotlinx.serialization.Serializable\n@Serializable class R<T>",
        vlie_salsa::Language::Kotlin,
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let jvm = ClassViewKey::of_file(db, java_id);
    let owner = TypeId::new(
        db,
        DeclOrigin::Source(file),
        FqName::new("".into(), Box::new([SmolStr::new("R")])),
    );
    let companion = companion_type_id_in(db, jvm.declared(), owner).unwrap();
    let decl = type_decl_in(db, jvm, owner);
    let field = decl.members_by_name(db, &crate::Name::new("Companion"));
    assert_eq!(field.len(), 1);
    assert_eq!(
        declared_member(db, jvm, owner, field.first().unwrap().member_index),
        DeclaredMember::Type(companion),
    );
}

/// ADR-0679: each member Java reads in a Kotlin file's JVM projection
/// maps to the Kotlin declaration it comes from, in the declared view.
#[test]
fn a_projected_member_maps_to_its_kotlin_declaration() {
    let mut db = TestDb::new();
    let kotlin = "package p\nclass Box {\n  var size: Int = 0\n  \
                  companion object { @JvmField val NAME = \"n\" }\n}\n\
                  object Reg\n@JvmName(\"topIt\") fun top(): Int = 1\n";
    let (kt, kt_id) = db.add_file_at("/w/p/Box.kt", kotlin, vlie_salsa::Language::Kotlin);
    let (_, java_id) = db.add_file_at(
        "/w/q/User.java",
        "package q; class User {}",
        vlie_salsa::Language::Java,
    );
    db.seal_workspace();
    let db = db.db();
    let jvm = ClassViewKey::of_file(db, java_id);
    assert_eq!(jvm.source_view(), SourceView::Jvm);
    let class = |path: &[&str]| {
        TypeId::new(
            db,
            DeclOrigin::Source(kt_id),
            FqName::new("p".into(), path.iter().map(|s| SmolStr::new(*s)).collect()),
        )
    };
    let (box_, companion, reg) = (
        class(&["Box"]),
        class(&["Box", "Companion"]),
        class(&["Reg"]),
    );
    let facade = source_facade(db, kt).expect("the file has a facade");
    fn mapped<'db>(
        db: &'db dyn Db,
        key: ClassViewKey<'db>,
        owner: TypeId<'db>,
        name: &str,
    ) -> DeclaredMember<'db> {
        let decl = type_decl_in(db, key, owner);
        let members = decl.members_by_name(db, &crate::Name::new(name));
        let member = members
            .first()
            .unwrap_or_else(|| panic!("no member {name}"));
        declared_member(db, key, owner, member.member_index)
    }
    let mapped = |owner, name| mapped(db, jvm, owner, name);
    let member = |owner, index| DeclaredMember::Member { owner, index };
    // A getter keeps its property's slot, and a setter is appended.
    assert_eq!(mapped(box_, "getSize"), member(box_, 0));
    assert_eq!(mapped(box_, "setSize"), member(box_, 0));
    // A companion's `@JvmField` lives on the outer class.
    assert_eq!(mapped(box_, "NAME"), member(companion, 0));
    assert_eq!(mapped(box_, "Companion"), DeclaredMember::Type(companion));
    assert_eq!(mapped(reg, "INSTANCE"), DeclaredMember::Type(reg));
    // A facade member is its top-level item, under its JVM name.
    assert_eq!(mapped(facade, "topIt"), member(facade, 2));
    // The declared view names the facade member as Kotlin does.
    let declared = type_decl_in(db, jvm.declared(), facade);
    assert_eq!(
        declared.member(db, 2).map(|m| m.name.as_str().to_owned()),
        Some("top".to_owned())
    );
    // Any other view's member is its own declaration.
    let pool = ClassViewKey::POOL;
    assert_eq!(declared_member(db, pool, box_, 5), member(box_, 5));
}

#[test]
fn type_index_package_and_prefix_lookups() {
    let mut db = TestDb::new();
    db.add_java("package java.util.concurrent; public class Flow {}");
    db.add_java("package java.util.concurrent; public interface Future {}");
    db.seal_workspace();
    let index = workspace_type_index(db.db());
    assert!(index.has_package_prefix("java"));
    assert!(index.has_package_prefix("java.util"));
    assert!(index.has_package_prefix("java.util.concurrent"));
    assert!(!index.has_package_prefix("java.u"));
    assert!(!index.has_package_prefix("javax"));
    assert!(!index.has_package_prefix(""));
    let mut names: Vec<String> = index
        .types_in_package("java.util.concurrent")
        .iter()
        .map(|(n, _)| n.to_string())
        .collect();
    names.sort();
    assert_eq!(names, vec!["Flow", "Future"]);
    assert!(index.types_in_package("java.util").is_empty());

    let mut db_default = TestDb::new();
    db_default.add_java("class Root {}");
    db_default.seal_workspace();
    let default_index = workspace_type_index(db_default.db());
    assert!(default_index.has_package_prefix(""));
    assert_eq!(default_index.types_in_package("").len(), 1);
}

#[test]
fn shared_source_view_shadows_its_dependency_copy() {
    use std::collections::BTreeMap;

    use salsa::Setter;
    use vlie_common::Language;

    for (language, extension) in [(Language::Java, "java"), (Language::Kotlin, "kt")] {
        let mut db = TestDb::new();
        let path = format!("generated/A.{extension}");
        let (_, main) = db.add_file_at(&path, "package p; class A {}", language);
        let (_, test) = db.add_file_at(&path, "package p; class A {}", language);
        let (_, reader) = db.add_file_at(
            &format!("test/Reader.{extension}"),
            "package q; class Reader {}",
            language,
        );
        let (_, unrelated) = db.add_file_at(
            &format!("other/A.{extension}"),
            "package p; class A { /* distinct source */ }",
            language,
        );
        db.seal_workspace();
        let id = |name: &str| vlie_salsa::CompilationId {
            module: "app".into(),
            name: name.into(),
        };
        let table = vlie_salsa::FileCompilations::new(
            db.db(),
            BTreeMap::from([
                (main, id("main")),
                (test, id("test")),
                (reader, id("integrationTest")),
                (unrelated, id("test")),
            ]),
            BTreeMap::from([
                (id("main"), vlie_salsa::Compilation::default()),
                (
                    id("integrationTest"),
                    vlie_salsa::Compilation {
                        depends_on: vec![id("test")],
                        ..Default::default()
                    },
                ),
                (
                    id("test"),
                    vlie_salsa::Compilation {
                        depends_on: vec![id("main")],
                        ..Default::default()
                    },
                ),
            ]),
        );
        db.db_mut().set_file_compilations(table);
        let index = workspace_type_index(db.db());
        let visible = visible_types(db.db(), reader, index.lookup("p", "A"));
        assert_eq!(visible.len(), 2);
        assert!(
            visible
                .iter()
                .any(|ty| ty.origin(db.db()) == DeclOrigin::Source(test))
        );
        assert!(
            visible
                .iter()
                .any(|ty| ty.origin(db.db()) == DeclOrigin::Source(unrelated))
        );
        assert!(!compilation_sees(db.db(), test, main));
        assert!(!compilation_sees(db.db(), reader, main));
        assert!(compilation_sees(db.db(), reader, test));
        assert!(compilation_sees(db.db(), main, main));
        assert!(!compilation_sees(db.db(), main, test));

        drop(visible);
        drop(index);
        // Removing the reader's view exposes the dependency again. The
        // memo must follow changes to the file-to-compilation input.
        let mut membership = table.by_file(db.db()).clone();
        membership.remove(&test);
        table.set_by_file(db.db_mut()).to(membership);
        assert!(compilation_sees(db.db(), reader, main));
    }
}

#[test]
fn shared_kotlin_source_view_shadows_through_refinement() {
    use std::collections::BTreeMap;
    use vlie_common::Language;

    let mut db = TestDb::new();
    let (_, common_main) = db.add_file_at("generated/A.kt", "package p; class A", Language::Kotlin);
    let (_, common_test) = db.add_file_at("generated/A.kt", "package p; class A", Language::Kotlin);
    let (_, jvm_main) = db.add_file_at("generated/A.kt", "package p; class A", Language::Kotlin);
    let (_, jvm_test) = db.add_file_at("generated/A.kt", "package p; class A", Language::Kotlin);
    db.seal_workspace();
    let id = |name: &str| vlie_salsa::CompilationId {
        module: "app".into(),
        name: name.into(),
    };
    let table = vlie_salsa::FileCompilations::new(
        db.db(),
        BTreeMap::from([
            (common_main, id("commonMain")),
            (common_test, id("commonTest")),
            (jvm_main, id("jvmMain")),
            (jvm_test, id("jvmTest")),
        ]),
        BTreeMap::from([
            (id("commonMain"), vlie_salsa::Compilation::default()),
            (id("commonTest"), vlie_salsa::Compilation::default()),
            (
                id("jvmMain"),
                vlie_salsa::Compilation {
                    kmp_depends_on: vec![id("commonMain")],
                    ..Default::default()
                },
            ),
            (
                id("jvmTest"),
                vlie_salsa::Compilation {
                    kmp_depends_on: vec![id("commonTest")],
                    depends_on: vec![id("jvmMain")],
                    ..Default::default()
                },
            ),
        ]),
    );
    db.db_mut().set_file_compilations(table);
    assert_eq!(vlie_salsa::declaring_file(db.db(), jvm_test), common_test);
    assert_eq!(vlie_salsa::declaring_file(db.db(), jvm_main), common_main);
    assert!(compilation_sees(db.db(), jvm_test, common_test));
    assert!(!compilation_sees(db.db(), jvm_test, common_main));
    assert!(compilation_sees(db.db(), jvm_main, common_main));
    let index = workspace_type_index(db.db());
    let visible = visible_types(db.db(), jvm_test, index.lookup("p", "A"));
    assert_eq!(visible.len(), 1);
    assert_eq!(visible[0].origin(db.db()), DeclOrigin::Source(common_test));
}

#[test]
fn shared_source_view_shadows_across_modules() {
    use std::collections::BTreeMap;
    use vlie_common::Language;

    let mut db = TestDb::new();
    let (_, near) = db.add_file_at("generated/A.kt", "package p; class A", Language::Kotlin);
    let (_, far) = db.add_file_at("generated/A.kt", "package p; class A", Language::Kotlin);
    let (_, reader) = db.add_file_at("app/Reader.kt", "class Reader", Language::Kotlin);
    db.seal_workspace();
    let id = |module: &str, name: &str| vlie_salsa::CompilationId {
        module: module.into(),
        name: name.into(),
    };
    let assignments = vlie_salsa::ModuleAssignments::new(
        db.db(),
        BTreeMap::from([
            (near, "near".into()),
            (far, "far".into()),
            (reader, "app".into()),
        ]),
        BTreeMap::from([
            ("near".into(), vec![]),
            ("far".into(), vec![]),
            ("app".into(), vec!["far".into(), "near".into()]),
        ]),
    );
    db.db_mut().set_module_assignments(assignments);
    let table = vlie_salsa::FileCompilations::new(
        db.db(),
        BTreeMap::from([
            (near, id("near", "main")),
            (far, id("far", "main")),
            (reader, id("app", "test")),
        ]),
        BTreeMap::from([
            (id("near", "main"), vlie_salsa::Compilation::default()),
            (id("far", "main"), vlie_salsa::Compilation::default()),
            (
                id("app", "main"),
                vlie_salsa::Compilation {
                    depends_on: vec![id("far", "main")],
                    ..Default::default()
                },
            ),
            (
                id("app", "test"),
                vlie_salsa::Compilation {
                    depends_on: vec![id("app", "main"), id("near", "main")],
                    ..Default::default()
                },
            ),
        ]),
    );
    db.db_mut().set_file_compilations(table);
    assert!(compilation_sees(db.db(), reader, near));
    assert!(!compilation_sees(db.db(), reader, far));
    let index = workspace_type_index(db.db());
    let visible = visible_types(db.db(), reader, index.lookup("p", "A"));
    assert_eq!(visible.len(), 1);
    assert_eq!(visible[0].origin(db.db()), DeclOrigin::Source(near));
}

/// The override walk reads a subtype only in the view that equals its
/// file's declared view, so a Java and a Kotlin file of one compilation
/// must each take that compilation's view for its language.
#[test]
fn a_files_declared_view_is_its_compilations() {
    use std::collections::BTreeMap;

    let mut fixture = TestDb::new();
    let (_, java) = fixture.add_file_at("src/A.java", "class A {}", vlie_salsa::Language::Java);
    let (_, kotlin) = fixture.add_file_at("src/B.kt", "class B", vlie_salsa::Language::Kotlin);
    fixture.seal_workspace();
    assert!(ClassViewKey::of_file(fixture.db(), java).declared() == ClassViewKey::POOL);
    let id = vlie_salsa::CompilationId {
        module: "app".into(),
        name: "main".into(),
    };
    let compilations = vlie_salsa::FileCompilations::new(
        fixture.db(),
        BTreeMap::from([(java, id.clone()), (kotlin, id.clone())]),
        BTreeMap::from([(id.clone(), vlie_salsa::Compilation::default())]),
    );
    fixture.db_mut().set_file_compilations(compilations);
    let db = fixture.db();
    assert!(
        ClassViewKey::of_file(db, java).declared() == ClassViewKey::of_compilation(db, id.clone())
    );
    assert!(
        ClassViewKey::of_file(db, kotlin).declared() == ClassViewKey::of_kotlin_compilation(db, id)
    );
}

#[test]
fn multifile_part_in_own_output_is_shadowed_by_source_facade() {
    use std::collections::BTreeMap;

    let jar_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../vlie-stubs/tests/fixtures/kotlin-multifile-assertions.jar");
    let hash = *vlie_common::ContentHash::of_archive(&jar_path)
        .expect("fixture jar hash")
        .as_bytes();
    let mut fixture = TestDb::new();
    let (_, src_file) = fixture.add_file_at(
        "src/lib/multifile/Assertions.kt",
        "@file:JvmName(\"AssertionsKt\")\n\
         @file:JvmMultifileClass\n\
         package lib.multifile\n\
         fun fromSource(): Int = 1\n",
        vlie_salsa::Language::Kotlin,
    );
    let (_, other_file) = fixture.add_file_at(
        "other/Use.kt",
        "package other\nfun use() {}\n",
        vlie_salsa::Language::Kotlin,
    );
    fixture.seal_workspace();

    let classpath = vlie_salsa::ClasspathInput::new(
        fixture.db(),
        Arc::from([vlie_salsa::JarEntry::new(jar_path.clone(), hash)]),
    );
    fixture.db_mut().set_classpath(classpath);

    let app_comp = vlie_salsa::CompilationId {
        module: SmolStr::new("app"),
        name: SmolStr::new("main"),
    };
    let other_comp = vlie_salsa::CompilationId {
        module: SmolStr::new("other"),
        name: SmolStr::new("main"),
    };
    let kotlinc = Arc::new(vlie_salsa::KotlincOptions {
        raw_args: vec![
            "-d".to_owned(),
            format!("{}/./", jar_path.display()),
        ],
        ..Default::default()
    });
    let assignments = vlie_salsa::ModuleAssignments::new(
        fixture.db(),
        BTreeMap::from([
            (src_file, SmolStr::new("app")),
            (other_file, SmolStr::new("other")),
        ]),
        BTreeMap::from([
            (SmolStr::new("app"), Vec::new()),
            (SmolStr::new("other"), Vec::new()),
        ]),
    );
    fixture.db_mut().set_module_assignments(assignments);

    let compilations = vlie_salsa::FileCompilations::new(
        fixture.db(),
        BTreeMap::from([
            (src_file, app_comp.clone()),
            (other_file, other_comp.clone()),
        ]),
        BTreeMap::from([
            (
                app_comp,
                vlie_salsa::Compilation {
                    kotlinc: Some(kotlinc),
                    ..Default::default()
                },
            ),
            (other_comp, vlie_salsa::Compilation::default()),
        ]),
    );
    fixture.db_mut().set_file_compilations(compilations);

    let db = fixture.db();
    let app_view = ClassViewKey::of_file(db, src_file);
    assert!(
        classpath_package_members(db, app_view, "lib.multifile", "assertNull")
            .next()
            .is_none(),
        "multifile part in own compilation output must be shadowed by source facade"
    );

    let other_view = ClassViewKey::of_file(db, other_file);
    assert!(
        classpath_package_members(db, other_view, "lib.multifile", "assertNull")
            .next()
            .is_some(),
        "unrelated compilation without visibility to app must still see classpath part"
    );
}

#[test]
fn compilation_visibility_closures_are_linear_and_lazy() {
    use std::collections::BTreeMap;

    let mut db = TestDb::new();
    let modules_count = 30usize;
    let comps_per_module = 8usize;
    let mut by_file = BTreeMap::new();
    let mut table = BTreeMap::new();
    let mut module_by_file = BTreeMap::new();
    let mut module_deps = BTreeMap::new();
    let mut files = Vec::new();
    let mut total_edges = 0usize;

    let comp_id = |m: usize, c: usize| vlie_salsa::CompilationId {
        module: smol_str::format_smolstr!("m{m}"),
        name: smol_str::format_smolstr!("c{c}"),
    };

    for m in 0..modules_count {
        let mod_name = smol_str::format_smolstr!("m{m}");
        let mut deps_for_module = Vec::new();
        // Each module depends on up to 6 later modules.
        for offset in 1..=6 {
            if m + offset < modules_count {
                deps_for_module.push(smol_str::format_smolstr!("m{}", m + offset));
            }
        }
        module_deps.insert(mod_name.clone(), deps_for_module);

        for c in 0..comps_per_module {
            let (_, file_id) = db.add_java(&format!("package p{m}; class C_{m}_{c} {{}}"));
            let id = comp_id(m, c);
            by_file.insert(file_id, id.clone());
            module_by_file.insert(file_id, mod_name.clone());
            if c == 0 || c == comps_per_module - 1 {
                files.push((m, c, file_id));
            }

            let mut depends_on = Vec::new();
            // Same-module chain: c -> c-1 -> ... -> 0.
            if c > 0 {
                depends_on.push(comp_id(m, c - 1));
            }
            // Cross-module edges from every compilation to the module's cross-module targets.
            for offset in 1..=6 {
                if m + offset < modules_count {
                    depends_on.push(comp_id(m + offset, 0));
                }
            }
            total_edges += depends_on.len();
            table.insert(
                id,
                vlie_salsa::Compilation {
                    depends_on,
                    ..Default::default()
                },
            );
        }
    }
    db.seal_workspace();

    let compilations = vlie_salsa::FileCompilations::new(db.db(), by_file, table);
    db.db_mut().set_file_compilations(compilations);
    let assignments = vlie_salsa::ModuleAssignments::new(db.db(), module_by_file, module_deps);
    db.db_mut().set_module_assignments(assignments);

    let file_of = |m: usize, c: usize| {
        files
            .iter()
            .find(|&&(fm, fc, _)| fm == m && fc == c)
            .unwrap()
            .2
    };

    super::visibility::reset_edge_visit_counters();
    // Query a single cross-module visibility check from (m0, c7) to (m1, c0).
    assert!(compilation_sees(db.db(), file_of(0, 7), file_of(1, 0)));
    let (graph_visits, closure_visits) = super::visibility::edge_visit_counters();

    // Graph build is strictly linear O(V + E).
    assert_eq!(graph_visits, total_edges);
    // Lazy closure only walks m0's own 7 same-module edges plus at most 1 matching
    // cross-module edge to m1 (stops at the first visible edge).
    assert_eq!(
        closure_visits, 8,
        "expected only m0's 7 same-module edges + 1 matching cross-module edge, got {closure_visits}"
    );

    // Subsequent queries reuse memoized compilation_graph and m0's closure.
    super::visibility::reset_edge_visit_counters();
    assert!(compilation_sees(db.db(), file_of(0, 7), file_of(0, 0)));
    assert!(!compilation_sees(db.db(), file_of(0, 7), file_of(10, 0)));
    assert!(compilation_sees(db.db(), file_of(0, 7), file_of(6, 0)));
    let (graph_visits_2, closure_visits_2) = super::visibility::edge_visit_counters();
    assert_eq!(graph_visits_2, 0);
    // Only the single matching cross-module edge to m6 is visited (m10 has no edges from m0).
    assert_eq!(closure_visits_2, 1);

    // Unrelated module m20 still sees its own dependency m25 and not m0.
    assert!(compilation_sees(db.db(), file_of(20, 7), file_of(25, 0)));
    assert!(!compilation_sees(db.db(), file_of(20, 7), file_of(0, 0)));
}
