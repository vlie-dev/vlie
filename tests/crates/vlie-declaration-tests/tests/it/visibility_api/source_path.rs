// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How a file of a source path ranks, and who reads it from source.
//!
//! javac reads a class it compiles nothing of from the first `-sourcepath`
//! entry that holds it, and every dependent of the compilation reads what it
//! wrote into its output.

use vlie_declaration_visibility::{
    compilation_distance, compilation_of_file, compilation_sees, reads_from_source,
};
use vlie_salsa::{FileId, SourcePaths};

use super::{World, id, names};

/// The distance of a file on the reader's first own source path entry.
const OWN: u32 = u32::MAX / 2;
const THROUGH_OUTPUT: u32 = u32::MAX - 2;
const OTHER_MODULE: u32 = u32::MAX;

/// `app`, whose `main` reads `extra` and `lib`, and three directories of
/// sources nobody compiles: `own`, `kit` and `far`.
struct Sources {
    world: World,
    own: FileId,
    kit: FileId,
    far: FileId,
}

fn sources() -> Sources {
    let mut world = World::default();
    world.compile("app/main", &["app/extra", "lib/main"]);
    world.compile("app/extra", &[]);
    world.compile("app/apart", &[]);
    world.compile("lib/main", &[]);
    world.compile("lib/spare", &[]);
    world.depend("app", &["lib"]);
    world.depend("lib", &[]);
    let own = world.add("app", "src/own/A.java", "class A {}");
    let kit = world.add("app", "src/kit/B.java", "class B {}");
    let far = world.add("lib", "src/far/C.java", "class C {}");
    world.source_paths(
        &[
            ("app/main", Some(&["src/own", "src"])),
            ("app/extra", Some(&["src/kit"])),
            ("app/apart", None),
            ("lib/main", Some(&["src/far"])),
            ("lib/spare", Some(&["src/spare"])),
        ],
        &[own, kit, far],
    );
    Sources {
        world,
        own,
        kit,
        far,
    }
}

/// The entries rank in their order after every compilation the reader
/// depends on, and a file only a dependency's source path holds comes out of
/// that dependency's output.
#[test]
fn a_source_path_file_ranks_by_who_reads_it() {
    let Sources {
        mut world,
        own,
        kit,
        far,
    } = sources();
    let compiled = world.add("app/apart", "src/own/Compiled.java", "class D {}");
    let depended = world.add("app/extra", "src/own/Depended.java", "class E {}");
    let of_lib = world.add("lib/spare", "src/own/Lib.java", "class F {}");
    let db = world.seal();
    let rank = |reader: &str, file| compilation_distance(db, &id(reader), file);

    assert_eq!(rank("app/main", own), Some(OWN));
    assert_eq!(rank("app/main", kit), Some(OWN + 1));
    assert_eq!(rank("app/main", far), Some(OWN + 1));
    assert_eq!(rank("app/extra", kit), Some(OWN));
    assert_eq!(rank("app/extra", own), None);
    assert_eq!(rank("app/extra", far), None, "`extra` reads no `lib`");
    assert_eq!(rank("app/apart", own), None);

    // A file another compilation of the module compiles is read from source
    // only where no dependency compiles it.
    assert_eq!(rank("app/main", compiled), Some(OWN));
    assert_eq!(rank("app/main", depended), Some(1));
    assert_eq!(rank("app/main", of_lib), Some(OTHER_MODULE));
}

/// An entry holds the files below its directory, by whole segments and with
/// or without a slash at its end.
#[test]
fn an_entry_holds_the_files_below_its_directory() {
    for (entry, path, held) in [
        ("kit", "kit/p/A.java", true),
        ("kit/", "kit/p/A.java", true),
        ("kit", "kitten/A.java", false),
        ("kit/p", "kit/A.java", false),
        ("kit", "src/kit/A.java", false),
        ("/", "/p/A.java", true),
        ("/", "p/A.java", false),
        ("", "p/A.java", true),
    ] {
        let mut world = World::default();
        world.compile("app/main", &[]);
        let file = world.add("app", path, "class A {}");
        world.source_paths(&[("app/main", Some(&[entry]))], &[file]);
        let db = world.seal();
        let distance = compilation_distance(db, &id("app/main"), file);
        assert_eq!(distance, held.then_some(OWN), "{path} in {entry:?}");
    }
}

/// A source path file of a compilation the reader depends on is a class of
/// that compilation's output.
#[test]
fn a_dependencys_source_path_is_read_through_its_output() {
    let mut world = World::default();
    world.compile("app/test", &["app/main"]);
    world.compile("app/main", &["lib/main"]);
    world.compile("app/apart", &[]);
    world.compile("lib/main", &[]);
    world.compile("lib/other", &[]);
    world.tests.insert(id("lib/other"));
    for module in ["app", "lib", "bare"] {
        world.depend(module, &[]);
    }
    let kit = world.add("app", "kit/A.java", "class A {}");
    let lib = world.add("lib", "libkit/A.java", "class A {}");
    let tests_only = world.add("lib", "testkit/A.java", "class A {}");
    let bare = world.add("bare", "barekit/A.java", "class A {}");
    let stray = world.add("", "stray/A.java", "class A {}");
    world.source_paths(
        &[
            ("app/main", Some(&["kit"])),
            ("lib/main", Some(&["libkit"])),
            ("lib/other", Some(&["testkit"])),
        ],
        &[kit, lib, tests_only, bare, stray],
    );
    let db = world.seal();
    let rank = |reader: &str, file| compilation_distance(db, &id(reader), file);
    assert_eq!(rank("app/test", kit), Some(THROUGH_OUTPUT));
    assert_eq!(rank("app/apart", kit), None);
    assert_eq!(rank("app/main", lib), Some(OTHER_MODULE));
    assert_eq!(rank("app/test", lib), Some(OTHER_MODULE));
    assert_eq!(rank("app/main", tests_only), None, "no edge reads a test");
    assert_eq!(
        rank("app/main", bare),
        Some(OTHER_MODULE),
        "a module without a recorded compilation is seen whole"
    );
    assert_eq!(rank("app/main", stray), None, "nothing says who reads it");
}

/// A compilation without arguments of its own reads its module's source
/// path, and one of no known module the default's.
#[test]
fn a_compilation_inherits_a_source_path() {
    let mut world = World::default();
    world.compile("app/main", &[]);
    world.compile("app/plain", &[]);
    world.compile("other/main", &[]);
    world.compile("stray/main", &[]);
    world.depend("app", &[]);
    world.depend("other", &[]);
    let file = world.add("", "kit/A.java", "class A {}");
    let paths = SourcePaths::builder(
        [("app".into(), names(&["kit"]))].into(),
        Some(names(&["none", "kit"])),
        [file].into(),
    )
    .by_compilation([(id("app/plain"), None)].into())
    .new(world.db.db());
    world.db.set_source_paths(paths);
    let db = world.seal();
    let rank = |reader: &str| compilation_distance(db, &id(reader), file);
    assert_eq!(rank("app/main"), Some(OWN));
    assert_eq!(rank("app/plain"), None);
    assert_eq!(rank("other/main"), None);
    assert_eq!(rank("stray/main"), Some(OWN + 1));
}

/// A source path file reads as the compilation that reads it: its module's
/// `main` where several do, else the first by name.
#[test]
fn a_source_path_file_reads_as_a_compilation_that_holds_it() {
    let cases: &[(&[&str], Option<&str>)] = &[
        (&["app/main", "app/a", "app/z"], Some("app/main")),
        (&["app/z", "app/a"], Some("app/a")),
        (&["app/z"], Some("app/z")),
        // No source path of its module holds it, so it reads as any other
        // file of the module does.
        (&["lib/main"], Some("app/main")),
    ];
    for (readers, expected) in cases {
        let mut world = World::default();
        for name in ["app/a", "app/main", "app/z", "lib/main"] {
            world.compile(name, &[]);
        }
        let file = world.add("app", "kit/A.java", "class A {}");
        let entries: Vec<(&str, Option<&[&str]>)> = readers
            .iter()
            .map(|reader| (*reader, Some(&["kit"][..])))
            .collect();
        world.source_paths(&entries, &[file]);
        let db = world.seal();
        assert_eq!(
            compilation_of_file(db, file),
            expected.map(id),
            "{readers:?}"
        );
    }
}

/// Only a compilation that compiles the file, or finds it on its own source
/// path before any output, attributes its source.
#[test]
fn a_class_is_read_from_source_by_its_compiler_and_its_source_path() {
    let Sources {
        mut world,
        own,
        kit,
        far,
    } = sources();
    let main = world.file("app/main");
    let twin = world.file("app/main");
    let extra = world.file("app/extra");
    let apart = world.file("app/apart");
    let depended = world.add("app/extra", "src/own/Depended.java", "class E {}");
    let stray = world.file("");
    let other_stray = world.file("");
    let db = world.seal();
    let cases = [
        (main, twin, true),
        (main, main, true),
        (main, extra, false),
        (main, own, true),
        (main, kit, true),
        (main, far, true),
        // On the source path, but a dependency compiles it.
        (main, depended, false),
        (extra, kit, true),
        (extra, own, false),
        (apart, own, false),
        (main, stray, false),
        (stray, other_stray, true),
        (stray, main, false),
    ];
    for (reader, file, expected) in cases {
        assert_eq!(
            reads_from_source(db, reader, file),
            expected,
            "{reader:?} reads {file:?}"
        );
    }
    assert!(compilation_sees(db, stray, main), "seen, but not compiled");
}
