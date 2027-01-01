// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

/// ADR-0862 step 4: the per-package facade-member table answers a Kotlin
/// top-level import with a public static member of a file facade, here
/// `apply` from a part of `kotlin.StandardKt`, and answers nothing for a
/// name no facade of the package declares.
#[test]
fn classpath_package_member_finds_a_stdlib_facade_member() {
    let Some(path) = vlie_stubs::detect_kotlin_stdlib() else {
        vlie_fixtures::testing::lacks("the Kotlin standard library jar", false);
        return;
    };
    let mut db = TestDb::new();
    let jars: Arc<[vlie_salsa::JarEntry]> =
        Arc::from([vlie_salsa::JarEntry::new(path, [0; 16])].as_slice());
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();

    let (facade, index) =
        classpath_package_member(db.db(), "kotlin", "apply").expect("`apply` must be found");
    let decl = type_decl(db.db(), facade);
    assert!(decl.is_kotlin_file_facade(db.db()));
    let member = decl
        .member(db.db(), index)
        .expect("the index must name a member");
    assert_eq!(member.name.as_str(), "apply");
    assert!(classpath_package_member(db.db(), "kotlin", "noSuchTopLevelName").is_none());
}

/// The stdlib's built-ins reach the declaration model with their Kotlin
/// facts: `List<out E>` is covariant, `String.length` is a Kotlin
/// property, and `Map.get` returns a nullable `V?` (REQ-9890).
#[test]
fn stdlib_builtins_keep_their_kotlin_facts() {
    let Some(path) = vlie_stubs::detect_kotlin_stdlib() else {
        vlie_fixtures::testing::lacks("the Kotlin standard library jar", false);
        return;
    };
    let mut db = TestDb::new();
    let jars: Arc<[vlie_salsa::JarEntry]> =
        Arc::from([vlie_salsa::JarEntry::new(path, [0; 16])].as_slice());
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();
    let db = db.db();

    let list = classpath_type_id(db, "kotlin.collections", "List").expect("List");
    let params = type_decl(db, list).type_params(db);
    assert_eq!(params[0].variance, crate::Variance::Covariant);

    let string = type_decl(
        db,
        classpath_type_id(db, "kotlin", "String").expect("String"),
    );
    let length = string
        .members(db)
        .iter()
        .find(|m| {
            m.name.as_str() == "length" && matches!(m.kind, crate::MemberDeclKind::Property { .. })
        })
        .expect("String.length")
        .member_index;
    assert!(string.member_is_kotlin_property(db, length));

    let map = type_decl(
        db,
        classpath_type_id(db, "kotlin.collections", "Map").expect("Map"),
    );
    let get = map
        .members(db)
        .iter()
        .find(|m| m.name.as_str() == "get")
        .expect("Map.get")
        .member_index;
    assert!(matches!(
        map.member_type_ref(db, get),
        Some(crate::TypeRef::TypeVariable {
            nullable: crate::item_tree::Nullability::Nullable,
            ..
        })
    ));
}

/// A `java.*` class another workspace module compiles as a stub loses to
/// the JDK's own (JLS 7.3, JEP 261), and wins once `--patch-module`
/// places it in the JDK module it patches.
#[test]
fn common_view_cannot_fall_back_to_the_jdk() {
    use std::collections::BTreeMap;
    let Some(mut jdk) = vlie_stubs::jdk_jar_entry().cloned() else {
        vlie_fixtures::testing::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    jdk.jdk_platform = true;
    let mut fixture = TestDb::new();
    let (_, common) = fixture.add_kotlin("class Shared");
    let (_, jvm) = fixture.add_kotlin("class Platform");
    fixture.seal_workspace();
    let classpath = vlie_salsa::ClasspathInput::new(fixture.db(), Arc::from([jdk]));
    fixture.db_mut().set_classpath(classpath);
    let id = |name: &str| vlie_salsa::CompilationId {
        module: "app".into(),
        name: name.into(),
    };
    let table = vlie_salsa::FileCompilations::builder(
        BTreeMap::from([(common, id("common")), (jvm, id("jvm"))]),
        BTreeMap::from([
            (
                id("common"),
                vlie_salsa::Compilation {
                    target_platform: vlie_core::TargetPlatform::Common,
                    ..Default::default()
                },
            ),
            (id("jvm"), vlie_salsa::Compilation::default()),
        ]),
    )
    .new(fixture.db());
    fixture.db_mut().set_file_compilations(table);
    let db = fixture.db();
    let string = resolve_type_id_from(db, jvm, "java.lang", "String").unwrap();
    assert!(class_copy_from(db, common, string).is_none());
    assert!(resolve_type_id_from(db, common, "java.lang", "String").is_none());
}

#[test]
fn a_foreign_java_stub_yields_to_the_jdk_unless_it_patches_the_module() {
    let Some(jdk) = vlie_stubs::jdk_jar_entry() else {
        vlie_fixtures::testing::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let mut db = TestDb::new();
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from([jdk.clone()].as_slice());
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(classpath);
    let (_, app_file) = db.add_file_at(
        "/w/app/src/app/Use.java",
        "package app; class Use {}",
        vlie_salsa::Language::Java,
    );
    let (_, stub_file) = db.add_file_at(
        "/w/stub/src/java/lang/invoke/VarHandle.java",
        "package java.lang.invoke; public abstract class VarHandle {}",
        vlie_salsa::Language::Java,
    );
    db.seal_workspace();
    let mut by_file = std::collections::BTreeMap::new();
    by_file.insert(app_file, SmolStr::new("app"));
    by_file.insert(stub_file, SmolStr::new("stub"));
    let mut deps = std::collections::BTreeMap::new();
    deps.insert(SmolStr::new("app"), vec![SmolStr::new("stub")]);
    deps.insert(SmolStr::new("stub"), Vec::new());
    let assignments = vlie_salsa::ModuleAssignments::new(db.db(), by_file, deps);
    db.db_mut().set_module_assignments(assignments);

    let resolved = resolve_type_id_from(db.db(), app_file, "java.lang.invoke", "VarHandle")
        .expect("VarHandle resolves");
    assert_eq!(resolved.origin(db.db()), DeclOrigin::Bytecode);

    let mut placements = std::collections::BTreeMap::new();
    placements.insert(
        stub_file,
        vlie_salsa::ModulePlacement::Patch {
            name: "java.base".into(),
        },
    );
    let placements = vlie_salsa::ModulePlacements::new(db.db_mut(), placements);
    db.db_mut().set_module_placements(placements);
    let resolved = resolve_type_id_from(db.db(), app_file, "java.lang.invoke", "VarHandle")
        .expect("VarHandle resolves");
    assert_eq!(resolved.origin(db.db()), DeclOrigin::Source(stub_file));
}

/// A workspace whose `stub` module declares the methodless
/// `java.lang.invoke` handles and whose `app` module depends on it, all
/// over the classpath pool `jdk`; `app` is compiled against `platform`.
struct HandleStubs {
    fixture: TestDb,
    app: FileId,
    vh: FileId,
}

fn handle_stubs(jdk: vlie_salsa::JarEntry, platform: &vlie_salsa::PlatformArchive) -> HandleStubs {
    use std::collections::BTreeMap;

    use vlie_salsa::{Compilation, CompilationId, FileCompilations};

    let mut fixture = TestDb::new();
    let classpath = vlie_salsa::ClasspathInput::new(fixture.db(), Arc::from([jdk]));
    fixture.db_mut().set_classpath(classpath);
    let (_, app) = fixture.add_java("import java.lang.invoke.MethodHandle; class Use {}");
    let (_, mh) = fixture.add_java("package java.lang.invoke; public class MethodHandle {}");
    let (_, vh) = fixture.add_java("package java.lang.invoke; public class VarHandle {}");
    fixture.seal_workspace();
    let assignments = vlie_salsa::ModuleAssignments::new(
        fixture.db(),
        BTreeMap::from([
            (app, "app".into()),
            (mh, "stub".into()),
            (vh, "stub".into()),
        ]),
        BTreeMap::from([("app".into(), vec!["stub".into()]), ("stub".into(), vec![])]),
    );
    fixture.db_mut().set_module_assignments(assignments);
    let id = |module: &str| CompilationId {
        module: module.into(),
        name: "main".into(),
    };
    let compilation = |depends_on| Compilation {
        archives: None,
        depends_on,
        platform: Some(platform.clone()),
        patches: Arc::default(),
        ..Default::default()
    };
    let compilations = FileCompilations::new(
        fixture.db(),
        BTreeMap::from([(app, id("app")), (mh, id("stub")), (vh, id("stub"))]),
        BTreeMap::from([
            (id("app"), compilation(vec![id("stub")])),
            (id("stub"), compilation(Vec::new())),
        ]),
    );
    fixture.db_mut().set_file_compilations(compilations);
    HandleStubs { fixture, app, vh }
}

/// The declarations `app` names `java.lang.invoke.name` by, through each
/// of its readings: the scoped index, an on-demand import, a view and its
/// file. Each must agree, or an import and a signature of one file name
/// two types.
fn handle_readings<'a>(stubs: &'a HandleStubs, name: &str) -> TypeId<'a> {
    let db = stubs.fixture.db();
    let package = "java.lang.invoke";
    let index = ScopedTypeIndex::new(db, stubs.app);
    let tid = resolve_type_id_from(db, stubs.app, package, name).unwrap();
    assert_eq!(index.lookup(package, name).as_slice(), &[tid], "{name}");
    assert!(
        index
            .types_in_package(package)
            .contains(&(name.into(), tid)),
        "{name}"
    );
    let view = ClassViewKey::of_file(db, stubs.app);
    assert_eq!(
        resolve_type_id_in_view(db, view, package, name),
        Some(tid),
        "{name}"
    );
    tid
}

#[test]
fn another_module_reads_platform_handles_over_its_stubs() {
    let Some(jdk) = vlie_stubs::jdk_jar_entry() else {
        vlie_fixtures::testing::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let platform = vlie_salsa::PlatformArchive {
        path: jdk.path.clone(),
        release: None,
    };
    let stubs = handle_stubs(jdk.clone(), &platform);
    for name in ["MethodHandle", "VarHandle"] {
        let tid = handle_readings(&stubs, name);
        assert_eq!(
            tid.origin(stubs.fixture.db()),
            DeclOrigin::Bytecode,
            "{name}"
        );
    }
}

#[test]
fn changing_the_readers_release_reconsiders_a_platform_collision() {
    let Some(jdk) = vlie_stubs::jdk_jar_entry() else {
        vlie_fixtures::testing::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    if vlie_stubs::jdk_release_view(&jdk.path, 8).is_none() {
        vlie_fixtures::testing::lacks("a JDK whose ct.sym serves release 8", false);
        return;
    }
    let platform = vlie_salsa::PlatformArchive {
        path: jdk.path.clone(),
        release: None,
    };
    let set_release = |stubs: &mut HandleStubs, release: u8| {
        let versions = vlie_salsa::LanguageVersions::new(
            stubs.fixture.db(),
            std::collections::BTreeMap::from([(
                stubs.app,
                vlie_core::TargetVersions {
                    java: vlie_core::JavaVersion(release),
                    java_release: true,
                    ..Default::default()
                },
            )]),
            Default::default(),
        );
        stubs.fixture.db_mut().set_language_versions(versions);
    };
    // What `app` reads for each handle: its identity and the superclass
    // of the declaration it reads, comparable across databases.
    let observe = |stubs: &HandleStubs| -> Vec<String> {
        let db = stubs.fixture.db();
        let view = ClassViewKey::of_file(db, stubs.app);
        let name = |tid: TypeId<'_>| format!("{:?} {:?}", tid.origin(db), tid.fqn(db));
        ["MethodHandle", "VarHandle"]
            .into_iter()
            .map(|handle| {
                let tid = handle_readings(stubs, handle);
                let superclass = type_decl_in(db, view, tid).superclass();
                format!("{handle}: {} extends {superclass:?}", name(tid))
            })
            .collect()
    };
    let mut stubs = handle_stubs(jdk.clone(), &platform);
    for release in [8, 17, 8] {
        set_release(&mut stubs, release);
        let mut fresh = handle_stubs(jdk.clone(), &platform);
        set_release(&mut fresh, release);
        assert_eq!(observe(&stubs), observe(&fresh), "release {release}");
        let origin = handle_readings(&stubs, "VarHandle").origin(stubs.fixture.db());
        let expected = if release == 8 {
            DeclOrigin::Source(stubs.vh)
        } else {
            DeclOrigin::Bytecode
        };
        assert_eq!(origin, expected, "release {release}");
    }
}

/// `javac --release 8` reads the JDK from `ct.sym` at 8, which has
/// `MethodHandle` and no `VarHandle`, so the stub `VarHandle` stays, and
/// the `String` it reads has neither Java 11's `strip` nor Java 12's
/// `Constable`.
#[test]
fn a_release_eight_compilation_reads_classes_members_and_supertypes_at_eight() {
    let Some(image) = vlie_stubs::jdk_jar_entry() else {
        vlie_fixtures::testing::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let Some(ct_sym) = vlie_stubs::jdk_release_view(&image.path, 8) else {
        vlie_fixtures::testing::lacks("a JDK whose ct.sym serves release 8", false);
        return;
    };
    let fingerprint = vlie_stubs::archive_version_fingerprint(&ct_sym);
    let entry = vlie_salsa::JarEntry::at_release(ct_sym.clone(), fingerprint, 8);
    let platform = vlie_salsa::PlatformArchive {
        path: ct_sym,
        release: Some(8),
    };
    let stubs = handle_stubs(entry, &platform);
    let db = stubs.fixture.db();
    let mh = handle_readings(&stubs, "MethodHandle");
    assert_eq!(mh.origin(db), DeclOrigin::Bytecode);
    let vh = handle_readings(&stubs, "VarHandle");
    assert_eq!(vh.origin(db), DeclOrigin::Source(stubs.vh));
    let view = ClassViewKey::of_file(db, stubs.app);
    assert!(resolve_type_id_in_view(db, view, "java.lang.foreign", "Linker").is_none());
    let string = resolve_type_id_from(db, stubs.app, "java.lang", "String").unwrap();
    let decl = type_decl_in(db, view, string);
    let members: Vec<SmolStr> = decl
        .members(db)
        .iter()
        .map(|m| m.name.as_str().into())
        .collect();
    assert!(members.iter().any(|m| m == "trim"), "{members:?}");
    assert!(!members.iter().any(|m| m == "strip"), "{members:?}");
    let interfaces: Vec<String> = decl
        .binary_supertypes(db)
        .unwrap()
        .interfaces
        .iter()
        .map(|t| t.fqn(db).class_path.join("."))
        .collect();
    assert!(
        interfaces.iter().any(|i| i == "Comparable"),
        "{interfaces:?}"
    );
    assert!(
        !interfaces.iter().any(|i| i == "Constable"),
        "{interfaces:?}"
    );
}

/// Matches javac 25's `Types.isSignaturePolymorphic` (`MemberEnter`):
/// `native`, declared directly in `java.lang.invoke.MethodHandle` or
/// `VarHandle`, with a single `java.lang.Object[]` parameter — without
/// checking `@PolymorphicSignature` or `VARARGS`.
#[test]
fn a_source_handle_follows_javac_signature_polymorphic_rule() {
    let mut fixture = TestDb::new();
    let (_, vh) = fixture.add_java(
        "package java.lang.invoke; public class VarHandle {
            @MethodHandle.PolymorphicSignature public native Object get(Object... xs);
            @PolymorphicSignature public native void set(java.lang.Object... xs);
            public native Object array(Object[] xs);
            public native Object ordinary(Object... xs);
            public native Object wrong(String... xs);
            public Object nonNative(Object... xs) { return null; }
            public native Object matrix(Object[][] xs);
            public native Object twoParams(Object[] xs, int n);
            public native <Object> java.lang.Object shadowed(Object... xs);
            public static class Inner {
                public native Object inner(Object... xs);
            }
        }",
    );
    let (_, other) = fixture.add_java(
        "package com.example; public class VarHandle {
            public native Object get(Object... xs);
        }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let tid = ScopedTypeIndex::new(db, vh).lookup("java.lang.invoke", "VarHandle")[0];
    let decl = type_decl(db, tid);
    for name in [
        "get",
        "set",
        "array",
        "ordinary",
        "wrong",
        "nonNative",
        "matrix",
        "twoParams",
        "shadowed",
    ] {
        let member = decl
            .members(db)
            .iter()
            .find(|m| m.name.as_str() == name)
            .unwrap()
            .member_index;
        assert_eq!(
            decl.member_polymorphic_signature(db, member),
            matches!(name, "get" | "set" | "array" | "ordinary"),
            "{name}"
        );
    }
    let inner_tid = declared_nested_type_id(db, tid, "Inner").expect("Inner exists");
    let inner_decl = type_decl(db, inner_tid);
    let inner_member = inner_decl
        .members(db)
        .iter()
        .find(|m| m.name.as_str() == "inner")
        .unwrap()
        .member_index;
    assert!(!inner_decl.member_polymorphic_signature(db, inner_member));

    let other_tid = ScopedTypeIndex::new(db, other).lookup("com.example", "VarHandle")[0];
    let other_decl = type_decl(db, other_tid);
    let other_member = other_decl
        .members(db)
        .iter()
        .find(|m| m.name.as_str() == "get")
        .unwrap()
        .member_index;
    assert!(!other_decl.member_polymorphic_signature(db, other_member));
}

#[test]
fn resolve_type_id_in_view_isolates_unrelated_module_source() {
    let Some(jdk) = vlie_stubs::jdk_jar_entry() else {
        vlie_fixtures::testing::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let mut db = TestDb::new();
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from([jdk.clone()].as_slice());
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(classpath);
    let (_, base_file) = db.add_file_at(
        "/w/java.base/java/lang/String.java",
        "package java.lang; public final class String {}",
        vlie_salsa::Language::Java,
    );
    let (_, other_file) = db.add_file_at(
        "/w/jdk.localedata/sun/text/Bundle.java",
        "package sun.text; public class Bundle {}",
        vlie_salsa::Language::Java,
    );
    db.seal_workspace();

    let mut by_file = std::collections::BTreeMap::new();
    by_file.insert(base_file, SmolStr::new("java.base"));
    by_file.insert(other_file, SmolStr::new("jdk.localedata"));
    let mut deps = std::collections::BTreeMap::new();
    deps.insert(SmolStr::new("java.base"), Vec::new());
    deps.insert(SmolStr::new("jdk.localedata"), Vec::new());
    let assignments = vlie_salsa::ModuleAssignments::new(db.db(), by_file, deps);
    db.db_mut().set_module_assignments(assignments);

    let base_comp = vlie_salsa::CompilationId {
        module: SmolStr::new("java.base"),
        name: SmolStr::new("main"),
    };
    let other_comp = vlie_salsa::CompilationId {
        module: SmolStr::new("jdk.localedata"),
        name: SmolStr::new("main"),
    };
    let mut comp_by_file = std::collections::BTreeMap::new();
    comp_by_file.insert(base_file, base_comp.clone());
    comp_by_file.insert(other_file, other_comp.clone());
    let empty_comp = || vlie_salsa::Compilation {
        archives: None,
        depends_on: Vec::new(),
        platform: None,
        patches: Arc::default(),
        ..Default::default()
    };
    let mut comp_map = std::collections::BTreeMap::new();
    comp_map.insert(base_comp, empty_comp());
    comp_map.insert(other_comp, empty_comp());
    let file_comps = vlie_salsa::FileCompilations::new(db.db(), comp_by_file, comp_map);
    db.db_mut().set_file_compilations(file_comps);

    let db = db.db();
    let base_view = ClassViewKey::of_file(db, base_file);
    let other_view = ClassViewKey::of_file(db, other_file);

    let in_base = resolve_type_id_in_view(db, base_view, "java.lang", "String")
        .expect("String resolves in java.base");
    let in_other = resolve_type_id_in_view(db, other_view, "java.lang", "String")
        .expect("String resolves in jdk.localedata");
    assert_eq!(in_base.origin(db), DeclOrigin::Source(base_file));
    assert_eq!(in_other.origin(db), DeclOrigin::Bytecode);
}

#[test]
fn method_type_param_owner_returns_none_for_missing_or_error_class_and_maps_kotlin_facade() {
    let mut fixture = TestDb::new();
    let (kt_sf, kt_file) = fixture.add_file_at(
        "/w/p/Util.kt",
        "package p\n\
         @JvmName(\"renamed\") fun <T> id(x: T): T = x\n\
         val <T> T.prop: T get() = this\n\
         class Box {\n\
             @JvmName(\"boxRenamed\") fun <T> pick(x: T): T = x\n\
             val <T> T.memberProp: T get() = this\n\
             val plainField: Int = 1\n\
         }\n\
         class Empty\n",
        vlie_salsa::Language::Kotlin,
    );
    let (_, java_file) = fixture.add_file_at(
        "/w/p/Use.java",
        "package p; class Use { int field; }",
        vlie_salsa::Language::Java,
    );
    fixture.seal_workspace();
    let db = fixture.db();

    // Missing or error origins never synthesize a `DeclOrigin::Error` owner.
    let error_class = TypeId::new(
        db,
        DeclOrigin::Error,
        FqName::from_segments("p", &["Missing"]),
    );
    assert!(method_type_param_owner(db, kt_file, error_class, 0).is_none());

    let missing_source = TypeId::new(
        db,
        DeclOrigin::Source(kt_file),
        FqName::from_segments("p", &["NoSuchClass"]),
    );
    assert!(method_type_param_owner(db, kt_file, missing_source, 0).is_none());

    let missing_bytecode = TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::from_segments("p", &["NoSuchBytecode"]),
    );
    assert!(method_type_param_owner(db, kt_file, missing_bytecode, 0).is_none());

    // Known source classes reject out-of-range indices and fields.
    let empty_class = TypeId::new(
        db,
        DeclOrigin::Source(kt_file),
        FqName::from_segments("p", &["Empty"]),
    );
    assert!(method_type_param_owner(db, kt_file, empty_class, 99).is_none());

    let java_use = TypeId::new(
        db,
        DeclOrigin::Source(java_file),
        FqName::from_segments("p", &["Use"]),
    );
    // Member 0 of `Use` is a Java field, not a method/constructor.
    assert!(method_type_param_owner(db, java_file, java_use, 0).is_none());
    assert!(method_type_param_owner(db, java_file, java_use, 5).is_none());

    // A Kotlin source file facade validates top-level item kind and maps
    // `@JvmName` functions and generic properties to their canonical
    // Kotlin source name in both Declared and JVM views.
    let facade = source_facade(db, kt_sf).expect("Util.kt has a facade");
    // Item 2 is `class Box`, not a function/property; item 99 is out of range.
    assert!(method_type_param_owner(db, kt_file, facade, 2).is_none());
    assert!(method_type_param_owner(db, kt_file, facade, 99).is_none());

    let jvm_view = ClassViewKey::of_file(db, java_file);
    let jvm_facade = type_decl_in(db, jvm_view, facade);
    let renamed_idx = jvm_facade
        .members_by_name(db, &crate::Name::new("renamed"))
        .first()
        .expect("UtilKt exposes renamed")
        .member_index;
    let get_prop_idx = jvm_facade
        .members_by_name(db, &crate::Name::new("getProp"))
        .first()
        .expect("UtilKt exposes getProp")
        .member_index;

    let declared_id = method_type_param_owner(db, kt_file, facade, 0)
        .expect("facade id has a declared-view owner");
    let jvm_id = method_type_param_owner(db, java_file, facade, renamed_idx)
        .expect("facade renamed has a jvm-view owner");
    let direct_id = source_method_type_param_owner(db, kt_file, &ItemLoc::top_level(0), 0, "id");
    assert_eq!(declared_id, direct_id);
    assert_eq!(jvm_id, direct_id);
    assert_eq!(jvm_id.fqn(db).class_path.as_ref(), &["id"]);

    let declared_prop = method_type_param_owner(db, kt_file, facade, 1)
        .expect("facade prop has a declared-view owner");
    let jvm_prop = method_type_param_owner(db, java_file, facade, get_prop_idx)
        .expect("facade getProp has a jvm-view owner");
    let direct_prop =
        source_method_type_param_owner(db, kt_file, &ItemLoc::top_level(1), 0, "prop");
    assert_eq!(declared_prop, direct_prop);
    assert_eq!(jvm_prop, direct_prop);
    assert_eq!(jvm_prop.fqn(db).class_path.as_ref(), &["prop"]);

    // Member `@JvmName` function and generic property getter on `Box` also
    // derive canonical Kotlin names across Declared and JVM views.
    let box_tid = TypeId::new(
        db,
        DeclOrigin::Source(kt_file),
        FqName::from_segments("p", &["Box"]),
    );
    let jvm_box = type_decl_in(db, jvm_view, box_tid);
    let box_renamed_idx = jvm_box
        .members_by_name(db, &crate::Name::new("boxRenamed"))
        .first()
        .expect("Box exposes boxRenamed")
        .member_index;
    let box_prop_idx = jvm_box
        .members_by_name(db, &crate::Name::new("getMemberProp"))
        .first()
        .expect("Box exposes getMemberProp")
        .member_index;
    assert_eq!(
        method_type_param_owner(db, java_file, box_tid, box_renamed_idx),
        method_type_param_owner(db, kt_file, box_tid, 0)
    );
    assert_eq!(
        method_type_param_owner(db, java_file, box_tid, box_prop_idx),
        method_type_param_owner(db, kt_file, box_tid, 1)
    );

    // Bytecode validation: reject fields and out-of-range slots when JDK is present.
    if let Some(jdk) = vlie_stubs::jdk_jar_entry() {
        let mut bc_fixture = TestDb::new();
        let (_, f) = bc_fixture.add_java("class C {}");
        let cp =
            vlie_salsa::ClasspathInput::new(bc_fixture.db(), Arc::from([jdk.clone()].as_slice()));
        bc_fixture.db_mut().set_classpath(cp);
        bc_fixture.seal_workspace();
        let bdb = bc_fixture.db();
        let system = classpath_type_id(bdb, "java.lang", "System").expect("System on JDK");
        let system_decl = type_decl(bdb, system);
        let out_field = system_decl
            .members(bdb)
            .iter()
            .find(|m| {
                m.name.as_str() == "out" && matches!(m.kind, crate::MemberDeclKind::Field { .. })
            })
            .expect("System.out field")
            .member_index;
        assert!(method_type_param_owner(bdb, f, system, out_field).is_none());
        assert!(method_type_param_owner(bdb, f, system, 99_999).is_none());
    }
}

#[test]
fn classpath_package_members_obey_binary_kotlin_api_availability() {
    use crate::{KotlinApiUseSite, SinceKotlinVersion};
    use vlie_core::KotlinVersion;
    use vlie_stubs::kotlin_model::KotlinClassifier;

    let Some(path) = vlie_stubs::detect_kotlin_stdlib() else {
        vlie_fixtures::testing::lacks("the Kotlin standard library jar", false);
        return;
    };
    let (mut db, java_file) = TestDb::single_java("class Reader {} ");
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from([vlie_salsa::JarEntry::new(path, [0; 16])]);
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();
    let db = db.db();
    let from_iterable = |owner, index| {
        let declaration = type_decl(db, owner);
        let function = declaration.kotlin_member(index)?.function()?;
        matches!(&function.receiver.as_ref()?.classifier,
            KotlinClassifier::Class(class) if class == "kotlin.collections.Iterable")
        .then_some((
            function.return_type.nullable,
            declaration.member_kotlin_api_availability(db, index),
        ))
    };
    let declarations = |name, api| {
        classpath_package_members(db, ClassViewKey::POOL, "kotlin.collections", name)
            .filter_map(|(owner, index)| from_iterable(owner, index))
            .filter(|(_, availability)| availability.available_at(api, KotlinApiUseSite::Read))
            .map(|(nullable, _)| nullable)
            .collect::<Vec<_>>()
    };

    // The nullable compatibility declaration is hidden since API 1.6, so
    // each supported version reads the replacement alone.
    for api in [KotlinVersion::MIN, KotlinVersion::LATEST] {
        assert_eq!(declarations("minBy", api), [false]);
        assert_eq!(declarations("minByOrNull", api), [true]);
    }

    let (owner, index) =
        classpath_package_members(db, ClassViewKey::POOL, "kotlin.collections", "minBy")
            .find(|(owner, index)| {
                from_iterable(*owner, *index).is_some_and(|(nullable, availability)| {
                    nullable && availability.hidden_since == Some(SinceKotlinVersion::new(1, 6, 0))
                })
            })
            .expect("compatibility declaration");
    let from = java_file.file_id(db);
    assert!(type_decl_from(db, from, owner).member(db, index).is_none());
    assert!(
        type_decl_in(db, ClassViewKey::of_file(db, from), owner)
            .member(db, index)
            .is_none()
    );
}
