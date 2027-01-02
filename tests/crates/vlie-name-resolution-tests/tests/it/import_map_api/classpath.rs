// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use vlie_core::{FileId, Language};
use vlie_diagnostics::DiagnosticKind;
use vlie_salsa::SourceFile;
use vlie_test_mocks::TestDb;

use super::{
    CORRUPT_CLASS, gate_class, imported_gate, jar_with_class, jar_with_classes,
    minimal_class_bytes, set_classpath, two_compilations,
};
use smol_str::SmolStr;
use vlie_item_tree::Name;
use vlie_name_resolution::{ImportTarget, file_import_map};

#[test]
fn corrupt_classpath_class_imported_emits_ej0405() {
    let (_tmp, jar) = jar_with_class("com/example/Bad.class", CORRUPT_CLASS);
    let mut db = TestDb::new();
    set_classpath(&mut db, &jar);
    db.add_java("package p; import com.example.Bad; class Use {}");
    db.seal_workspace();
    let sf = db.lookup_file(FileId::new(0)).unwrap();
    let map = file_import_map(db.db(), sf);
    assert!(
        map.diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::CannotAccessClassFile),
        "a corrupt classpath class must emit J04005, got {:?}",
        map.diagnostics
    );
    // Still binds to the type for recovery.
    assert!(map.explicit.contains_key("Bad"));
}

#[test]
fn unloadable_java_star_import_owner_emits_only_cant_access() {
    let (_tmp, jar) = jar_with_class("com/example/Bad.class", CORRUPT_CLASS);
    let mut db = TestDb::new();
    set_classpath(&mut db, &jar);
    db.add_java("package p; import com.example.Bad.*; class Use {}");
    db.seal_workspace();
    let sf = db.lookup_file(FileId::new(0)).unwrap();
    let map = file_import_map(db.db(), sf);
    let kinds: Vec<DiagnosticKind> = map.diagnostics.iter().map(|d| d.kind).collect();
    assert_eq!(
        kinds,
        vec![DiagnosticKind::CannotAccessClassFile],
        "an unloadable star-import owner must emit only J04005 without J03001/J03002"
    );
}

#[test]
fn too_new_classpath_class_imported_emits_j06009() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tests/crates/vlie-binary-library-tests/tests/fixtures/java-fixtures.jar");
    let mut archive = zip::ZipArchive::new(std::fs::File::open(fixtures).unwrap()).unwrap();
    let mut bytes = Vec::new();
    archive
        .by_name("com/example/Gate.class")
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    bytes[6..8].copy_from_slice(&71u16.to_be_bytes());

    let (_tmp, jar) = jar_with_class("com/example/Gate.class", &bytes);
    let mut db = TestDb::new();
    set_classpath(&mut db, &jar);
    let versions = vlie_salsa::LanguageVersions::new(
        db.db(),
        Default::default(),
        vlie_core::TargetVersions {
            java: vlie_core::JavaVersion::V25,
            java_compiler: vlie_core::JavaVersion::V25,
            ..Default::default()
        },
    );
    db.db_mut().set_language_versions(versions);
    let src = "package p; import com.example.Gate; class Use {}";
    db.add_java(src);
    db.seal_workspace();
    let sf = db.lookup_file(FileId::new(0)).unwrap();
    let map = file_import_map(db.db(), sf);
    let dot = rowan::TextSize::from(src.find(".Gate").unwrap() as u32);
    assert!(
        map.diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::ClassFileUnreadable && d.reported_at() == dot),
        "a class file newer than javac reads must emit J06009 at the `.`, got {:?}",
        map.diagnostics
    );
}

#[test]
fn absent_classpath_class_is_unresolved_not_ej0405() {
    let (_tmp, jar) = jar_with_class("com/example/Bad.class", CORRUPT_CLASS);
    let mut db = TestDb::new();
    set_classpath(&mut db, &jar);
    db.add_java("package p; import com.example.Missing; class Use {}");
    db.seal_workspace();
    let sf = db.lookup_file(FileId::new(0)).unwrap();
    let map = file_import_map(db.db(), sf);
    assert!(
        !map.diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::CannotAccessClassFile),
        "an absent class is UnresolvedImport, not J04005"
    );
    assert!(
        map.diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::UnresolvedImport)
    );
}

#[test]
fn a_test_only_dependency_is_unresolved_from_main() {
    let (_tmp, jar) = jar_with_class("com/example/Gate.class", &gate_class());
    let mut db = TestDb::new();
    set_classpath(&mut db, &jar);
    let (main_file, main_id) =
        db.add_java("package p; import com.example.Gate; public class Main {}");
    let (test_file, test_id) =
        db.add_java("package p; import com.example.Gate; import p.Main; class MainTest {}");
    let (main_use, main_use_id) = db.add_java("package q; import p.MainTest; class Use {}");
    db.seal_workspace();

    let compilation = |name: &str| vlie_salsa::CompilationId {
        module: ":app".into(),
        name: name.into(),
    };
    let by_file = BTreeMap::from([
        (main_id, compilation("main")),
        (test_id, compilation("test")),
        (main_use_id, compilation("main")),
    ]);
    let compilations = BTreeMap::from([
        (
            compilation("main"),
            vlie_salsa::Compilation {
                archives: Some(Arc::from(Vec::new())),
                depends_on: Vec::new(),
                platform: None,
                patches: Default::default(),
                ..Default::default()
            },
        ),
        (
            compilation("test"),
            vlie_salsa::Compilation {
                archives: Some(Arc::from(vec![jar.clone()])),
                depends_on: vec![compilation("main")],
                platform: None,
                patches: Default::default(),
                ..Default::default()
            },
        ),
    ]);
    let input = vlie_salsa::FileCompilations::new(db.db(), by_file, compilations);
    db.db_mut().set_file_compilations(input);

    let unresolved = |file| {
        file_import_map(db.db(), file)
            .diagnostics
            .iter()
            .filter(|d| d.kind == DiagnosticKind::UnresolvedImport)
            .count()
    };
    assert_eq!(unresolved(main_file), 1, "main doesn't see the test jar");
    assert_eq!(unresolved(test_file), 0, "test sees the jar and main");
    assert_eq!(unresolved(main_use), 1, "main doesn't see test sources");
}

#[test]
fn an_archive_only_another_module_lists_is_unresolved() {
    let (_tmp, jar) = jar_with_class("com/example/Gate.class", &gate_class());
    let (db, lists_nothing, lists_jar) =
        two_compilations(&[&jar], (Vec::new(), None), (vec![jar.clone()], None));
    let unresolved = |file| {
        file_import_map(db.db(), file)
            .diagnostics
            .iter()
            .filter(|d| d.kind == DiagnosticKind::UnresolvedImport)
            .count()
    };
    assert_eq!(unresolved(lists_nothing), 1, "`:one` doesn't list the jar");
    assert_eq!(unresolved(lists_jar), 0, "`:two` lists the jar");
}

#[test]
fn only_a_compilation_with_no_recorded_classpath_reads_the_pool() {
    let (_tmp, jar) = jar_with_class("com/example/Gate.class", &gate_class());
    let main_sees = |archives: Option<Vec<PathBuf>>| {
        let mut db = TestDb::new();
        set_classpath(&mut db, &jar);
        let (main_file, main_id) =
            db.add_java("package p; import com.example.Gate; public class Main {}");
        db.seal_workspace();
        let main = vlie_salsa::CompilationId {
            module: ":app".into(),
            name: "main".into(),
        };
        let compilations = BTreeMap::from([(
            main.clone(),
            vlie_salsa::Compilation {
                archives: archives.map(Arc::from),
                depends_on: Vec::new(),
                platform: None,
                patches: Default::default(),
                ..Default::default()
            },
        )]);
        let by_file = BTreeMap::from([(main_id, main)]);
        let input = vlie_salsa::FileCompilations::new(db.db(), by_file, compilations);
        db.db_mut().set_file_compilations(input);
        !file_import_map(db.db(), main_file)
            .diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::UnresolvedImport)
    };
    assert!(main_sees(None), "no recorded classpath reads the pool");
    assert!(
        !main_sees(Some(Vec::new())),
        "an empty classpath reads none"
    );
    assert!(main_sees(Some(vec![jar.clone()])), "the classpath lists it");
}

#[test]
fn a_class_two_archives_hold_is_one_type_read_from_each_compilations_copy() {
    let (_good_tmp, good) = jar_with_class("com/example/Gate.class", &gate_class());
    let (_bad_tmp, bad) = jar_with_class("com/example/Gate.class", CORRUPT_CLASS);
    let (db, one, two) = two_compilations(
        &[&bad, &good],
        (vec![good.clone(), bad.clone()], None),
        (vec![bad.clone()], None),
    );
    let tid_one = imported_gate(&db, one);
    let tid_two = imported_gate(&db, two);
    assert_eq!(tid_one, tid_two, "one class, one type");
    let copy = |file: SourceFile| {
        vlie_declaration_index::class_copy_from(db.db(), file.file_id(db.db()), tid_one)
            .map(|copy| copy.jar_index)
    };
    assert_eq!(copy(one), Some(1), "`:one` lists the good jar first");
    assert_eq!(copy(two), Some(0), "`:two` lists the corrupt jar alone");
    let kind = |file: SourceFile| {
        vlie_declaration_index::type_decl_from(db.db(), file.file_id(db.db()), tid_one)
            .kind(db.db())
    };
    assert_ne!(
        kind(one),
        vlie_declaration_types::DeclKind::Error,
        "the good copy reads"
    );
    assert_eq!(
        kind(two),
        vlie_declaration_types::DeclKind::Error,
        "the corrupt copy doesn't"
    );
}

#[test]
fn a_compilation_reads_only_its_own_platform() {
    let (_newer_tmp, newer) = jar_with_class("com/example/Gate.class", &gate_class());
    let (_older_tmp, older) = jar_with_class("x/Other.class", CORRUPT_CLASS);
    let (db, on_older, on_newer) = two_compilations(
        &[&newer, &older],
        (Vec::new(), Some(older.clone())),
        (Vec::new(), Some(newer.clone())),
    );
    let unresolved = |file| {
        file_import_map(db.db(), file)
            .diagnostics
            .iter()
            .filter(|d| d.kind == DiagnosticKind::UnresolvedImport)
            .count()
    };
    assert_eq!(
        unresolved(on_older),
        1,
        "the older platform lacks the class"
    );
    assert_eq!(unresolved(on_newer), 0, "the newer platform has it");
}

#[test]
fn each_compilation_reads_ct_sym_at_its_own_release() {
    let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let Some(ct_sym) = jdk
        .path
        .parent()
        .map(|lib| lib.join("ct.sym"))
        .filter(|ct_sym| ct_sym.is_file())
    else {
        vlie_test_support::lacks("a JDK with a ct.sym", false);
        return;
    };
    let (_patch_tmp, patch) = jar_with_class("java/util/SequencedCollection.class", &gate_class());
    let mut db = TestDb::new();
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![
        vlie_salsa::JarEntry::at_release(ct_sym.clone(), jdk.hash, 21),
        vlie_salsa::JarEntry::at_release(ct_sym.clone(), jdk.hash, 17),
        vlie_salsa::JarEntry::new(patch.clone(), [42; 16]),
    ]);
    let cp = vlie_salsa::ClasspathInput::new(db.db_mut(), jars);
    db.db_mut().set_classpath(cp);
    let source = "package p; import java.util.SequencedCollection; class A {}";
    let (at_17, at_17_id) = db.add_java(source);
    let (at_21, at_21_id) = db.add_java(source);
    let (patched, patched_id) = db.add_java(source);
    let (patched_21, patched_21_id) = db.add_java(source);
    db.seal_workspace();
    let id = |module: &str| vlie_salsa::CompilationId {
        module: module.into(),
        name: "main".into(),
    };
    let compilation = |release, patches: Vec<PathBuf>| vlie_salsa::Compilation {
        archives: Some(Arc::from(Vec::new())),
        depends_on: Vec::new(),
        platform: Some(vlie_salsa::PlatformArchive {
            path: ct_sym.clone(),
            release: Some(release),
        }),
        patches: patches
            .into_iter()
            .map(|path| vlie_salsa::PatchArchive {
                module: "java.base".into(),
                path,
            })
            .collect(),
        ..vlie_salsa::Compilation::default()
    };
    let by_file = BTreeMap::from([
        (at_17_id, id(":seventeen")),
        (at_21_id, id(":twenty-one")),
        (patched_id, id(":patched")),
        (patched_21_id, id(":patched-21")),
    ]);
    let compilations = BTreeMap::from([
        (id(":seventeen"), compilation(17, Vec::new())),
        (id(":twenty-one"), compilation(21, Vec::new())),
        (id(":patched"), compilation(17, vec![patch.clone()])),
        (id(":patched-21"), compilation(21, vec![patch])),
    ]);
    let input = vlie_salsa::FileCompilations::new(db.db(), by_file, compilations);
    db.db_mut().set_file_compilations(input);
    let unresolved = |file| {
        file_import_map(db.db(), file)
            .diagnostics
            .iter()
            .filter(|d| d.kind == DiagnosticKind::UnresolvedImport)
            .count()
    };
    assert_eq!(unresolved(at_17), 1, "Java 17's API lacks the interface");
    assert_eq!(unresolved(at_21), 0, "Java 21's API has it");
    assert_eq!(
        unresolved(patched),
        0,
        "`--patch-module` puts it in Java 17's `java.base`"
    );
    let copy = |file: SourceFile| {
        let Some(ImportTarget::Type(tid)) = file_import_map(db.db(), file)
            .explicit
            .get("SequencedCollection")
            .and_then(|t| t.first())
            .cloned()
        else {
            panic!("SequencedCollection didn't resolve");
        };
        vlie_declaration_index::class_copy_from(db.db(), file.file_id(db.db()), tid)
            .map(|c| c.jar_index)
    };
    assert_eq!(copy(at_21), Some(0), "Java 21's own copy");
    assert_eq!(
        copy(patched_21),
        Some(2),
        "the patch replaces the platform's copy"
    );
}

#[test]
fn ej0405_span_points_at_the_import() {
    let (_tmp, jar) = jar_with_class("com/example/Bad.class", CORRUPT_CLASS);
    let mut db = TestDb::new();
    set_classpath(&mut db, &jar);
    let src = "package p; import com.example.Bad; class Use {}";
    db.add_java(src);
    db.seal_workspace();
    let sf = db.lookup_file(FileId::new(0)).unwrap();
    let map = file_import_map(db.db(), sf);
    let d = map
        .diagnostics
        .iter()
        .find(|d| d.kind == DiagnosticKind::CannotAccessClassFile)
        .expect("J04005");
    let slice = &src[d.range.start().into()..d.range.end().into()];
    assert_eq!(
        slice.trim(),
        "import com.example.Bad;",
        "span covers the import decl"
    );
}

#[test]
fn corrupt_classpath_class_imported_from_kotlin_emits_ek0613() {
    let (_tmp, jar) = jar_with_class("com/example/Bad.class", CORRUPT_CLASS);
    let mut db = TestDb::new();
    set_classpath(&mut db, &jar);
    db.add_kotlin("package p\nimport com.example.Bad\nclass Use");
    db.seal_workspace();
    let sf = db.lookup_file(FileId::new(0)).unwrap();
    let map = file_import_map(db.db(), sf);
    assert!(
        map.diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::KDeserializationError),
        "a corrupt classpath class imported from Kotlin must emit K06013, got {:?}",
        map.diagnostics
    );
    assert!(map.explicit.contains_key("Bad"));
}

#[test]
fn missing_dependency_class_on_unresolvable_superclass() {
    let sub = minimal_class_bytes("com/example/Sub", "com/example/MissingSuper");
    let (_tmp, jar) = jar_with_classes(&[("com/example/Sub.class", sub)]);
    let mut db = TestDb::new();
    set_classpath(&mut db, &jar);
    let src = "package p\nimport com.example.Sub\nclass Use";
    db.add_kotlin(src);
    db.seal_workspace();
    let sf = db.lookup_file(FileId::new(0)).unwrap();
    let map = file_import_map(db.db(), sf);
    let d = map
        .diagnostics
        .iter()
        .find(|d| d.kind == DiagnosticKind::KMissingDependencyClass)
        .unwrap_or_else(|| {
            panic!(
                "an unresolvable superclass must emit K06014, got {:?}",
                map.diagnostics
            )
        });
    let args: Vec<&str> = d.args.iter().map(|s| s.as_str()).collect();
    assert_eq!(args, ["com.example.MissingSuper", "com.example.Sub"]);
    let slice = &src[d.range.start().into()..d.range.end().into()];
    assert_eq!(
        slice.trim(),
        "import com.example.Sub",
        "span covers the import decl"
    );
    assert!(map.explicit.contains_key("Sub"));
}

#[test]
fn missing_dependency_class_not_flagged_when_superclass_resolves() {
    let sub = minimal_class_bytes("com/example/Sub", "com/example/Base");
    let base = minimal_class_bytes("com/example/Base", "com/example/Absent");
    let (_tmp, jar) = jar_with_classes(&[
        ("com/example/Sub.class", sub),
        ("com/example/Base.class", base),
    ]);
    let mut db = TestDb::new();
    set_classpath(&mut db, &jar);
    db.add_kotlin("package p\nimport com.example.Sub\nclass Use");
    db.seal_workspace();
    let sf = db.lookup_file(FileId::new(0)).unwrap();
    let map = file_import_map(db.db(), sf);
    assert!(
        !map.diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::KMissingDependencyClass),
        "Sub's own superclass Base resolves, so K06014 must not fire on Sub's import, got {:?}",
        map.diagnostics
    );
    assert!(map.explicit.contains_key("Sub"));
}

#[test]
fn nested_type_lookup_and_inheritance_respect_compilation_class_view() {
    let (_tmp_old, jar_old) = jar_with_classes(&[
        (
            "lib/Outer.class",
            minimal_class_bytes("lib/Outer", "java/lang/Object"),
        ),
        (
            "lib/Outer$Removed.class",
            minimal_class_bytes("lib/Outer$Removed", "java/lang/Object"),
        ),
        (
            "lib/AbstractBase.class",
            minimal_class_bytes("lib/AbstractBase", "java/lang/Object"),
        ),
    ]);
    let (_tmp_new, jar_new) = jar_with_classes(&[
        (
            "lib/Outer.class",
            minimal_class_bytes("lib/Outer", "java/lang/Object"),
        ),
        (
            "lib/GeoCommands.class",
            minimal_class_bytes("lib/GeoCommands", "java/lang/Object"),
        ),
        (
            "lib/GeoCommands$GeoLocation.class",
            minimal_class_bytes("lib/GeoCommands$GeoLocation", "java/lang/Object"),
        ),
        (
            "lib/AbstractBase.class",
            minimal_class_bytes("lib/AbstractBase", "lib/GeoCommands"),
        ),
    ]);

    let mut db = TestDb::new();
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(
        [
            vlie_salsa::JarEntry::new(
                jar_old.clone(),
                *vlie_runtime::hash_classpath_entry_cached(&jar_old)
                    .unwrap()
                    .as_bytes(),
            ),
            vlie_salsa::JarEntry::new(
                jar_new.clone(),
                *vlie_runtime::hash_classpath_entry_cached(&jar_new)
                    .unwrap()
                    .as_bytes(),
            ),
        ]
        .as_slice(),
    );
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(classpath);

    let (sf, file_id) = db.add_file_at(
        "/w/new-mod/app/Use.java",
        "package app;\n\
         import lib.Outer.Removed;\n\
         import lib.AbstractBase.GeoLocation;\n\
         class Use extends lib.AbstractBase {}\n\
         class UseOuter extends lib.Outer {}\n",
        Language::Java,
    );
    let (sf_old, old_file_id) = db.add_file_at(
        "/w/old-mod/app/OldUse.java",
        "package app;\n\
         import lib.Outer.Removed;\n\
         import lib.AbstractBase.GeoLocation;\n\
         class OldUse extends lib.Outer {}\n",
        Language::Java,
    );
    db.seal_workspace();

    let new_comp = vlie_salsa::CompilationId {
        module: SmolStr::new("new-mod"),
        name: SmolStr::new("main"),
    };
    let old_comp = vlie_salsa::CompilationId {
        module: SmolStr::new("old-mod"),
        name: SmolStr::new("main"),
    };
    let mut by_file = BTreeMap::new();
    by_file.insert(file_id, new_comp.clone());
    by_file.insert(old_file_id, old_comp.clone());
    let mut comps = BTreeMap::new();
    comps.insert(
        new_comp,
        vlie_salsa::Compilation {
            archives: Some(vec![jar_new].into()),
            depends_on: Vec::new(),
            platform: None,
            patches: Arc::default(),
            ..Default::default()
        },
    );
    comps.insert(
        old_comp,
        vlie_salsa::Compilation {
            archives: Some(vec![jar_old].into()),
            depends_on: Vec::new(),
            platform: None,
            patches: Arc::default(),
            ..Default::default()
        },
    );
    let file_comps = vlie_salsa::FileCompilations::new(db.db(), by_file, comps);
    db.db_mut().set_file_compilations(file_comps);

    let map = file_import_map(db.db(), sf);
    assert!(
        matches!(
            map.explicit.get("Removed").map(|v| v.as_slice()),
            Some([ImportTarget::Unresolved])
        ),
        "Outer.Removed exists only in hidden jar_old and must not resolve in new-mod, got {:?}",
        map.explicit.get("Removed")
    );
    assert!(
        matches!(
            map.explicit.get("GeoLocation").map(|v| v.as_slice()),
            Some([ImportTarget::Type(_)])
        ),
        "AbstractBase.GeoLocation is inherited in jar_new and must resolve in new-mod, got {:?}, \
         diagnostics: {:?}",
        map.explicit.get("GeoLocation"),
        map.diagnostics
    );

    let old_map = file_import_map(db.db(), sf_old);
    assert!(
        matches!(
            old_map.explicit.get("Removed").map(|v| v.as_slice()),
            Some([ImportTarget::Type(_)])
        ),
        "Outer.Removed exists in jar_old and must resolve in old-mod, got {:?}",
        old_map.explicit.get("Removed")
    );
    assert!(
        matches!(
            old_map.explicit.get("GeoLocation").map(|v| v.as_slice()),
            Some([ImportTarget::Unresolved])
        ),
        "AbstractBase in jar_old does not extend GeoCommands, got {:?}",
        old_map.explicit.get("GeoLocation")
    );

    let removed_ref = vlie_item_tree::TypeRef::named([], Name::new("Removed"));
    assert_eq!(
        vlie_name_resolution::resolve_type_ref_to_id_in_class_scope(
            db.db(),
            &map,
            &removed_ref,
            &[SmolStr::new("UseOuter")],
        ),
        None,
        "UseOuter extends lib.Outer from jar_new, which has no Removed member type"
    );

    let geo_ref = vlie_item_tree::TypeRef::named([], Name::new("GeoLocation"));
    let resolved_geo = vlie_name_resolution::resolve_type_ref_to_id_in_class_scope(
        db.db(),
        &map,
        &geo_ref,
        &[SmolStr::new("Use")],
    )
    .expect("Use extends lib.AbstractBase from jar_new and must inherit GeoLocation");
    assert_eq!(
        resolved_geo.fqn(db.db()).display(),
        "lib.GeoCommands.GeoLocation"
    );
}
