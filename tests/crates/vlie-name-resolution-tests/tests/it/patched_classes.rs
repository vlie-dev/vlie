// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The class a reader reads for a source class another archive supplies to
//! its compilation, as itself and as a superclass (REQ-6216, REQ-8538).

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use vlie_declaration_index::{
    ClassViewKey, ScopedTypeIndex, canonical_in_view, has_reader_dependent_sources,
    resolve_type_id_from, resolve_type_id_in_view, type_decl_in, workspace_type_index,
};
use vlie_name_resolution::{direct_supertypes_in, resolved_superclass_in};
use vlie_salsa::{
    ClasspathInput, Compilation, CompilationId, Db, DeclOrigin, FileCompilations, FileId, FqName,
    JarEntry, TypeId,
};
use vlie_test_mocks::TestDb;

const COMPILATIONS: [&str; 3] = ["main", "test", "other"];

fn id(name: &str) -> CompilationId {
    CompilationId {
        module: "boxes".into(),
        name: name.into(),
    }
}

fn fixture_jar() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../vlie-binary-library-tests/tests/fixtures/java-fixtures.jar")
}

/// An archive holding the fixture jar's `com.example.Box$Lid` alone,
/// without the `Box` that encloses it.
fn lid_only_jar(dir: &Path) -> PathBuf {
    let mut fixtures =
        zip::ZipArchive::new(std::fs::File::open(fixture_jar()).expect("the fixture jar"))
            .expect("the fixture jar");
    let mut bytes = Vec::new();
    fixtures
        .by_name("com/example/Box$Lid.class")
        .expect("the class Box.Lid")
        .read_to_end(&mut bytes)
        .expect("readable bytes");
    let path = dir.join("lid.jar");
    let mut jar = zip::ZipWriter::new(std::fs::File::create(&path).expect("a new archive"));
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    jar.start_file("com/example/Box$Lid.class", options)
        .expect("a new entry");
    jar.write_all(&bytes).expect("written bytes");
    jar.finish().expect("a finished archive");
    path
}

/// `sources`, all compiled by `main`, over a pool holding `jar` alone,
/// which `test` patches when `patched` holds.
fn boxes(sources: &[&str], jar: &Path, patched: bool) -> TestDb {
    let mut fixture = TestDb::new();
    let files: Vec<FileId> = sources
        .iter()
        .map(|text| fixture.add_java(text).1)
        .collect();
    fixture.seal_workspace();
    let pool = ClasspathInput::new(
        fixture.db(),
        Arc::from([JarEntry::new(jar.into(), [0; 16])]),
    );
    fixture.db_mut().set_classpath(pool);
    set_patched(&mut fixture, &files, jar, patched);
    fixture
}

fn set_patched(fixture: &mut TestDb, files: &[FileId], jar: &Path, patched: bool) {
    let compilation = |patches| Compilation {
        archives: None,
        depends_on: Vec::new(),
        platform: None,
        patches,
        ..Compilation::default()
    };
    let patches = if patched {
        Arc::from([vlie_salsa::PatchArchive {
            module: "java.base".into(),
            path: jar.to_path_buf(),
        }])
    } else {
        Arc::default()
    };
    let compilations = FileCompilations::new(
        fixture.db(),
        files.iter().map(|&file| (file, id("main"))).collect(),
        BTreeMap::from([
            (id("main"), compilation(Arc::default())),
            (id("test"), compilation(patches)),
            (id("other"), compilation(Arc::default())),
        ]),
    );
    fixture.db_mut().set_file_compilations(compilations);
}

fn name(db: &dyn Db, tid: TypeId<'_>) -> String {
    format!("{:?} {:?}", tid.origin(db), tid.fqn(db))
}

/// The workspace classes `com.example` declares, top-level and member.
fn source_classes(db: &dyn Db) -> Vec<TypeId<'_>> {
    let mut classes: Vec<TypeId<'_>> = workspace_type_index(db)
        .types_in_package("com.example")
        .iter()
        .map(|&(_, tid)| tid)
        .collect();
    let mut next = 0;
    while let Some(&outer) = classes.get(next) {
        classes.extend(["Lid", "Extra"].into_iter().filter_map(|member| {
            vlie_declaration_index::declared_nested_type_id(db, outer, member)
        }));
        next += 1;
    }
    classes
}

/// What each compilation reads for every source class: its identity,
/// the superclass it declares, and `Box.Lid` looked up through the
/// `Box` the compilation reads.
fn readings(db: &dyn Db) -> Vec<String> {
    let mut out = vec![format!("shadowed {}", has_reader_dependent_sources(db))];
    for compilation in COMPILATIONS {
        let view = ClassViewKey::of_compilation(db, id(compilation));
        for tid in source_classes(db) {
            let superclass = resolved_superclass_in(db, view, tid);
            out.push(format!(
                "{compilation}: {} reads {} extends {:?}",
                name(db, tid),
                name(db, canonical_in_view(db, view, tid)),
                superclass.map(|s| name(db, s)),
            ));
        }
        let member =
            vlie_declaration_index::resolve_type_id_in_view(db, view, "com.example", "Box")
                .and_then(|outer| {
                    vlie_declaration_index::declared_nested_type_id_in(db, view, outer, "Lid")
                })
                .map(|lid| name(db, canonical_in_view(db, view, lid)));
        out.push(format!("{compilation}: Box.Lid is {member:?}"));
    }
    out
}

/// Patch `test` and take it away again, comparing each state's readings
/// with a fresh database's (REQ-8538); `check` states what the patched
/// and unpatched states read.
fn toggle_patch(sources: &[&str], jar: &Path, check: impl Fn(&dyn Db, bool)) {
    let mut warmed = boxes(sources, jar, false);
    let files: Vec<FileId> = (0..sources.len() as u32).map(FileId::new).collect();
    for patched in [false, true, false] {
        set_patched(&mut warmed, &files, jar, patched);
        let fresh = boxes(sources, jar, patched);
        assert_eq!(
            readings(warmed.db()),
            readings(fresh.db()),
            "patched {patched}"
        );
        check(warmed.db(), patched);
    }
}

#[test]
fn only_a_readers_own_patch_supplies_a_nested_platform_class() {
    let sources = [
        "package com.example; public class Box { public class Lid {} public class Extra {} }",
        "package com.example;
         class Holder extends Box.Lid { Holder(Box box) { box.super(); } }",
    ];
    toggle_patch(&sources, &fixture_jar(), |db, patched| {
        assert_eq!(has_reader_dependent_sources(db), patched);
        let outer = workspace_type_index(db).lookup("com.example", "Box")[0];
        let holder = workspace_type_index(db).lookup("com.example", "Holder")[0];
        let lid = vlie_declaration_index::declared_nested_type_id(db, outer, "Lid").unwrap();
        let extra = vlie_declaration_index::declared_nested_type_id(db, outer, "Extra").unwrap();
        for compilation in COMPILATIONS {
            let view = ClassViewKey::of_compilation(db, id(compilation));
            let actual = canonical_in_view(db, view, lid);
            let superclass = resolved_superclass_in(db, view, holder);
            assert_eq!(superclass, Some(actual), "{compilation}");
            if patched && compilation == "test" {
                let platform = canonical_in_view(db, view, outer);
                assert_eq!(actual.origin(db), DeclOrigin::Bytecode);
                assert_eq!(
                    vlie_declaration_index::declared_nested_type_id_in(db, view, platform, "Lid"),
                    Some(actual)
                );
            } else {
                assert_eq!(actual, lid, "{compilation}");
            }
            assert_eq!(canonical_in_view(db, view, extra), extra);
        }
    });
}

/// A patch holding `Box$Lid` without `Box` supplies the member class of
/// the source `Box`, which itself stays source, under the one identity
/// the class path names `Box$Lid` by.
#[test]
fn a_patch_supplies_a_member_class_without_its_top_level_class() {
    let dir = tempfile::tempdir().unwrap();
    let jar = lid_only_jar(dir.path());
    let sources = [
        "package com.example; public class Box { public static class Lid {} }",
        "package com.example; class Holder extends Box.Lid {}",
    ];
    toggle_patch(&sources, &jar, |db, patched| {
        assert_eq!(has_reader_dependent_sources(db), patched);
        let outer = workspace_type_index(db).lookup("com.example", "Box")[0];
        let lid = vlie_declaration_index::declared_nested_type_id(db, outer, "Lid").unwrap();
        let view = ClassViewKey::of_compilation(db, id("test"));
        assert_eq!(canonical_in_view(db, view, outer), outer);
        let read = canonical_in_view(db, view, lid);
        if patched {
            assert_eq!(
                Some(read),
                vlie_declaration_index::classpath_type_id(db, "com.example", "Box$Lid")
            );
        } else {
            assert_eq!(read, lid);
        }
    });
}

/// A member-only patch must mark every source file declaring the binary
/// name, even when the workspace contains duplicate declarations.
#[test]
fn a_member_only_patch_marks_all_source_copies() {
    let dir = tempfile::tempdir().unwrap();
    let jar = lid_only_jar(dir.path());
    let sources = [
        "package com.example; public class Box { public static class Lid {} }",
        "package com.example; public class Box { public static class Lid {} }",
    ];
    toggle_patch(&sources, &jar, |db, patched| {
        let view = ClassViewKey::of_compilation(db, id("test"));
        let boxes = workspace_type_index(db);
        let candidates = boxes.lookup("com.example", "Box");
        assert_eq!(candidates.len(), 2);
        for &outer in candidates {
            let lid = vlie_declaration_index::declared_nested_type_id(db, outer, "Lid").unwrap();
            let read = canonical_in_view(db, view, lid);
            if patched {
                assert_eq!(
                    Some(read),
                    vlie_declaration_index::classpath_type_id(db, "com.example", "Box$Lid")
                );
            } else {
                assert_eq!(read, lid);
            }
        }
    });
}

/// A source top-level class named `Box$Lid` and the patch's member
/// class `Box.Lid` share a binary name, so the reader reads one class
/// for both spellings.
#[test]
fn a_dollar_named_source_class_reads_the_patchs_member_class() {
    let sources = [
        "package com.example; public class Box$Lid {}",
        "package com.example; class Holder extends Box$Lid {}",
    ];
    toggle_patch(&sources, &fixture_jar(), |db, patched| {
        let source = workspace_type_index(db).lookup("com.example", "Box$Lid")[0];
        let view = ClassViewKey::of_compilation(db, id("test"));
        let member =
            vlie_declaration_index::resolve_type_id_in_view(db, view, "com.example", "Box")
                .and_then(|outer| {
                    vlie_declaration_index::declared_nested_type_id_in(db, view, outer, "Lid")
                });
        let read = canonical_in_view(db, view, source);
        if patched {
            assert_eq!(Some(read), member);
        } else {
            assert_eq!(read, source);
        }
    });
}

#[test]
fn platform_class_wins_over_main_output_when_compiling_tests() {
    let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let mut fixture = TestDb::new();
    let classpath = vlie_salsa::ClasspathInput::new(fixture.db(), Arc::from([jdk.clone()]));
    fixture.db_mut().set_classpath(classpath);
    let (_, sctp) = fixture.add_java("package com.sun.nio.sctp; public class MessageInfo {}");
    let (_, handle) = fixture.add_java("package java.lang.invoke; public class MethodHandle {}");
    let (_, local) = fixture.add_java("package io.sctp; public class Channel {}");
    let (_, main) = fixture.add_java(
        "package io.sctp; import com.sun.nio.sctp.MessageInfo;
         class MainUse<T extends MessageInfo> extends MessageInfo
             implements Comparable<MessageInfo> {}",
    );
    let (_, test) = fixture.add_java("package io.sctp; class TestUse {}");
    fixture.seal_workspace();
    let id = |name: &str| CompilationId {
        module: "transport".into(),
        name: name.into(),
    };
    let compilation = |depends_on| Compilation {
        archives: None,
        depends_on,
        platform: Some(vlie_salsa::PlatformArchive {
            path: jdk.path.clone(),
            release: None,
        }),
        patches: Arc::default(),
        ..Default::default()
    };
    let compilations = FileCompilations::new(
        fixture.db(),
        BTreeMap::from([
            (sctp, id("main")),
            (handle, id("main")),
            (local, id("main")),
            (main, id("main")),
            (test, id("test")),
        ]),
        BTreeMap::from([
            (id("main"), compilation(Vec::new())),
            (id("test"), compilation(vec![id("main")])),
        ]),
    );
    fixture.db_mut().set_file_compilations(compilations);
    let db = fixture.db();
    for (package, name, stub) in [
        ("com.sun.nio.sctp", "MessageInfo", sctp),
        ("java.lang.invoke", "MethodHandle", handle),
        ("io.sctp", "Channel", local),
    ] {
        for file in [main, test] {
            let platform = file == test && stub != local;
            let origin = if platform {
                DeclOrigin::Bytecode
            } else {
                DeclOrigin::Source(stub)
            };
            let view = ClassViewKey::of_file(db, file);
            let index = ScopedTypeIndex::new(db, file);
            let tid = index.lookup(package, name)[0];
            assert_eq!(tid.origin(db), origin, "{name}");
            assert!(
                index
                    .types_in_package(package)
                    .contains(&(name.into(), tid))
            );
            assert_eq!(resolve_type_id_in_view(db, view, package, name), Some(tid));
            let source = TypeId::new(
                db,
                DeclOrigin::Source(stub),
                FqName::new(package.into(), Box::new([name.into()])),
            );
            assert_eq!(resolve_type_id_from(db, file, package, name), Some(tid));
            assert_eq!(
                vlie_declaration_index::canonical_in_view(db, view, source),
                tid
            );
            if stub == sctp {
                let owner = resolve_type_id_from(db, file, "io.sctp", "MainUse").unwrap();
                let decl = type_decl_in(db, view, owner);
                let supertypes = direct_supertypes_in(db, view, owner);
                assert_eq!(supertypes.superclass, Some(tid));
                assert_eq!(&*decl.type_param_bounds(db, 0), &[tid]);
                let interface = supertypes.interfaces[0];
                assert!(matches!(
                    &*decl.supertype_type_args(db, interface),
                    [vlie_declaration_types::SupertypeTypeArg::Concrete(arg, _, _)] if *arg == tid
                ));
            }
        }
    }
}
