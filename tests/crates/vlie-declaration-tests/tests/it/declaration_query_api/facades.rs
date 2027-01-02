// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Top-level Kotlin members of library facades, and when the workspace's own
//! source stands for a compiled facade.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use smol_str::SmolStr;
use vlie_declaration_index::decl_queries::classpath_facades;
use vlie_declaration_index::{
    ClassViewKey, classpath_package_member, classpath_package_members, source_facade_parts,
};
use vlie_salsa::{Compilation, Db, KotlincOptions, Language, ModuleAssignments, Name, TestDb};

use super::{
    Archives, ClassFile, Log, compile, depending, id, library_class, reading, shown, shown_all,
    source_class,
};

const MAIN: &str = "lib:lib.calls.CallablesKt";
const ONE: &str = "lib:lib.calls.Parts__PartsKt";
const TWO: &str = "lib:lib.calls.Parts__MorePartsKt";

fn friends(path: &Path) -> Arc<KotlincOptions> {
    Arc::new(KotlincOptions {
        friend_paths: vec![path.to_path_buf()],
        ..KotlincOptions::default()
    })
}

/// Kotlin names a library function as its source does, in the class that
/// kotlinc compiled it into, and reads an internal one only as a friend.
#[test]
fn package_members_have_their_kotlin_names_and_visibility() {
    let mut archives = Archives::new();
    let library = archives.fixture("kotlin-callables.jar");
    let mut fixture = TestDb::new();
    fixture.add_kotlin("class Use");
    fixture.seal_workspace();
    let owners = |fixture: &TestDb, view: fn(&dyn Db) -> ClassViewKey<'_>, package, name| {
        let db = fixture.db();
        let found = classpath_package_members(db, view(db), package, name);
        shown_all(db, found.map(|(tid, _)| tid))
    };
    let pool = |_: &dyn Db| ClassViewKey::POOL;
    assert!(owners(&fixture, pool, "lib.calls", "launch").is_empty());
    assert!(classpath_package_member(fixture.db(), "lib.calls", "launch").is_none());

    archives.install(&mut fixture);
    compile(
        &mut fixture,
        &[],
        [
            (
                "friend",
                Compilation {
                    kotlinc: Some(friends(&library)),
                    ..reading(&[&library])
                },
            ),
            ("other", reading(&[&library])),
            ("without", reading(&[])),
        ],
    );
    for (name, expected) in [
        ("launch", &[MAIN][..]),
        ("version", &[MAIN]),
        ("head", &[MAIN]),
        // `IntArray.total` and the two `Iterable.total` under JVM names of
        // their own.
        ("total", &[MAIN; 3]),
        ("sumOfInts", &[]),
        ("partOne", &[ONE]),
        ("partTwo", &[TWO]),
        ("internalLaunch", &[]),
        ("privateLaunch", &[]),
        // A type alias is no member of the facade, nor is a prefix a name.
        ("Names", &[]),
        ("laun", &[]),
        ("launches", &[]),
    ] {
        assert_eq!(
            owners(&fixture, pool, "lib.calls", name),
            expected,
            "{name}"
        );
        assert_eq!(
            classpath_package_member(fixture.db(), "lib.calls", name).is_some(),
            !expected.is_empty()
        );
    }
    for package in ["lib", "lib.call", "lib.calls.more", ""] {
        assert!(
            owners(&fixture, pool, package, "launch").is_empty(),
            "{package}"
        );
    }
    let of = |fixture: &TestDb, compilation: &str, name: &str| {
        let db = fixture.db();
        let view = ClassViewKey::of_kotlin_compilation(db, id(compilation));
        classpath_package_members(db, view, "lib.calls", name).count()
    };
    assert_eq!(of(&fixture, "friend", "internalLaunch"), 1);
    assert_eq!(of(&fixture, "friend", "privateLaunch"), 0);
    assert_eq!(of(&fixture, "other", "internalLaunch"), 0);
    assert_eq!(of(&fixture, "other", "launch"), 1);
    assert_eq!(of(&fixture, "without", "launch"), 0);
}

/// A name in a package without Kotlin classes builds no table of members,
/// and the names of one package share theirs.
#[test]
fn only_a_kotlin_package_gets_a_table_of_its_members() {
    let mut archives = Archives::new();
    archives.fixture("kotlin-callables.jar");
    let (mut fixture, log) = Log::of_new_db();
    fixture.seal_workspace();
    archives.install(&mut fixture);
    let tables = |package: &str, names: &[&str]| {
        log.runs("classpath_facade_members", || {
            for name in names {
                let members =
                    classpath_package_members(fixture.db(), ClassViewKey::POOL, package, name);
                members.for_each(drop);
            }
        })
    };
    assert_eq!(tables("no.such", &["launch"]), 0);
    assert_eq!(tables("lib.calls", &["launch", "total", "absent"]), 1);
    assert_eq!(tables("lib.calls", &["version"]), 0);
}

/// An archive without module metadata can hold a facade under any class
/// name, so its classes are read, and a Java class among them is none.
#[test]
fn an_archive_without_module_metadata_has_its_facades_found_by_reading() {
    let mut archives = Archives::new();
    archives.fixture("kotlin-renamed-facade.jar");
    archives.add("java.jar", &[ClassFile::new("lib/tools/Plain")]);
    let mut fixture = TestDb::new();
    fixture.seal_workspace();
    archives.install(&mut fixture);
    let db = fixture.db();
    let facades = classpath_facades(
        db,
        Name::new(db, SmolStr::new("lib.tools")),
        ClassViewKey::POOL,
    );
    assert_eq!(shown_all(db, facades), ["lib:lib.tools.Tools"]);
    let pick = classpath_package_members(db, ClassViewKey::POOL, "lib.tools", "pick");
    assert_eq!(pick.count(), 5, "five overloads, one with a JVM name");
}

struct Output {
    archives: Archives,
    library: PathBuf,
}

/// The workspace compiles `facades` in the compilation `library`, whose
/// class output can be the archive of the compiled ones, and another source
/// file in `elsewhere`. Gives what `app`, which depends on `library`,
/// `stranger`, which doesn't, `library` itself and the pool see.
fn seen(
    output: &Output,
    facades: &[&str],
    compiled_by: Option<&str>,
    library: Compilation,
) -> [Vec<String>; 4] {
    let mut fixture = TestDb::new();
    let mut files = Vec::new();
    for name in facades {
        let text = format!("@file:JvmName(\"{name}\")\npackage lib.calls\nfun own() {{}}");
        let (_, file) = fixture.add_kotlin(&text);
        files.extend(compiled_by.map(|compilation| (file, compilation)));
    }
    fixture.seal_workspace();
    output.archives.install(&mut fixture);
    let path = output.library.as_path();
    compile(
        &mut fixture,
        &files,
        [
            ("library", library),
            ("elsewhere", reading(&[path])),
            (
                "app",
                Compilation {
                    depends_on: vec![id("library"), id("elsewhere")],
                    ..reading(&[path])
                },
            ),
            ("stranger", reading(&[path])),
        ],
    );
    let db = fixture.db();
    let package = Name::new(db, SmolStr::new("lib.calls"));
    let read = |view| {
        let mut names = shown_all(db, classpath_facades(db, package, view));
        names.sort_unstable();
        names
    };
    let of = |name| read(ClassViewKey::of_kotlin_compilation(db, id(name)));
    [
        of("app"),
        of("stranger"),
        of("library"),
        read(ClassViewKey::POOL),
    ]
}

fn output() -> Output {
    let mut archives = Archives::new();
    let library = archives.fixture("kotlin-callables.jar");
    Output { archives, library }
}

/// The class output of a compilation holds its own source files compiled.
/// Where the source is visible, the compiled facade would declare each
/// member twice.
#[test]
fn a_visible_source_facade_replaces_its_compiled_class() {
    let output = output();
    let written_to = |path: &Path| Compilation {
        class_output_dir: Some(path.to_path_buf()).into(),
        ..reading(&[&output.library])
    };
    let all = || vec![MAIN.to_owned(), TWO.to_owned(), ONE.to_owned()];
    let parts = || vec![TWO.to_owned(), ONE.to_owned()];
    let own = || written_to(&output.library);

    let replaced = seen(&output, &["CallablesKt"], Some("library"), own());
    // `stranger` sees no source, so the archive is all it has.
    assert_eq!(replaced, [parts(), all(), parts(), parts()]);
    // Both parts of a multi-file class are one class to its callers.
    let replaced = seen(&output, &["Parts"], Some("library"), own());
    let main = || vec![MAIN.to_owned()];
    assert_eq!(replaced, [main(), all(), main(), main()]);

    let whole = [all(), all(), all(), all()];
    let other = output.library.with_file_name("other.jar");
    for (case, facades, compiled_by, library) in [
        ("another name", "OtherKt", Some("library"), own()),
        (
            "another compilation",
            "CallablesKt",
            Some("elsewhere"),
            own(),
        ),
        ("no compilation", "CallablesKt", None, own()),
        (
            "another output",
            "CallablesKt",
            Some("library"),
            written_to(&other),
        ),
        (
            "no output",
            "CallablesKt",
            Some("library"),
            reading(&[&output.library]),
        ),
    ] {
        let seen = seen(&output, &[facades], compiled_by, library);
        assert_eq!(seen, whole, "{case}");
    }
    let none = seen(&output, &[], Some("library"), own());
    assert_eq!(none, whole);
}

/// kotlinc writes to its last `-d`. A path that reaches the archive through
/// `.` and `..` is the same archive.
#[test]
fn the_kotlinc_output_option_names_the_class_output() {
    let output = output();
    let path = output.library.to_str().unwrap();
    let (dir, file) = path.rsplit_once('/').unwrap();
    let indirect = format!("{dir}/./more/../{file}");
    let equals = format!("-d={path}");
    let other = "/other.jar";
    for (args, matches) in [
        (&["-d", path][..], true),
        (&[&equals], true),
        (&["-Xfoo", "-d", &indirect, "a.kt"], true),
        (&["-d", other, "-d", path], true),
        (&["-d", path, "-d", other], false),
        (&[&equals, "-d=/other.jar"], false),
        // An option without a value names nothing.
        (&["-d", path, "-d"], true),
        (&["-d"], false),
        (&["-destination", path], false),
        (&[path], false),
        (&["-d", ""], false),
        (&["-d", &format!("../{file}")], false),
        (&[], false),
    ] {
        let library = Compilation {
            kotlinc: Some(Arc::new(KotlincOptions {
                raw_args: args.iter().map(|arg| (*arg).to_owned()).collect(),
                ..KotlincOptions::default()
            })),
            ..reading(&[&output.library])
        };
        let [app, ..] = seen(&output, &["CallablesKt"], Some("library"), library);
        assert_eq!(!app.contains(&MAIN.to_owned()), matches, "{args:?}");
    }
}

/// kotlinc merges the files of one module that name one multi-file class.
/// Java sees the members of every part in path order.
#[test]
fn a_source_facade_has_the_parts_of_its_module() {
    let mut fixture = TestDb::new();
    let multifile =
        |text: &str| format!("@file:JvmMultifileClass\n@file:JvmName(\"Api\")\npackage p\n{text}");
    let mut add = |path: &str, text: &str| fixture.add_file_at(path, text, Language::Kotlin).1;
    let late = add("one/z.kt", &multifile("fun z() {}"));
    let early = add("one/a.kt", &multifile("fun a() {}\nclass Api2"));
    let other = add("two/a.kt", &multifile("fun other() {}"));
    let single = add("one/Single.kt", "package p\nfun s() {}");
    let silent = add("one/Api3.kt", "package p\nclass Api3 { class Api }");
    fixture.seal_workspace();
    let module = |file| (file, if file == other { "two" } else { "one" }.into());
    let assignments = ModuleAssignments::new(
        fixture.db(),
        [late, early, other, single, silent].map(module).into(),
        BTreeMap::new(),
    );
    fixture.db_mut().set_module_assignments(assignments);
    let db = fixture.db();
    for (file, path, expected) in [
        (late, &["Api"][..], &["1:p.Api", "0:p.Api"][..]),
        (early, &["Api"], &["1:p.Api", "0:p.Api"]),
        (other, &["Api"], &["2:p.Api"]),
        (single, &["SingleKt"], &["3:p.SingleKt"]),
        // A class, a member class and a facade that isn't there.
        (early, &["Api2"], &["1:p.Api2"]),
        (silent, &["Api3", "Api"], &["4:p.Api3.Api"]),
        (silent, &["Api3Kt"], &["4:p.Api3Kt"]),
    ] {
        let parts = source_facade_parts(db, source_class(db, file, "p", path));
        assert_eq!(shown_all(db, parts), expected, "{path:?}");
    }
    let library = library_class(db, "p", &["Api"]);
    assert_eq!(
        source_facade_parts(db, library),
        [library],
        "{}",
        shown(db, library)
    );
}

/// Adding the class output of a compilation after the facades were read
/// gives what a database that always had it gives.
#[test]
fn a_changed_compilation_table_reconsiders_its_facades() {
    let output = output();
    let mut fixture = TestDb::new();
    let (_, file) =
        fixture.add_kotlin("@file:JvmName(\"CallablesKt\")\npackage lib.calls\nfun own() {}");
    fixture.seal_workspace();
    output.archives.install(&mut fixture);
    let table = compile(&mut fixture, &[(file, "main")], [("main", depending(&[]))]);
    let launches = |fixture: &TestDb| {
        let db = fixture.db();
        let view = ClassViewKey::of_file(db, file);
        classpath_package_members(db, view, "lib.calls", "launch").count()
    };
    assert_eq!(launches(&fixture), 1);
    let owning = Compilation {
        class_output_dir: Some(output.library.clone()).into(),
        ..depending(&[])
    };
    use salsa::Setter as _;
    table
        .set_compilations(fixture.db_mut())
        .to([(id("main"), owning)].into());
    assert_eq!(launches(&fixture), 0);
    table
        .set_compilations(fixture.db_mut())
        .to([(id("main"), depending(&[]))].into());
    assert_eq!(launches(&fixture), 1);
}
