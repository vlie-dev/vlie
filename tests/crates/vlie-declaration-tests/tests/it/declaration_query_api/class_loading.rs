// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whether a compiler reads a class file, and what it reads from it.

use std::collections::BTreeMap;
use std::sync::Arc;

use vlie_core::{JavaVersion, TargetVersions};
use vlie_declaration_index::{
    ClassViewKey, class_file_unreadable, classpath_class_missing_dependency,
    classpath_class_unloadable, declared_nested_type_id_in, declaring_language,
    is_internal_proprietary,
};
use vlie_salsa::{
    CompilerOptions, DeclOrigin, FileId, FqName, JavacOptions, Language, LanguageVersions, TestDb,
    TypeId,
};

use super::{
    Archives, ClassFile, PUBLIC, compile, library_class, reading, set_classpath, source_class,
};

fn target(fixture: &mut TestDb, versions: TargetVersions) {
    let input = LanguageVersions::new(fixture.db(), BTreeMap::new(), versions);
    fixture.db_mut().set_language_versions(input);
}

/// javac N reads class files up to version N + 44, warns of the next one and
/// refuses any later one, and reads malformed text only below source level 22
/// (`ClassReader.readClassFile`, `Feature.WARN_ON_ILLEGAL_UTF8`).
#[test]
fn javac_refuses_class_files_by_version_and_text() {
    let version = |major, name| ClassFile {
        major,
        ..ClassFile::new(name)
    };
    let malformed = ClassFile {
        fields: &[(PUBLIC, "field", "I")],
        ..ClassFile::new("p/Malformed")
    }
    .bytes();
    let at = malformed
        .windows(5)
        .position(|text| text == b"field")
        .unwrap();
    let mut bytes = malformed;
    bytes[at] = 0xff;
    let mut archives = Archives::new();
    archives.add(
        "versions.jar",
        &[
            version(65, "p/Same"),
            version(66, "p/Next"),
            version(67, "p/Later"),
        ],
    );
    archives.add_raw(
        "text.jar",
        &[
            ("p/Malformed.class".into(), bytes),
            ("p/Cut.class".into(), vec![0xca, 0xfe, 0xba, 0xbe, 0, 0]),
        ],
    );
    let mut fixture = TestDb::new();
    let (_, from) = fixture.add_java("class Use {}");
    fixture.seal_workspace();
    archives.install(&mut fixture);
    for (java, class, expected) in [
        (21, "Same", None),
        (21, "Next", None),
        (
            21,
            "Later",
            Some("class file has wrong version 67.0, should be 65.0"),
        ),
        (21, "Malformed", None),
        (22, "Malformed", Some("bad UTF-8 byte sequence")),
        // A file that gives no declaration is the unloadable class instead.
        (21, "Cut", None),
        (21, "Absent", None),
    ] {
        target(
            &mut fixture,
            TargetVersions {
                java: JavaVersion(java),
                java_compiler: JavaVersion(java),
                ..TargetVersions::default()
            },
        );
        let db = fixture.db();
        let tid = library_class(db, "p", &[class]);
        assert_eq!(
            class_file_unreadable(db, tid, from).as_deref(),
            expected,
            "{class} at {java}"
        );
        assert_eq!(
            classpath_class_unloadable(db, from, tid),
            class == "Cut",
            "{class} at {java}"
        );
    }
}

/// Only a selected platform class in an exported package of the
/// `jdk.unsupported` module is proprietary. The source-8 runtime-image
/// package classification is exercised by the compiler-judged fixture.
#[test]
fn only_the_runtime_image_has_proprietary_classes() {
    let mut archives = Archives::new();
    archives.add(
        "shims.jar",
        &[ClassFile::new("sun/misc/Shim"), ClassFile::new("p/Library")],
    );
    let dir = tempfile::tempdir().unwrap();
    let platform = crate::archive_fixture::jar(
        dir.path(),
        "ct.sym",
        &[
            (
                "P/jdk.unsupported/module-info.sig",
                crate::archive_fixture::descriptor("jdk.unsupported", &[], &[("sun.misc", &[])]),
            ),
            (
                "P/jdk.unsupported/sun/misc/Unsafe.sig",
                ClassFile::new("sun/misc/Unsafe").bytes(),
            ),
            (
                "P/java.base/sun/security/jca/Providers.sig",
                ClassFile::new("sun/security/jca/Providers").bytes(),
            ),
            (
                "P/java.base/java/util/List.sig",
                ClassFile::new("java/util/List").bytes(),
            ),
        ],
    );
    archives.entries.push(vlie_salsa::JarEntry::at_release(
        platform.path,
        platform.hash,
        25,
    ));
    let mut fixture = TestDb::new();
    let (_, from) = fixture.add_java("package sun.misc; class Own {}");
    fixture.seal_workspace();
    archives.install(&mut fixture);
    let marked = |fixture: &TestDb| -> Vec<String> {
        let db = fixture.db();
        [
            library_class(db, "sun.misc", &["Unsafe"]),
            library_class(db, "sun.misc", &["Shim"]),
            library_class(db, "sun.misc", &["Absent"]),
            library_class(db, "sun.security.jca", &["Providers"]),
            library_class(db, "java.util", &["List"]),
            library_class(db, "p", &["Library"]),
            source_class(db, from, "sun.misc", &["Own"]),
        ]
        .into_iter()
        .filter(|&tid| is_internal_proprietary(db, tid, from))
        .map(|tid| tid.fqn(db).display())
        .collect()
    };
    let java = |version| TargetVersions {
        java: JavaVersion(version),
        ..TargetVersions::default()
    };
    target(&mut fixture, java(25));
    assert_eq!(marked(&fixture), ["sun.misc.Unsafe"]);

    let javac = JavacOptions {
        system: Some("/jdk".into()),
        ..JavacOptions::default()
    };
    let options = CompilerOptions::new(
        fixture.db(),
        BTreeMap::new(),
        BTreeMap::new(),
        Arc::new(javac),
        BTreeMap::new(),
        Arc::default(),
    );
    fixture.db_mut().set_compiler_options(options);
    assert_eq!(marked(&fixture), Vec::<String>::new());
}

/// The language of each kind of declaration. An unreadable class file says
/// nothing about its language.
#[test]
fn a_declaration_has_a_language_only_where_it_is_known() {
    let mut archives = Archives::new();
    archives.fixture("kotlin-fixtures.jar");
    archives.fixture("java-fixtures.jar");
    archives.add_raw("bad.jar", &[("p/Bad.class".into(), vec![0; 4])]);
    let mut fixture = TestDb::new();
    let (_, java) = fixture.add_java("class J { <T> void m() {} }");
    let (_, kotlin) = fixture.add_kotlin("class K");
    fixture.seal_workspace();
    archives.install(&mut fixture);
    let db = fixture.db();
    let named = |origin| TypeId::new(db, origin, FqName::from_segments("", &["J"]));
    let anonymous = |file| DeclOrigin::Anonymous {
        file,
        top_level: Some(0),
        nesting: Box::default(),
        owner: vlie_salsa::BodyOwner::Member(0),
        inner: Box::default(),
        anon_index: 0,
    };
    let local = |file| DeclOrigin::Local {
        file,
        top_level: Some(0),
        nesting: Box::default(),
        owner: vlie_salsa::BodyOwner::Member(0),
        inner: Box::default(),
        local_index: 0,
    };
    for (tid, expected) in [
        (named(DeclOrigin::Source(java)), Some(Language::Java)),
        (named(DeclOrigin::Source(kotlin)), Some(Language::Kotlin)),
        (named(DeclOrigin::Source(FileId::new(9))), None),
        (named(anonymous(java)), Some(Language::Java)),
        (named(local(kotlin)), Some(Language::Kotlin)),
        (
            library_class(db, "com.example", &["KotlinDog"]),
            Some(Language::Kotlin),
        ),
        (
            library_class(db, "com.example", &["Dog"]),
            Some(Language::Java),
        ),
        (library_class(db, "p", &["Bad"]), None),
        (library_class(db, "p", &["Absent"]), None),
        (
            named(DeclOrigin::Schema {
                location: vlie_salsa::SchemaLocation {
                    file: kotlin,
                    top_level: Some(0),
                    nesting: Box::default(),
                    owner: vlie_salsa::BodyOwner::Member(0),
                    inner: Box::default(),
                    call: 0,
                },
                columns: Arc::from([]),
            }),
            Some(Language::Kotlin),
        ),
        (
            named(DeclOrigin::MethodTypeParams {
                file: java,
                top_level: 0,
                nesting: Box::default(),
                member_index: 0,
            }),
            None,
        ),
        (named(DeclOrigin::Error), None),
    ] {
        assert_eq!(
            declaring_language(db, ClassViewKey::POOL, tid),
            expected,
            "{:?}",
            tid.origin(db)
        );
    }
}

/// A compiler fails to load the copy of a class that its own compilation
/// reads, whatever another archive holds.
#[test]
fn a_class_is_unloadable_by_the_copy_its_reader_has() {
    let mut archives = Archives::new();
    let bad = archives.add_raw("bad.jar", &[("p/C.class".into(), vec![1, 2, 3])]);
    let good = archives.add("good.jar", &[ClassFile::new("p/C")]);
    let other = archives.add("other.jar", &[ClassFile::new("p/Other")]);
    let mut fixture = TestDb::new();
    let (_, broken) = fixture.add_java("class Broken {}");
    let (_, fine) = fixture.add_java("class Fine {}");
    let (_, neither) = fixture.add_java("class Neither {}");
    let (_, loose) = fixture.add_java("class Loose {}");
    fixture.seal_workspace();
    let unloadable = |fixture: &TestDb, from| {
        let db = fixture.db();
        classpath_class_unloadable(db, from, library_class(db, "p", &["C"]))
    };
    assert!(!unloadable(&fixture, loose), "no classpath");
    archives.install(&mut fixture);
    compile(
        &mut fixture,
        &[(broken, "broken"), (fine, "fine"), (neither, "neither")],
        [
            ("broken", reading(&[&bad, &good])),
            ("fine", reading(&[&good, &bad])),
            ("neither", reading(&[&other])),
        ],
    );
    assert!(unloadable(&fixture, broken));
    assert!(!unloadable(&fixture, fine));
    assert!(!unloadable(&fixture, neither), "reads no copy");
    // A file of no compilation reads the first copy of the pool.
    assert!(unloadable(&fixture, loose));
}

/// javac enters a member class named by the class file around it and then
/// fails to load it. kotlinc looks for the member's own class file
/// and finds no such class.
#[test]
fn java_alone_sees_a_member_class_without_a_class_file() {
    let outer = ClassFile {
        inner: &[
            ("p/Outer$Lost", "p/Outer", "Lost", PUBLIC),
            ("p/Outer$Kept", "p/Outer", "Kept", PUBLIC),
            // An entry for a class of another one names no member here.
            ("p/Other$Far", "p/Other", "Far", PUBLIC),
        ],
        ..ClassFile::new("p/Outer")
    };
    let mut archives = Archives::new();
    archives.add(
        "outer.jar",
        &[
            outer,
            ClassFile {
                inner: &[("p/Outer$Kept", "p/Outer", "Kept", PUBLIC)],
                ..ClassFile::new("p/Outer$Kept")
            },
        ],
    );
    let mut fixture = TestDb::new();
    let (_, java) = fixture.add_java("class J {}");
    let (_, kotlin) = fixture.add_kotlin("class K");
    fixture.seal_workspace();
    archives.install(&mut fixture);
    let db = fixture.db();
    for (from, path, resolves, unloadable) in [
        (java, &["Outer", "Lost"][..], true, true),
        (java, &["Outer", "Kept"], true, false),
        (java, &["Outer", "Far"], false, false),
        (java, &["Absent", "Lost"], false, false),
        (kotlin, &["Outer", "Lost"], false, false),
        (kotlin, &["Outer", "Kept"], true, false),
    ] {
        let (name, outer) = path.split_last().unwrap();
        let view = ClassViewKey::of_file(db, from);
        let found = declared_nested_type_id_in(db, view, library_class(db, "p", outer), name);
        assert_eq!(found.is_some(), resolves, "{path:?} from {from:?}");
        let tid = library_class(db, "p", path);
        assert_eq!(
            classpath_class_unloadable(db, from, tid),
            unloadable,
            "{path:?} from {from:?}"
        );
    }
    // Neither a top-level class nor a source class is such a member.
    for tid in [
        library_class(db, "p", &["Lost"]),
        library_class(db, "p", &[]),
        source_class(db, java, "p", &["Outer", "Lost"]),
    ] {
        assert!(!classpath_class_unloadable(db, java, tid));
    }
}

/// A class that no source and no archive declares is missing, whether the
/// class file gives the supertype type arguments or none, and a member class
/// is found through the classes around it (JLS 13.1).
#[test]
fn the_first_supertype_nothing_declares_is_missing() {
    let mut archives = Archives::new();
    let generic = ClassFile {
        interfaces: &["p/Known", "p/Box"],
        signature: Some("Ljava/lang/Object;Lp/Known<Ljava/lang/String;>;Lp/Box<Lp/Gone;>;"),
        ..ClassFile::new("p/Generic")
    };
    let interfaces = ClassFile {
        interfaces: &["p/Known", "p/First", "p/Second"],
        ..ClassFile::new("p/Interfaces")
    };
    let both = ClassFile {
        interfaces: &["p/First"],
        ..ClassFile::extending("p/Both", "p/Base")
    };
    archives.add(
        "library.jar",
        &[
            ClassFile::new("java/lang/Object"),
            ClassFile::new("p/Known"),
            ClassFile::new("p/Known$In"),
            ClassFile::extending("p/Fine", "p/Known"),
            ClassFile::extending("p/Member", "p/Known$In"),
            ClassFile::extending("p/NoMember", "p/Known$Out"),
            ClassFile::extending("p/SourceMember", "s/Outer$In$Deep"),
            ClassFile::extending("p/NoSourceMember", "s/Outer$In$Gone"),
            ClassFile::extending("p/Dollar", "s/Dollar$Name"),
            ClassFile::extending("NoPackage", "Gone$In"),
            generic,
            interfaces,
            both,
        ],
    );
    archives.add_raw("bad.jar", &[("p/Bad.class".into(), vec![0; 3])]);
    let mut fixture = TestDb::new();
    let (_, from) = fixture.add_kotlin("class Use");
    fixture.add_java("package s; public class Outer { static class In { class Deep {} } }");
    fixture.add_java("package s; public class Dollar$Name {}");
    fixture.seal_workspace();
    let missing = |fixture: &TestDb, package: &str, name: &str| {
        let db = fixture.db();
        classpath_class_missing_dependency(db, from, library_class(db, package, &[name]))
    };
    assert_eq!(missing(&fixture, "p", "Both"), None, "no classpath");
    archives.install(&mut fixture);
    for (package, name, expected) in [
        ("p", "Known", None),
        ("p", "Fine", None),
        ("p", "Member", None),
        ("p", "NoMember", Some("p.Known.Out")),
        ("p", "SourceMember", None),
        ("p", "NoSourceMember", Some("s.Outer.In.Gone")),
        ("p", "Dollar", None),
        ("", "NoPackage", Some("Gone.In")),
        // `Known<String>` is there and `Box<Gone>` isn't.
        ("p", "Generic", Some("p.Box")),
        ("p", "Interfaces", Some("p.First")),
        ("p", "Both", Some("p.Base")),
        ("p", "Bad", None),
        ("p", "Absent", None),
    ] {
        assert_eq!(
            missing(&fixture, package, name).as_deref(),
            expected,
            "{package}.{name}"
        );
    }

    // Once an archive supplies the class, the next missing one is named.
    archives.add("more.jar", &[ClassFile::new("p/Base")]);
    set_classpath(&mut fixture, &archives.entries);
    assert_eq!(missing(&fixture, "p", "Both").as_deref(), Some("p.First"));
}

/// The superclass is only present in a different compilation's archive.
/// A source declaration of the same name must also be visible to the reader.
#[test]
fn a_missing_dependency_is_checked_in_the_readers_scope() {
    let mut archives = Archives::new();
    let library = archives.add(
        "library.jar",
        &[
            ClassFile::extending("p/Child", "p/Base"),
            ClassFile::extending("p/Other", "s/Parent$Member"),
            ClassFile::extending("p/Backtick", "s/Odd$Name$Member$Name"),
        ],
    );
    let dependency = archives.add("dependency.jar", &[ClassFile::new("p/Base")]);
    let mut fixture = TestDb::new();
    let (_, complete) = fixture.add_kotlin("class Complete");
    let (_, incomplete) = fixture.add_kotlin("class Incomplete");
    let (_, source) =
        fixture.add_java("package s; public class Parent { public static class Member {} }");
    let (_, kotlin_source) =
        fixture.add_kotlin("package s\nclass `Odd$Name` { class `Member$Name` }");
    fixture.seal_workspace();
    archives.install(&mut fixture);
    let mut complete_compilation = reading(&[&library, &dependency]);
    complete_compilation.depends_on.push(super::id("source"));
    compile(
        &mut fixture,
        &[
            (complete, "complete"),
            (incomplete, "incomplete"),
            (source, "source"),
            (kotlin_source, "source"),
        ],
        [
            ("complete", complete_compilation),
            ("incomplete", reading(&[&library])),
            ("source", reading(&[])),
        ],
    );
    let db = fixture.db();
    for (name, missing) in [
        ("Child", "p.Base"),
        ("Other", "s.Parent.Member"),
        ("Backtick", "s.Odd.Name.Member.Name"),
    ] {
        let ty = library_class(db, "p", &[name]);
        assert_eq!(
            classpath_class_missing_dependency(db, complete, ty),
            None,
            "{name}"
        );
        assert_eq!(
            classpath_class_missing_dependency(db, incomplete, ty).as_deref(),
            Some(missing),
            "{name}"
        );
    }
    let bytecode = library_class(db, "p", &["Backtick"]);
    let decl =
        vlie_declaration_index::type_decl_in(db, ClassViewKey::of_file(db, complete), bytecode);
    let supertype = decl.binary_supertypes(db).unwrap().superclass.unwrap();
    assert_eq!(
        supertype.fqn(db).class_path.as_ref(),
        ["Odd$Name", "Member$Name"]
    );
}

#[test]
fn a_java_reader_requires_the_nested_dependency_class_file() {
    let mut archives = Archives::new();
    let partial = archives.add(
        "partial.jar",
        &[
            ClassFile {
                inner: &[("p/Outer$Inner", "p/Outer", "Inner", PUBLIC)],
                ..ClassFile::new("p/Outer")
            },
            ClassFile::extending("p/Child", "p/Outer$Inner"),
        ],
    );
    let complete = archives.add(
        "complete.jar",
        &[ClassFile {
            inner: &[("p/Outer$Inner", "p/Outer", "Inner", PUBLIC)],
            ..ClassFile::new("p/Outer$Inner")
        }],
    );
    let mut fixture = TestDb::new();
    let (_, missing) = fixture.add_java("class Missing {}");
    let (_, found) = fixture.add_java("class Found {}");
    fixture.seal_workspace();
    archives.install(&mut fixture);
    compile(
        &mut fixture,
        &[(missing, "partial"), (found, "complete")],
        [
            ("partial", reading(&[&partial])),
            ("complete", reading(&[&partial, &complete])),
        ],
    );
    let db = fixture.db();
    let child = library_class(db, "p", &["Child"]);
    assert_eq!(
        classpath_class_missing_dependency(db, missing, child).as_deref(),
        Some("p.Outer.Inner")
    );
    assert_eq!(classpath_class_missing_dependency(db, found, child), None);
}
