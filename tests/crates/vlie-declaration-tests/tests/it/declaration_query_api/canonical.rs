// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The class a reader takes a name for where the platform, a patch or a
//! Kotlin builtin shares it with a source class.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use vlie_core::{JavaVersion, TargetVersions};
use vlie_declaration_index::canonical::has_divergent_kotlin_builtins;
use vlie_declaration_index::{
    ArchiveSet, ClassViewKey, ViewDependence, canonical_in_view, class_view_for_walk,
    classpath_type_id, classpath_type_id_from, has_reader_dependent_sources, resolve_binary_class,
    resolve_type_id_in_view, source_refs_depend_on_reader,
};
use vlie_salsa::{
    Compilation, Db, DeclOrigin, FileId, FqName, KotlincOptions, LanguageVersions, ModulePlacement,
    ModulePlacements, PatchArchive, TestDb, TypeId,
};

use super::{
    Archives, ClassFile, Log, PUBLIC, cancel_at_each_query, compile, depending, id, library_class,
    reading, refining, shown, source_class,
};

const STUBS: &str = "package p; public class C { class In { class Deep {} } class Extra {} } \
                     class L {} class Dollar$Name {}";

fn jdk() -> Archives {
    let mut archives = Archives::new();
    archives.platform(
        "image.jar",
        &[
            ClassFile::new("java/lang/Object"),
            ClassFile::new("p/C"),
            ClassFile {
                inner: &[("p/C$In", "p/C", "In", PUBLIC)],
                ..ClassFile::new("p/C$In")
            },
            ClassFile {
                inner: &[("p/C$In$Deep", "p/C$In", "Deep", PUBLIC)],
                ..ClassFile::new("p/C$In$Deep")
            },
            ClassFile::new("p/Dollar$Name"),
        ],
    );
    archives.add("library.jar", &[ClassFile::new("p/L")]);
    archives
}

/// The compilation `stubs` declares classes of the JDK, and `app` reads its
/// output.
fn stubs(fixture: &mut TestDb, archives: &Archives, text: &str) -> FileId {
    let (_, stubs) = fixture.add_java(text);
    let (_, app) = fixture.add_java("class App {}");
    fixture.seal_workspace();
    archives.install(fixture);
    compile(
        fixture,
        &[(stubs, "stubs"), (app, "app")],
        [("stubs", depending(&[])), ("app", depending(&["stubs"]))],
    );
    stubs
}

fn read(db: &dyn Db, view: ClassViewKey<'_>, file: FileId, path: &[&str]) -> String {
    shown(
        db,
        canonical_in_view(db, view, source_class(db, file, "p", path)),
    )
}

/// javac reads the platform's classes before its classpath, so a
/// dependency's class of a platform name is never the one it takes. Only
/// the compilation with the source itself reads that.
#[test]
fn a_reader_of_class_files_takes_the_platforms_class() {
    let archives = jdk();
    let mut fixture = TestDb::new();
    let file = stubs(&mut fixture, &archives, STUBS);
    let db = fixture.db();
    for (path, expected) in [
        (&["C"][..], "lib:p.C"),
        (&["C", "In"], "lib:p.C.In"),
        (&["C", "In", "Deep"], "lib:p.C.In.Deep"),
        (&["C", "Extra"], "0:p.C.Extra"),
        (&["L"], "0:p.L"),
        // A dollar sign of the source name is none that separates classes.
        (&["Dollar$Name"], "lib:p.Dollar$Name"),
    ] {
        let of = |name| ClassViewKey::of_compilation(db, id(name));
        assert_eq!(read(db, of("app"), file, path), expected, "{path:?}");
        assert_eq!(read(db, of("app").jvm(), file, path), expected, "{path:?}");
        let own = format!("0:p.{}", path.join("."));
        assert_eq!(read(db, of("stubs"), file, path), own);
        assert_eq!(read(db, ClassViewKey::POOL, file, path), own);
    }
}

/// A patch of a platform module and the platform's own sources are the
/// platform to everyone who reads them.
#[test]
fn a_platform_source_tree_keeps_its_classes() {
    let archives = jdk();
    let mut fixture = TestDb::new();
    let file = stubs(&mut fixture, &archives, STUBS);
    let read = |fixture: &TestDb| {
        let db = fixture.db();
        read(
            db,
            ClassViewKey::of_compilation(db, id("app")),
            file,
            &["C"],
        )
    };
    let mut place = |placement| {
        let input = ModulePlacements::new(fixture.db(), BTreeMap::from([(file, placement)]));
        fixture.db_mut().set_module_placements(input);
        read(&fixture)
    };
    let name = || "java.base".into();
    assert_eq!(place(ModulePlacement::Patch { name: name() }), "0:p.C");
    let root = "src".into();
    assert_eq!(
        place(ModulePlacement::SourcePath { name: name(), root }),
        "lib:p.C"
    );

    for (object, expected) in [
        ("package java.lang; public class Object {}", "0:p.C"),
        ("package other; public class Object {}", "lib:p.C"),
    ] {
        let mut fixture = TestDb::new();
        fixture.add_java(STUBS);
        let (_, object) = fixture.add_java(object);
        fixture.add_java("class App {}");
        fixture.seal_workspace();
        archives.install(&mut fixture);
        compile(
            &mut fixture,
            &[(file, "stubs"), (object, "base")],
            [
                ("stubs", depending(&[])),
                ("base", depending(&[])),
                ("app", depending(&["stubs"])),
            ],
        );
        assert_eq!(read(&fixture), expected);
    }
}

/// `--patch-module` supplies classes to the one compilation that names the
/// archive, and a member class can be all that it supplies.
#[test]
fn a_patch_replaces_classes_for_its_own_compilation() {
    let mut archives = Archives::new();
    let patch = archives.add(
        "patch.jar",
        &[
            ClassFile::new("p/C"),
            ClassFile {
                inner: &[("p/Odd$Name$In", "p/Odd$Name", "In", PUBLIC)],
                ..ClassFile::new("p/Odd$Name$In")
            },
        ],
    );
    archives.add("library.jar", &[ClassFile::new("p/L")]);
    let mut fixture = TestDb::new();
    let (_, file) = fixture.add_java(STUBS);
    let (_, odd) = fixture.add_java("package p; class Odd$Name { class In {} class Out {} }");
    let (_, near) = fixture.add_java("package p; class Odd { class Name { class Out {} } }");
    fixture.seal_workspace();
    archives.install(&mut fixture);
    let patches: Arc<[PatchArchive]> = Arc::from([PatchArchive {
        module: "m".into(),
        path: patch,
    }]);
    let patched = Compilation {
        patches,
        ..depending(&["stubs"])
    };
    compile(
        &mut fixture,
        &[(file, "stubs"), (odd, "stubs"), (near, "stubs")],
        [
            ("stubs", depending(&[])),
            ("app", patched),
            ("other", depending(&["stubs"])),
        ],
    );
    let db = fixture.db();
    for (file, path, expected) in [
        (file, &["C"][..], "lib:p.C"),
        (file, &["C", "In"], "0:p.C.In"),
        (file, &["L"], "0:p.L"),
        (odd, &["Odd$Name", "In"], "lib:p.Odd$Name.In"),
        (odd, &["Odd$Name", "Out"], "1:p.Odd$Name.Out"),
        (near, &["Odd", "Name"], "2:p.Odd.Name"),
    ] {
        let of = |name| ClassViewKey::of_compilation(db, id(name));
        assert_eq!(read(db, of("app"), file, path), expected, "{path:?}");
        let own = shown(db, source_class(db, file, "p", path));
        assert_eq!(read(db, of("other"), file, path), own);
    }
}

/// A class the JDK added after the reader's release isn't one it can take.
/// javac's release comes from the file's level, kotlinc's from
/// `-Xjdk-release`.
#[test]
fn a_reader_takes_no_platform_class_of_a_later_release() {
    let mut archives = jdk();
    let sig = |name| ClassFile::new(name).bytes();
    archives.add_raw(
        "ct.sym",
        &[
            ("89/java.base/p/C.sig".into(), sig("p/C")),
            ("9/java.base/p/C$In.sig".into(), sig("p/C$In")),
        ],
    );
    archives.entries.pop();
    for (java, release, kotlin, top, member) in [
        (8, true, Some(8), "lib:p.C", "0:p.C.In"),
        (9, true, Some(9), "lib:p.C", "lib:p.C.In"),
        (8, false, None, "lib:p.C", "lib:p.C.In"),
        // `ct.sym` has nothing of this release, which decides nothing.
        (11, true, Some(11), "lib:p.C", "lib:p.C.In"),
    ] {
        let mut fixture = TestDb::new();
        let (_, file) = fixture.add_java(STUBS);
        let (_, app) = fixture.add_java("class App {}");
        fixture.seal_workspace();
        archives.install(&mut fixture);
        compile(
            &mut fixture,
            &[(file, "stubs"), (app, "app")],
            [
                ("stubs", depending(&[])),
                (
                    "app",
                    Compilation {
                        kotlinc: Some(Arc::new(KotlincOptions {
                            jdk_release: kotlin,
                            ..KotlincOptions::default()
                        })),
                        ..depending(&["stubs"])
                    },
                ),
            ],
        );
        let versions = TargetVersions {
            java: JavaVersion(java),
            java_release: release,
            ..TargetVersions::default()
        };
        let input = LanguageVersions::new(
            fixture.db(),
            BTreeMap::from([(app, versions)]),
            TargetVersions::default(),
        );
        fixture.db_mut().set_language_versions(input);
        let db = fixture.db();
        for view in [
            ClassViewKey::of_compilation(db, id("app")),
            ClassViewKey::of_kotlin_compilation(db, id("app")),
        ] {
            assert_eq!(read(db, view, file, &["C"]), top, "{java}");
            assert_eq!(read(db, view, file, &["C", "In"]), member, "{java}");
        }
    }
}

/// A binary name is split at the member boundaries the class files
/// declare, including an outer or member whose name has literal dollars.
#[test]
fn a_binary_name_is_split_at_the_classes_there_are() {
    let mut archives = Archives::new();
    let library = archives.add(
        "library.jar",
        &[
            ClassFile::new("p/Outer"),
            ClassFile {
                inner: &[("p/Outer$In", "p/Outer", "In", PUBLIC)],
                ..ClassFile::new("p/Outer$In")
            },
            ClassFile {
                inner: &[("p/Outer$In$Deep", "p/Outer$In", "Deep", PUBLIC)],
                ..ClassFile::new("p/Outer$In$Deep")
            },
            ClassFile::new("p/Whole$Name"),
            ClassFile::new("p/Outer$TopLevel"),
            ClassFile {
                inner: &[("p/Outer$With$Dollar", "p/Outer", "With$Dollar", PUBLIC)],
                ..ClassFile::new("p/Outer$With$Dollar")
            },
            ClassFile::new("p/Half$Name"),
            ClassFile {
                inner: &[("p/Half$Name$In", "p/Half$Name", "In", PUBLIC)],
                ..ClassFile::new("p/Half$Name$In")
            },
            ClassFile::new("p/Ends$"),
            ClassFile {
                inner: &[("Bare$In", "Bare", "In", PUBLIC)],
                ..ClassFile::new("Bare$In")
            },
            ClassFile::new("Bare"),
        ],
    );
    archives.add("hidden.jar", &[ClassFile::new("p/Hidden")]);
    let literal = archives.add("literal.jar", &[ClassFile::new("p/Outer$In")]);
    let mut fixture = TestDb::new();
    let (_, member_reader) = fixture.add_java("class MemberReader {}");
    let (_, literal_reader) = fixture.add_java("class LiteralReader {}");
    fixture.seal_workspace();
    archives.install(&mut fixture);
    compile(
        &mut fixture,
        &[(member_reader, "app"), (literal_reader, "literal")],
        [
            ("app", reading(&[&library])),
            ("literal", reading(&[&literal])),
        ],
    );
    let db = fixture.db();
    let view = ClassViewKey::of_compilation(db, id("app"));
    for (package, name, path) in [
        ("p", "Outer", Some(&["Outer"][..])),
        ("p", "Outer$In", Some(&["Outer", "In"])),
        ("p", "Outer$In$Deep", Some(&["Outer", "In", "Deep"])),
        ("p", "Whole$Name", Some(&["Whole$Name"])),
        ("p", "Outer$TopLevel", Some(&["Outer$TopLevel"])),
        ("p", "Outer$With$Dollar", Some(&["Outer", "With$Dollar"])),
        ("p", "Half$Name$In", Some(&["Half$Name", "In"])),
        ("p", "Ends$", Some(&["Ends$"])),
        ("", "Bare$In", Some(&["Bare", "In"])),
        ("", "Outer", None),
        ("p", "Outer$Gone", None),
        ("p", "Hidden", None),
    ] {
        let expected = path.map(|path| library_class(db, package, path));
        assert_eq!(
            resolve_binary_class(db, view, package, name),
            expected,
            "{package} {name}"
        );
        assert_eq!(
            classpath_type_id_from(db, member_reader, package, name),
            expected,
            "{package} {name}"
        );
        assert_eq!(
            resolve_type_id_in_view(db, view, package, name),
            expected,
            "{package} {name}"
        );
        assert_eq!(
            classpath_type_id(db, package, name),
            resolve_binary_class(db, ClassViewKey::POOL, package, name),
            "{package} {name}"
        );
    }
    assert!(resolve_binary_class(db, ClassViewKey::POOL, "p", "Hidden").is_some());
    let literal_id = library_class(db, "p", &["Outer$In"]);
    let literal_view = ClassViewKey::of_file(db, literal_reader);
    assert_eq!(
        classpath_type_id_from(db, literal_reader, "p", "Outer$In"),
        Some(literal_id)
    );
    assert_eq!(
        resolve_type_id_in_view(db, literal_view, "p", "Outer$In"),
        Some(literal_id)
    );
}

/// A Kotlin builtin has more than one identity only where two compilations
/// can disagree about it.
#[test]
fn builtins_diverge_through_source_and_through_classpaths() {
    let mut archives = Archives::new();
    let declaring = archives.add("stdlib.jar", &[ClassFile::new("kotlin/collections/List")]);
    let again = archives.add("other.jar", &[ClassFile::new("kotlin/collections/List")]);
    let plain = archives.add("plain.jar", &[ClassFile::new("kotlin/Mine")]);
    let both = || reading(&[&declaring, &plain]);
    for (text, compilations, classpath, expected) in [
        ("class K", vec![both(), both()], true, false),
        ("class K", vec![both(), reading(&[&plain])], true, true),
        ("class K", vec![both(), reading(&[&plain])], false, false),
        // Another archive of the class gives the same identity.
        ("class K", vec![both(), reading(&[&again])], true, false),
        ("class K", vec![both(), reading(&[&declaring])], true, false),
        ("class K", vec![both()], true, false),
        (
            "package kotlin\nclass Int",
            vec![both(), both()],
            true,
            true,
        ),
        (
            "package kotlin\nclass Int",
            vec![both(), both()],
            false,
            true,
        ),
        ("package kotlin\nclass Int", vec![both()], true, false),
        ("package kotlin\nclass Int", vec![], true, false),
        (
            "package kotlin\nclass Mine",
            vec![both(), both()],
            true,
            false,
        ),
        (
            "package kotlin.collections\ninterface List",
            vec![both(), both()],
            true,
            true,
        ),
        ("package mine\nclass Int", vec![both(), both()], true, false),
    ] {
        let mut fixture = TestDb::new();
        fixture.add_kotlin(text);
        fixture.seal_workspace();
        if classpath {
            archives.install(&mut fixture);
        }
        if !compilations.is_empty() {
            let table = vlie_salsa::FileCompilations::new(
                fixture.db(),
                BTreeMap::new(),
                compilations
                    .iter()
                    .enumerate()
                    .map(|(at, compilation)| (id(&format!("set{at}")), compilation.clone()))
                    .collect(),
            );
            fixture.db_mut().set_file_compilations(table);
        }
        let db = fixture.db();
        let case = format!("{text} in {} sets, {classpath}", compilations.len());
        assert_eq!(has_divergent_kotlin_builtins(db), expected, "{case}");
        assert_eq!(has_reader_dependent_sources(db), expected, "{case}");
    }
}

/// Source that names no other class reads the same for everyone. A class
/// with a supertype, a bound or an implicit superclass does not, once some
/// name can mean two classes.
#[test]
fn a_source_hierarchy_depends_on_its_reader_through_what_it_names() {
    let java = [
        ("class T {}", false),
        ("interface T {}", false),
        ("class T<A> { int field; }", false),
        ("class T extends Base {}", true),
        ("class T implements I {}", true),
        ("interface T extends I {}", true),
        ("class T<A, B extends I> {}", true),
        ("enum T { ONE }", true),
        ("record T(int a) {}", true),
        ("@interface T {}", true),
    ];
    let kotlin = [
        ("class T", false),
        ("object T", false),
        ("class T : Base()", true),
        ("class T<A : Any>", true),
        ("enum class T { ONE }", true),
        ("annotation class T", true),
    ];
    for shared in [true, false] {
        let mut fixture = TestDb::new();
        let (_, common) = fixture.add_kotlin("expect class E");
        let (_, jvm) = fixture.add_kotlin("actual class E");
        let mut cases = Vec::new();
        for (text, depends) in java {
            cases.push((fixture.add_java(text).1, text, depends));
        }
        for (text, depends) in kotlin {
            cases.push((fixture.add_kotlin(text).1, text, depends));
        }
        let (_, nested) = fixture.add_java("class Outer extends Base { class T {} }");
        fixture.seal_workspace();
        if shared {
            compile(
                &mut fixture,
                &[(common, "common"), (jvm, "jvm")],
                [("common", refining(&[])), ("jvm", refining(&["common"]))],
            );
        }
        let db = fixture.db();
        assert_eq!(has_reader_dependent_sources(db), shared);
        for (file, text, depends) in cases {
            let tid = source_class(db, file, "", &["T"]);
            assert_eq!(
                source_refs_depend_on_reader(db, tid),
                shared && depends,
                "{text}"
            );
        }
        let parameters = TypeId::new(
            db,
            DeclOrigin::MethodTypeParams {
                file: nested,
                top_level: 0,
                nesting: Box::default(),
                member_index: 0,
            },
            FqName::from_segments("", &["m"]),
        );
        for (tid, depends) in [
            (source_class(db, nested, "", &["Outer"]), true),
            (source_class(db, nested, "", &["Outer", "T"]), false),
            (source_class(db, nested, "", &["Gone"]), false),
            (source_class(db, FileId::new(99), "", &["T"]), false),
            (library_class(db, "", &["T"]), false),
            (parameters, true),
        ] {
            assert_eq!(
                source_refs_depend_on_reader(db, tid),
                shared && depends,
                "{}",
                shown(db, tid)
            );
        }
    }
}

/// A class whose own name the platform shares depends on its reader by that
/// alone, as does all Kotlin where its builtins differ.
#[test]
fn a_shared_name_makes_every_class_of_its_file_depend_on_the_reader() {
    let archives = jdk();
    let mut fixture = TestDb::new();
    let file = stubs(&mut fixture, &archives, STUBS);
    let db = fixture.db();
    let depends = |tid| source_refs_depend_on_reader(db, tid);
    assert!(depends(source_class(db, file, "p", &["C"])));
    assert!(depends(source_class(db, file, "p", &["L"])));
    assert!(!depends(source_class(db, FileId::new(1), "", &["App"])));

    let mut fixture = TestDb::new();
    let (_, builtin) = fixture.add_kotlin("package kotlin\nclass Int");
    let (_, kotlin) = fixture.add_kotlin("class K");
    let (_, java) = fixture.add_java("class J {}");
    fixture.seal_workspace();
    compile(
        &mut fixture,
        &[(builtin, "one")],
        [("one", depending(&[])), ("two", depending(&[]))],
    );
    let db = fixture.db();
    assert!(source_refs_depend_on_reader(
        db,
        source_class(db, kotlin, "", &["K"])
    ));
    assert!(!source_refs_depend_on_reader(
        db,
        source_class(db, java, "", &["J"])
    ));
}

/// A walk keeps the compilation it reads for where a source class can read
/// differently, and otherwise only the archive choices it makes.
#[test]
fn a_walk_keeps_what_it_depends_on() {
    for shared in [false, true] {
        let mut fixture = TestDb::new();
        let (_, common) = fixture.add_kotlin("expect class E");
        fixture.seal_workspace();
        let mut archives = Archives::new();
        let library = archives.add("library.jar", &[ClassFile::new("p/L")]);
        archives.add("second.jar", &[ClassFile::new("p/L")]);
        archives.install(&mut fixture);
        let jvm = Compilation {
            archives: reading(&[&library]).archives,
            ..if shared {
                refining(&["common"])
            } else {
                depending(&["common"])
            }
        };
        compile(
            &mut fixture,
            &[(common, "common")],
            [("common", refining(&[])), ("jvm", jvm)],
        );
        let db = fixture.db();
        let view = ClassViewKey::of_compilation(db, id("jvm")).jvm();
        let archives: &[u32] = &[0, 1];
        let copies = ViewDependence::Copies(ArchiveSet::new(db, archives));
        for (dependence, alone) in [
            (ViewDependence::None, view.pooled()),
            (copies, view.projected_for_walk(db, copies)),
            (ViewDependence::Compilation, view),
        ] {
            let walk = class_view_for_walk(db, view, dependence);
            assert_eq!(walk, if shared { view } else { alone }, "{shared}");
            assert_eq!(walk.source_view(), view.source_view());
            let pool = ClassViewKey::POOL;
            assert_eq!(class_view_for_walk(db, pool, dependence), pool);
        }
    }
}

/// Each change of the inputs in a warm database gives what a new database
/// gives, and names nothing shares need no memo of their own.
#[test]
fn changed_inputs_reconsider_the_shared_names() {
    use salsa::Setter as _;
    let mut archives = jdk();
    let patch: PathBuf = archives.add("patch.jar", &[ClassFile::new("p/L")]);
    let table_of = |patched: bool| {
        let patches: Arc<[PatchArchive]> = if patched {
            Arc::from([PatchArchive {
                module: "m".into(),
                path: patch.clone(),
            }])
        } else {
            Arc::default()
        };
        BTreeMap::from([
            (id("stubs"), depending(&[])),
            (
                id("app"),
                Compilation {
                    patches,
                    ..depending(&["stubs"])
                },
            ),
        ])
    };
    let (mut fixture, log) = Log::of_new_db();
    let (source, file) = fixture.add_java(STUBS);
    fixture.seal_workspace();
    let mut library = archives.entries.clone();
    library.remove(0);
    let (whole, library) = (archives.entries.clone(), library);
    super::set_classpath(&mut fixture, &library);
    let table = compile(&mut fixture, &[(file, "stubs")], []);
    table.set_compilations(fixture.db_mut()).to(table_of(false));
    let names = |fixture: &TestDb| {
        let db = fixture.db();
        let view = ClassViewKey::of_compilation(db, id("app"));
        [&["C"][..], &["L"]].map(|path| read(db, view, file, path))
    };
    let platform_reads = |fixture: &TestDb, expected: [&str; 2]| {
        log.runs("platform_class", || assert_eq!(names(fixture), expected))
    };
    assert_eq!(platform_reads(&fixture, ["0:p.C", "0:p.L"]), 0);
    table.set_compilations(fixture.db_mut()).to(table_of(true));
    assert_eq!(platform_reads(&fixture, ["0:p.C", "lib:p.L"]), 2);
    super::set_classpath(&mut fixture, &whole);
    assert_eq!(platform_reads(&fixture, ["lib:p.C", "lib:p.L"]), 2);
    table.set_compilations(fixture.db_mut()).to(table_of(false));
    platform_reads(&fixture, ["lib:p.C", "0:p.L"]);
    fixture.set_file_text(source, "package p; public class Renamed {}");
    assert_eq!(platform_reads(&fixture, ["0:p.C", "0:p.L"]), 0);
    fixture.set_file_text(source, STUBS);
    platform_reads(&fixture, ["lib:p.C", "0:p.L"]);
}

/// A read stopped at any of its queries leaves nothing wrong behind.
#[test]
fn a_cancelled_read_is_made_again() {
    let archives = jdk();
    let queries = cancel_at_each_query(
        |fixture| {
            stubs(fixture, &archives, STUBS);
        },
        |db| {
            let view = ClassViewKey::of_compilation(db, id("app"));
            [&["C"][..], &["C", "In"], &["L"]].map(|path| read(db, view, FileId::new(0), path))
        },
    );
    assert!(queries > 5, "{queries}");
}

#[test]
fn ct_sym_member_identity_and_cross_archive_owner_agree() {
    let dir = tempfile::tempdir().unwrap();
    let outer = ClassFile::new("p/Outer$Name");
    let child = ClassFile {
        inner: &[(
            "p/Outer$Name$Member$Name",
            "p/Outer$Name",
            "Member$Name",
            PUBLIC,
        )],
        ..ClassFile::new("p/Outer$Name$Member$Name")
    };
    let literal = ClassFile::new("p/Outer$Name$NotMember");
    let ct = crate::archive_fixture::jar(
        dir.path(),
        "ct.sym",
        &[
            (
                "P/java.base/module-info.sig",
                crate::archive_fixture::descriptor("java.base", &[], &[]),
            ),
            ("P/java.base/p/Outer$Name.sig", outer.bytes()),
            ("P/java.base/p/Outer$Name$Member$Name.sig", child.bytes()),
            ("P/java.base/p/Outer$Name$NotMember.sig", literal.bytes()),
        ],
    );
    let mut archives = Archives::new();
    let separate = archives.add("separate.jar", &[ClassFile::new("q/Outer$Name")]);
    archives.add(
        "member.jar",
        &[ClassFile {
            inner: &[(
                "q/Outer$Name$Member$Name",
                "q/Outer$Name",
                "Member$Name",
                PUBLIC,
            )],
            ..ClassFile::new("q/Outer$Name$Member$Name")
        }],
    );
    assert!(separate.exists());
    archives
        .entries
        .push(vlie_salsa::JarEntry::at_release(ct.path, ct.hash, 25));
    let mut fixture = TestDb::new();
    fixture.add_java("class Reader {}");
    fixture.seal_workspace();
    archives.install(&mut fixture);
    let db = fixture.db();
    let view = ClassViewKey::POOL;
    for (package, binary, names) in [
        ("p", "Outer$Name", &["Outer$Name"][..]),
        (
            "p",
            "Outer$Name$Member$Name",
            &["Outer$Name", "Member$Name"],
        ),
        ("p", "Outer$Name$NotMember", &["Outer$Name$NotMember"]),
        (
            "q",
            "Outer$Name$Member$Name",
            &["Outer$Name", "Member$Name"],
        ),
    ] {
        let id = resolve_binary_class(db, view, package, binary)
            .unwrap_or_else(|| panic!("{package}.{binary}"));
        assert_eq!(id.fqn(db).class_path.as_ref(), names);
        assert_eq!(
            vlie_declaration_index::type_decl(db, id).fqn(db),
            id.fqn(db)
        );
    }
    let outer = resolve_binary_class(db, view, "p", "Outer$Name").unwrap();
    assert!(
        vlie_declaration_index::declared_nested_type_id_in(db, view, outer, "Member$Name")
            .is_some()
    );
    assert!(
        vlie_declaration_index::declared_nested_type_id_in(db, view, outer, "NotMember").is_none()
    );
}

#[test]
fn a_shared_member_keeps_each_readers_owner_identity() {
    use vlie_declaration_index::{
        class_copies, class_copy_decl_of, method_type_param_owner_in_view, type_decl,
        type_decl_from, type_decl_in,
    };

    let mut archives = Archives::new();
    let literal = archives.add("literal.jar", &[ClassFile::new("p/Outer$Inner")]);
    let genuine = archives.add(
        "genuine.jar",
        &[
            ClassFile::new("p/Outer"),
            ClassFile {
                inner: &[("p/Outer$Inner", "p/Outer", "Inner", PUBLIC)],
                ..ClassFile::new("p/Outer$Inner")
            },
            ClassFile {
                inner: &[("p/Outer$Inner$Deep", "p/Outer$Inner", "Deep", PUBLIC)],
                signature: Some("<T:Ljava/lang/Object;>Ljava/lang/Object;"),
                methods: &[(PUBLIC, "method", "()V")],
                ..ClassFile::new("p/Outer$Inner$Deep")
            },
        ],
    );
    let mut fixture = TestDb::new();
    let (_, literal_reader) = fixture.add_java("class LiteralReader {}");
    let (_, genuine_reader) = fixture.add_java("class GenuineReader {}");
    let (_, kotlin_reader) = fixture.add_kotlin("class KotlinReader");
    fixture.seal_workspace();
    archives.install(&mut fixture);
    compile(
        &mut fixture,
        &[
            (literal_reader, "literal"),
            (genuine_reader, "genuine"),
            (kotlin_reader, "genuine"),
        ],
        [
            ("literal", reading(&[&literal, &genuine])),
            ("genuine", reading(&[&genuine, &literal])),
        ],
    );
    let db = fixture.db();
    let literal_path = &["Outer$Inner", "Deep"][..];
    let genuine_path = &["Outer", "Inner", "Deep"][..];
    let name = "Outer$Inner$Deep";
    for (view, expected) in [
        (ClassViewKey::POOL, literal_path),
        (ClassViewKey::of_archive(db, 0).unwrap(), literal_path),
        (ClassViewKey::of_archive(db, 1).unwrap(), genuine_path),
        (ClassViewKey::of_file(db, literal_reader), literal_path),
        (ClassViewKey::of_file(db, genuine_reader), genuine_path),
        (ClassViewKey::of_file(db, kotlin_reader), genuine_path),
    ] {
        let class = resolve_binary_class(db, view, "p", name).unwrap();
        assert_eq!(class.fqn(db).class_path.as_ref(), expected);
        assert_eq!(class_copies(db, class).len(), 1);
        assert_eq!(type_decl_in(db, view, class).fqn(db), class.fqn(db));
        let method = method_type_param_owner_in_view(db, view, class, 0).unwrap();
        let (owner, params) = type_decl_in(db, view, method)
            .bytecode_method_class_type_params(db)
            .unwrap();
        assert_eq!(owner, class);
        assert_eq!(params.len(), 1);
    }
    for (reader, expected) in [
        (literal_reader, literal_path),
        (genuine_reader, genuine_path),
        (kotlin_reader, genuine_path),
    ] {
        let view = ClassViewKey::of_file(db, reader);
        let class = resolve_binary_class(db, view, "p", name).unwrap();
        assert_eq!(
            type_decl_from(db, reader, class)
                .fqn(db)
                .class_path
                .as_ref(),
            expected
        );
        let method = method_type_param_owner_in_view(db, view, class, 0).unwrap();
        assert_eq!(
            type_decl_from(db, reader, method)
                .bytecode_method_class_type_params(db)
                .unwrap()
                .0,
            class
        );
    }
    let view = ClassViewKey::of_archive(db, 1).unwrap();
    let class = resolve_binary_class(db, view, "p", name).unwrap();
    let copy = &class_copies(db, class)[0];
    assert_eq!(
        class_copy_decl_of(db, class, copy)
            .fqn(db)
            .class_path
            .as_ref(),
        genuine_path
    );
    let method = method_type_param_owner_in_view(db, view, class, 0).unwrap();
    assert_eq!(
        type_decl(db, method)
            .bytecode_method_class_type_params(db)
            .unwrap()
            .0,
        class
    );
}
