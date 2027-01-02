// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A library class that several archives hold: which copy a reader has, and
//! which readers can see it differently.

use std::path::PathBuf;
use std::sync::Arc;

use vlie_declaration_index::{
    ArchiveSet, ClassViewKey, ViewDependence, class_copies, class_copy_from, class_copy_in,
    copies_differ, hierarchy_copies_differ, is_friend_archive, later_copy_supertypes,
    own_view_dependence, type_decl, type_decl_from, type_decl_in,
};
use vlie_salsa::{Compilation, Db, FileId, KotlincOptions, TestDb, TypeId};

use super::{
    Archives, ClassFile, Log, PUBLIC, compile, id, library_class, reading, set_classpath, shown,
    shown_all, source_class,
};

const METHOD: &[(u16, &str, &str)] = &[(PUBLIC, "added", "()V")];

/// Three archives. `p.Moved` has another superclass in each, `p.Grown` only
/// another method in the second, and `p.Same` no difference.
fn three_archives() -> (Archives, [PathBuf; 3]) {
    let mut archives = Archives::new();
    let first = archives.add(
        "first.jar",
        &[
            ClassFile::extending("p/Moved", "p/A"),
            ClassFile::new("p/Grown"),
            ClassFile::new("p/Same"),
            ClassFile::new("p/A"),
        ],
    );
    let second = archives.add(
        "second.jar",
        &[
            ClassFile {
                interfaces: &["p/I"],
                ..ClassFile::extending("p/Moved", "p/B")
            },
            ClassFile {
                methods: METHOD,
                ..ClassFile::new("p/Grown")
            },
            ClassFile::new("p/Same"),
            ClassFile::new("p/B"),
            ClassFile {
                flags: 0x0601,
                ..ClassFile::new("p/I")
            },
        ],
    );
    let third = archives.add(
        "third.jar",
        &[
            ClassFile {
                interfaces: &["p/J"],
                ..ClassFile::extending("p/Moved", "p/B")
            },
            ClassFile {
                flags: 0x0601,
                ..ClassFile::new("p/J")
            },
        ],
    );
    (archives, [first, second, third])
}

fn class<'db>(db: &'db dyn Db, name: &str) -> TypeId<'db> {
    library_class(db, "p", &[name])
}

/// The superclass and interfaces of `name` as `from` reads them.
fn supertypes(db: &dyn Db, from: FileId, name: &str) -> Vec<String> {
    let decl = type_decl_from(db, from, class(db, name));
    let supertypes = decl.binary_supertypes(db).unwrap_or_default();
    shown_all(db, supertypes.iter())
}

/// Two archives with one class make a memoized read of it depend on its
/// reader. Only a difference in the supertypes makes a walk depend on it.
#[test]
fn a_view_matters_to_a_walk_only_where_supertypes_differ() {
    let (archives, _) = three_archives();
    let mut fixture = TestDb::new();
    let (_, file) = fixture.add_java("package p; public class Own {}");
    fixture.seal_workspace();
    archives.install(&mut fixture);
    let db = fixture.db();
    let all: &[u32] = &[0, 1, 2];
    for (name, copies, differ, dependence) in [
        (
            "Moved",
            all,
            true,
            ViewDependence::Copies(ArchiveSet::new(db, all)),
        ),
        ("Grown", &all[..2], true, ViewDependence::None),
        ("Same", &all[..2], true, ViewDependence::None),
        ("A", &all[..1], false, ViewDependence::None),
        ("J", &all[2..], false, ViewDependence::None),
        ("Absent", &[], false, ViewDependence::None),
    ] {
        let tid = class(db, name);
        let held: Vec<u32> = class_copies(db, tid)
            .iter()
            .map(|copy| copy.jar_index)
            .collect();
        assert_eq!(held, copies, "{name}");
        assert_eq!(copies_differ(db, tid), differ, "{name}");
        assert_eq!(
            hierarchy_copies_differ(db, tid),
            dependence != ViewDependence::None,
            "{name}"
        );
        assert_eq!(own_view_dependence(db, tid), dependence, "{name}");
    }
    // Every supertype a later copy adds, once.
    assert_eq!(
        shown_all(db, later_copy_supertypes(db, class(db, "Moved"))),
        ["lib:p.B", "lib:p.I", "lib:p.J"]
    );
    assert!(later_copy_supertypes(db, class(db, "A")).is_empty());

    let own = source_class(db, file, "p", &["Own"]);
    assert!(class_copies(db, own).is_empty());
    assert!(!copies_differ(db, own));
    assert!(class_copy_from(db, file, own).is_none());
}

/// A class file that names a class the workspace also declares reads another
/// one in each compilation that sees the source. That holds for every copy,
/// and in no workspace without compilations.
#[test]
fn a_source_class_makes_the_library_class_naming_it_depend_on_its_reader() {
    let mut archives = Archives::new();
    let plain = ClassFile::new("p/Late");
    archives.add(
        "first.jar",
        &[
            ClassFile::extending("p/User", "s/Shared"),
            ClassFile::extending("p/Other", "s/Elsewhere"),
            plain,
        ],
    );
    archives.add("second.jar", &[ClassFile::extending("p/Late", "s/Shared")]);
    let mut fixture = TestDb::new();
    let (_, file) = fixture.add_java("package s; public class Shared {}");
    fixture.seal_workspace();
    archives.install(&mut fixture);
    let dependence = |fixture: &TestDb, name: &str| {
        let db = fixture.db();
        let tid = class(db, name);
        match own_view_dependence(db, tid) {
            ViewDependence::None => "none",
            ViewDependence::Copies(_) => "copies",
            ViewDependence::Compilation => "compilation",
        }
    };
    assert_eq!(dependence(&fixture, "User"), "none");
    assert_eq!(dependence(&fixture, "Late"), "copies");
    compile(
        &mut fixture,
        &[(file, "main")],
        [("main", Compilation::default())],
    );
    assert_eq!(dependence(&fixture, "User"), "compilation");
    assert_eq!(dependence(&fixture, "Late"), "compilation");
    assert_eq!(dependence(&fixture, "Other"), "none");
}

/// A compilation reads a class from the first archive of its own classpath.
/// Where it has none of them, the class has no copy, and a class file naming
/// it still reads the pool's first.
#[test]
fn a_reader_takes_the_first_copy_on_its_own_classpath() {
    let (archives, [first, second, third]) = three_archives();
    let mut fixture = TestDb::new();
    let files: [FileId; 5] = std::array::from_fn(|_| fixture.add_java("class Use {}").1);
    fixture.seal_workspace();
    archives.install(&mut fixture);
    let [ahead, behind, last, none, loose] = files;
    compile(
        &mut fixture,
        &[
            (ahead, "ahead"),
            (behind, "behind"),
            (last, "last"),
            (none, "none"),
        ],
        [
            ("ahead", reading(&[&first, &second])),
            ("behind", reading(&[&second, &first])),
            ("last", reading(&[&third])),
            ("none", reading(&[])),
        ],
    );
    let db = fixture.db();
    for (from, copy, extends) in [
        (ahead, Some(0), &["lib:p.A"][..]),
        (behind, Some(1), &["lib:p.B", "lib:p.I"]),
        (last, Some(2), &["lib:p.B", "lib:p.J"]),
        (none, None, &["lib:p.A"]),
        (loose, Some(0), &["lib:p.A"]),
    ] {
        let tid = class(db, "Moved");
        let view = ClassViewKey::of_file(db, from);
        let read = class_copy_from(db, from, tid);
        assert_eq!(read.as_ref().map(|copy| copy.jar_index), copy, "{from:?}");
        assert_eq!(read, class_copy_in(db, view, tid));
        assert_eq!(supertypes(db, from, "Moved"), extends, "{from:?}");
    }
    // A class of one archive has no copy either where that one is hidden.
    assert!(class_copy_from(db, last, class(db, "A")).is_none());
    assert!(class_copy_from(db, last, class(db, "J")).is_some());
}

/// A file's read and the read through its view are one declaration, and two
/// compilations that read one copy share it.
#[test]
fn a_file_reads_what_its_view_reads() {
    let (mut archives, [first, second, _]) = three_archives();
    let kotlin_library = archives.fixture("kotlin-fixtures.jar");
    let mut fixture = TestDb::new();
    let (_, java) = fixture.add_java("class J {}");
    let (_, kotlin) = fixture.add_kotlin("class K { val size = 1 }");
    let (_, common) = fixture.add_kotlin("class Common");
    fixture.seal_workspace();
    archives.install(&mut fixture);
    let archives = [first.as_path(), &second, &kotlin_library];
    compile(
        &mut fixture,
        &[(java, "java"), (kotlin, "kotlin"), (common, "common")],
        [
            ("java", reading(&archives)),
            ("kotlin", reading(&archives)),
            (
                "common",
                Compilation {
                    target_platform: vlie_core::TargetPlatform::Common,
                    ..reading(&archives)
                },
            ),
        ],
    );
    let db = fixture.db();
    let members = |decl: &vlie_declaration_index::TypeDecl| -> Vec<String> {
        decl.members(db)
            .iter()
            .map(|member| member.name.to_string())
            .collect()
    };
    for tid in [
        class(db, "Moved"),
        class(db, "A"),
        library_class(db, "com.example", &["DataPoint"]),
        source_class(db, java, "", &["J"]),
        source_class(db, kotlin, "", &["K"]),
    ] {
        for from in [java, kotlin, common] {
            let by_file = type_decl_from(db, from, tid);
            let by_view = type_decl_in(db, ClassViewKey::of_file(db, from), tid);
            assert_eq!(
                members(&by_file),
                members(&by_view),
                "{} from {from:?}",
                shown(db, tid)
            );
            assert_eq!(by_file.kind(db), by_view.kind(db));
        }
    }
    let same = class(db, "Same");
    let read = |from| type_decl_in(db, ClassViewKey::of_file(db, from).pooled(), same);
    assert!(Arc::ptr_eq(&type_decl(db, same), &read(kotlin)));
    assert!(Arc::ptr_eq(&read(common), &read(kotlin)));
}

/// kotlinc's `-Xfriend-paths` opens the internal members of an archive, and
/// the copy a compilation reads decides which archive that is.
#[test]
fn a_friend_archive_is_the_one_the_class_is_read_from() {
    let (archives, [first, second, third]) = three_archives();
    let mut fixture = TestDb::new();
    fixture.add_kotlin("class K");
    fixture.seal_workspace();
    archives.install(&mut fixture);
    let friends = |paths: &[&PathBuf], archives: &[&std::path::Path]| Compilation {
        kotlinc: Some(Arc::new(KotlincOptions {
            friend_paths: paths.iter().map(|path| path.to_path_buf()).collect(),
            ..KotlincOptions::default()
        })),
        ..reading(archives)
    };
    compile(
        &mut fixture,
        &[],
        [
            ("first", friends(&[&first], &[&first, &second])),
            ("second", friends(&[&first], &[&second, &first])),
            ("hidden", friends(&[&first], &[&third])),
            ("none", friends(&[], &[&first])),
            ("java", reading(&[&first])),
        ],
    );
    let db = fixture.db();
    let friend = |compilation: &str, name: &str| {
        let view = ClassViewKey::of_kotlin_compilation(db, id(compilation));
        is_friend_archive(db, view, class(db, name))
    };
    for (compilation, expected) in [
        ("first", true),
        ("second", false),
        ("hidden", false),
        ("none", false),
        ("java", false),
        ("unknown", false),
    ] {
        assert_eq!(friend(compilation, "Moved"), expected, "{compilation}");
    }
    assert!(friend("second", "A"), "only the first archive holds it");
    assert!(!is_friend_archive(db, ClassViewKey::POOL, class(db, "A")));
}

/// A changed classpath gives the answers a new database gives, and reads no
/// class file again that it has read.
#[test]
fn a_changed_classpath_rereads_no_class_file() {
    let (mut archives, _) = three_archives();
    archives.add("unrelated.jar", &[ClassFile::new("q/Unrelated")]);
    let build = |fixture: &mut TestDb, order: &[usize]| {
        let entries: Vec<_> = order
            .iter()
            .map(|&at| archives.entries[at].clone())
            .collect();
        set_classpath(fixture, &entries);
    };
    let read = |fixture: &TestDb| {
        let db = fixture.db();
        let names = ["Moved", "Grown", "Same", "A"];
        names.map(|name| {
            let tid = class(db, name);
            (
                supertypes(db, FileId::new(0), name),
                type_decl(db, tid).members(db).len(),
                hierarchy_copies_differ(db, tid),
                shown_all(db, later_copy_supertypes(db, tid)),
            )
        })
    };
    let (mut warm, log) = Log::of_new_db();
    warm.add_java("class Use {}");
    warm.seal_workspace();
    build(&mut warm, &[0, 1, 2]);
    read(&warm);
    for (order, reread) in [
        (&[0, 1, 2, 3][..], 0),
        // The position of an archive is part of the copy, so the moved
        // copies are declarations of their own: two of `Moved`, and two each
        // of `Grown`, `Same` and the one of `A`.
        (&[1, 0], 7),
        (&[1], 0),
        (&[], 0),
        (&[0, 1, 2], 0),
    ] {
        build(&mut warm, order);
        let mut fresh = TestDb::new();
        fresh.add_java("class Use {}");
        fresh.seal_workspace();
        build(&mut fresh, order);
        let mut answer = None;
        let ran = log.runs("class_copy_decl", || answer = Some(read(&warm)));
        assert_eq!(answer.unwrap(), read(&fresh), "{order:?}");
        assert_eq!(ran, reread, "{order:?}");
    }
}
