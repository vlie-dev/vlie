// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for multi-compilation archive views, platform releases, walk sharing, and view_matters.

use super::*;

/// A library class two archives hold with different superclasses is one type,
/// and each compilation walks the supertypes of the copy it reads, while a
/// class one archive holds is walked once for all.
#[test]
fn each_compilation_walks_the_supertypes_of_its_own_copy() {
    let reader = Arc::new(MemoryClasspathReader::new());
    let first = memory_archive(
        &reader,
        "first",
        &[
            ("lib/Base", class_file("lib/Base", "lib/X")),
            ("lib/X", class_file("lib/X", "java/lang/Object")),
            ("lib/Y", class_file("lib/Y", "java/lang/Object")),
        ],
    );
    let second = memory_archive(
        &reader,
        "second",
        &[("lib/Base", class_file("lib/Base", "lib/Y"))],
    );
    let (first_path, second_path) = (first.path.clone(), second.path.clone());
    let mut db = TestDb::new();
    db.db_mut()
        .set_classpath_reader(Some(Arc::clone(&reader) as Arc<dyn ClasspathReader>));
    let jars: Arc<[JarEntry]> = Arc::from(vec![first, second]);
    let classpath = ClasspathInput::new(db.db_mut(), jars);
    db.db_mut().set_classpath(classpath);
    let (_, one) = db.add_java("package p; class A {}");
    let (_, two) = db.add_java("package q; class B {}");
    db.seal_workspace();
    let (one_id, one_comp) = reading(":one", &[&first_path]);
    let (two_id, two_comp) = reading(":two", &[&second_path, &first_path]);
    let by_file = BTreeMap::from([(one, one_id.clone()), (two, two_id.clone())]);
    let compilations = BTreeMap::from([(one_id, one_comp), (two_id, two_comp)]);
    let input = FileCompilations::new(db.db(), by_file, compilations);
    db.db_mut().set_file_compilations(input);

    let db = db.db();
    let class = |name: &str| {
        let tid = classpath_type_id(db, "lib", name).expect("class resolves");
        bare(db, tid)
    };
    let supers = |view: ClassViewKey<'_>| -> Vec<String> {
        parameterized_supertypes(db, view, class("Base"))
            .iter()
            .filter_map(|t| match t.kind(db) {
                TypeKind::Applied { base, .. } => {
                    let fqn = base.fqn(db);
                    Some(format!("{}.{}", fqn.package, fqn.class_path.join(".")))
                }
                _ => None,
            })
            .collect()
    };
    let one_view = ClassViewKey::of_file(db, one);
    let two_view = ClassViewKey::of_file(db, two);
    assert!(
        supers(one_view).contains(&"lib.X".to_string()),
        "{:?}",
        supers(one_view)
    );
    assert!(
        supers(two_view).contains(&"lib.Y".to_string()),
        "{:?}",
        supers(two_view)
    );
    assert!(
        !supers(two_view).contains(&"lib.X".to_string()),
        "{:?}",
        supers(two_view)
    );
    let base_tid = classpath_type_id(db, "lib", "Base").unwrap();
    let x_tid = classpath_type_id(db, "lib", "X").unwrap();
    let y_tid = classpath_type_id(db, "lib", "Y").unwrap();
    assert_eq!(direct_supertypes(db, one_view, base_tid), vec![x_tid]);
    assert_eq!(direct_supertypes(db, two_view, base_tid), vec![y_tid]);
    assert_eq!(
        view_matters(db, x_tid),
        ViewDependence::None,
        "one archive holds `X`"
    );

    // Only the last, nested component depends on the archive order.
    let intersection = |parts| Type::new(db, TypeKind::Intersection(parts), Nullability::NotNull);
    let nested = intersection(Box::new([class("X"), class("Base")]));
    let ty = intersection(Box::new([class("X"), nested]));
    assert!(!parameterized_supertypes(db, one_view, ty).contains(&class("Y")));
    assert!(parameterized_supertypes(db, two_view, ty).contains(&class("Y")));
}

#[test]
fn intersection_supertypes_keep_arguments_and_first_visit_order() {
    let (mut db, _) = TestDb::single_java(
        "interface Root<T> {} interface Left<T> extends Root<T> {}
         interface Right<T> extends Root<T> {} interface A<T> extends Left<T> {}
         interface B<T> extends Right<T> {} class Value {}",
    );
    db.seal_workspace();
    let db = db.db();
    let make = |name, args| {
        Type::new(
            db,
            TypeKind::Applied {
                base: resolve_type_id(db, "", name).unwrap(),
                args,
                outer: None,
            },
            Nullability::NotNull,
        )
    };
    let value = make("Value", Box::new([]));
    let of_value = |name| make(name, Box::new([TypeArg::Invariant(value)]));
    let a = Type::new(db, of_value("A").kind(db).clone(), Nullability::Unknown);
    let ty = Type::new(
        db,
        TypeKind::Intersection(Box::new([a, of_value("B")])),
        Nullability::NotNull,
    );
    assert_eq!(
        &*parameterized_supertypes(db, ClassViewKey::POOL, ty),
        &["A", "Left", "Root", "B", "Right"].map(of_value),
    );
}

/// Java 21 inserts SequencedCollection between List and Collection.
/// Both compilations read the exact same multi-release archive path at
/// distinct platform releases (`Some(17)` vs `Some(21)`).
#[test]
fn list_hierarchy_respects_the_platform_release() {
    let reader = Arc::new(MemoryClasspathReader::new());
    let (jdk_17, jdk_21) = synthetic_release_platforms(&reader);
    let platform_path = jdk_17.path.clone();
    assert_eq!(jdk_17.path, jdk_21.path);
    let mut test = TestDb::new();
    test.db_mut()
        .set_classpath_reader(Some(Arc::clone(&reader) as Arc<dyn ClasspathReader>));
    let cp = ClasspathInput::new(test.db(), Arc::from([jdk_17, jdk_21]));
    test.db_mut().set_classpath(cp);
    test.seal_workspace();
    let platform = |name, release: u16| {
        let (id, mut c) = reading(name, &[]);
        c.platform = Some(PlatformArchive {
            path: platform_path.clone(),
            release: Some(release),
        });
        (id, c)
    };
    let input = FileCompilations::new(
        test.db(),
        BTreeMap::new(),
        BTreeMap::from([platform("old", 17), platform("new", 21)]),
    );
    test.db_mut().set_file_compilations(input);
    let db = test.db();
    let list = classpath_type_id(db, "java.util", "List").unwrap();
    assert!(hierarchy_copies_differ(db, list));
    let supers = |name| {
        supertype_names(
            db,
            ClassViewKey::of_compilation(db, reading(name, &[]).0),
            list,
        )
    };
    let old = supers("old");
    let new = supers("new");
    assert!(old.iter().any(|name| name == "java.util.Collection"));
    assert!(
        !old.iter()
            .any(|name| name == "java.util.SequencedCollection")
    );
    assert!(
        new.iter()
            .any(|name| name == "java.util.SequencedCollection"),
        "{new:?}"
    );
}

/// The first Java 21 compilation lacks the library that declares the
/// nested superclass. Its classpath must not truncate another reader's
/// chain from Base through Outer.Inner to ArrayList (JLS 4.10.2).
#[test]
fn shared_walk_keeps_nested_bytecode_supertypes_across_releases() {
    let reader = Arc::new(MemoryClasspathReader::new());
    let (jdk_17, jdk_21) = synthetic_release_platforms(&reader);
    let platform_path = jdk_17.path.clone();
    assert_eq!(jdk_17.path, jdk_21.path);
    let library = memory_archive(
        &reader,
        "nested",
        &[
            ("lib/Base", class_file("lib/Base", "lib/Outer$Inner")),
            ("lib/Outer", class_file("lib/Outer", "java/lang/Object")),
            (
                "lib/Outer$Inner",
                class_file("lib/Outer$Inner", "java/util/ArrayList"),
            ),
        ],
    );
    let outer_only = memory_archive(
        &reader,
        "outer-only",
        &[("lib/Outer", class_file("lib/Outer", "java/lang/Object"))],
    );
    let platform = |name, release: u16, archives: &[&Path]| {
        let (id, mut compilation) = reading(name, archives);
        compilation.platform = Some(PlatformArchive {
            path: platform_path.clone(),
            release: Some(release),
        });
        (id, compilation)
    };
    let compilations = BTreeMap::from([
        platform(":a", 21, &[]),
        platform(":b", 21, &[&library.path]),
        platform(":c", 17, &[&library.path]),
        platform(":d", 21, &[&outer_only.path]),
    ]);
    let mut test = TestDb::new();
    test.db_mut()
        .set_classpath_reader(Some(Arc::clone(&reader) as Arc<dyn ClasspathReader>));
    let jars = [jdk_17, library, jdk_21, outer_only];
    let cp = ClasspathInput::new(test.db(), Arc::from(jars));
    test.db_mut().set_classpath(cp);
    test.seal_workspace();
    let input = FileCompilations::new(test.db(), BTreeMap::new(), compilations);
    test.db_mut().set_file_compilations(input);
    let db = test.db();
    let view = |name| ClassViewKey::of_compilation(db, reading(name, &[]).0);
    let modern = base_supertypes(db, view(":b"));
    let old = base_supertypes(db, view(":c"));
    for chain in [&modern, &old] {
        assert!(chain.iter().any(|n| n == "lib.Outer.Inner"), "{chain:?}");
        assert!(chain.iter().any(|n| n == "java.util.List"), "{chain:?}");
    }
    let sequenced = |n: &String| n == "java.util.SequencedCollection";
    assert!(modern.iter().any(sequenced), "{modern:?}");
    assert!(!old.iter().any(sequenced), "{old:?}");

    let base = classpath_type_id(db, "lib", "Base").unwrap();
    let outer = classpath_type_id(db, "lib", "Outer").unwrap();
    let inner = declared_nested_type_id(db, outer, "Inner").unwrap();
    assert!(resolve_type_id_in_view(db, view(":a"), "lib", "Outer").is_none());
    assert_eq!(direct_supertypes(db, view(":a"), base), [inner]);
    // A visible Outer must not acquire a hidden copy's Inner.
    assert!(direct_supertypes(db, view(":d"), base).is_empty());

    let dependence = view_matters(db, base);
    let shared = class_view_for_walk(db, view(":b"), dependence);
    assert_eq!(shared, class_view_for_walk(db, view(":a"), dependence));
    assert_ne!(shared, class_view_for_walk(db, view(":c"), dependence));
    assert!(shared.compilation(db).is_none());
    // The Java 21 platform wins, Java 17 is hidden and the two
    // unrelated archives retain pool order on either side of slot 2.
    assert_eq!(archives_in(db, shared), [2, 1, 3]);
    assert!(class_copy_in(db, shared, inner).is_some());
    assert!(class_copy_in(db, view(":a"), inner).is_none());
}

/// A class two archives hold as the same class file depends on no view:
/// every compilation shares one walk of it, whichever copy it reads.
#[test]
fn copies_that_agree_are_walked_once_for_every_compilation() {
    let reader = Arc::new(MemoryClasspathReader::new());
    let first = memory_archive(
        &reader,
        "agree-first",
        &[
            ("lib/Base", class_file("lib/Base", "lib/X")),
            ("lib/X", class_file("lib/X", "java/lang/Object")),
        ],
    );
    let second = memory_archive(
        &reader,
        "agree-second",
        &[("lib/Base", class_file("lib/Base", "lib/X"))],
    );
    let (first_path, second_path) = (first.path.clone(), second.path.clone());
    let logs = Arc::new(parking_lot::Mutex::new(None));
    let mut db = TestDb::with_logs(logs.clone());
    db.db_mut()
        .set_classpath_reader(Some(Arc::clone(&reader) as Arc<dyn ClasspathReader>));
    let jars: Arc<[JarEntry]> = Arc::from(vec![first, second]);
    let classpath = ClasspathInput::new(db.db_mut(), jars);
    db.db_mut().set_classpath(classpath);
    let (_, one) = db.add_java("package p; class A {}");
    let (_, two) = db.add_java("package q; class B {}");
    db.seal_workspace();
    let (one_id, one_compilation) = reading(":one", &[&first_path]);
    let (two_id, two_compilation) = reading(":two", &[&second_path, &first_path]);
    let input = FileCompilations::new(
        db.db(),
        BTreeMap::from([(one, one_id.clone()), (two, two_id.clone())]),
        BTreeMap::from([(one_id, one_compilation), (two_id, two_compilation)]),
    );
    db.db_mut().set_file_compilations(input);

    let db_ref = db.db();
    let base = classpath_type_id(db_ref, "lib", "Base").unwrap();
    assert_eq!(class_copies(db_ref, base).len(), 2);
    assert_eq!(view_matters(db_ref, base), ViewDependence::None);
    assert!(
        base_supertypes(db_ref, ClassViewKey::of_file(db_ref, one)).contains(&"lib.X".to_string())
    );
    *logs.lock() = Some(Vec::new());
    assert!(
        base_supertypes(db_ref, ClassViewKey::of_file(db_ref, two)).contains(&"lib.X".to_string())
    );
    let executed = logs.lock().take().unwrap();
    assert!(
        !executed.iter().any(|e| e.contains("supertypes_in_view")),
        "the second compilation reads the first one's walk; ran {executed:#?}"
    );
}

/// Compilations that search the archives holding the copies that differ in
/// the same order share one walk of a class reaching them, and a classpath
/// edit that changes which copy one reads walks it again on its own.
#[test]
fn compilations_reading_the_same_copies_share_one_walk() {
    let reader = Arc::new(MemoryClasspathReader::new());
    let first = memory_archive(
        &reader,
        "share-first",
        &[
            ("lib/Base", class_file("lib/Base", "lib/X")),
            ("lib/X", class_file("lib/X", "java/lang/Object")),
            ("lib/Y", class_file("lib/Y", "java/lang/Object")),
        ],
    );
    let second = memory_archive(
        &reader,
        "share-second",
        &[("lib/Base", class_file("lib/Base", "lib/Y"))],
    );
    let other = memory_archive(
        &reader,
        "share-other",
        &[("lib/Z", class_file("lib/Z", "java/lang/Object"))],
    );
    let (first_path, second_path, other_path) =
        (first.path.clone(), second.path.clone(), other.path.clone());
    let logs = Arc::new(parking_lot::Mutex::new(None));
    let mut db = TestDb::with_logs(logs.clone());
    db.db_mut()
        .set_classpath_reader(Some(Arc::clone(&reader) as Arc<dyn ClasspathReader>));
    let jars: Arc<[JarEntry]> = Arc::from(vec![first, second, other]);
    let classpath = ClasspathInput::new(db.db_mut(), jars);
    db.db_mut().set_classpath(classpath);
    let (_, one) = db.add_java("package p; class A {}");
    let (_, two) = db.add_java("package q; class B {}");
    let (_, three) = db.add_java("package r; class C {}");
    db.seal_workspace();
    let (one_id, one_compilation) = reading(":one", &[&first_path]);
    let (two_id, two_compilation) = reading(":two", &[&second_path, &first_path]);
    let (three_id, three_compilation) =
        reading(":three", &[&other_path, &second_path, &first_path]);
    let input = FileCompilations::new(
        db.db(),
        BTreeMap::from([
            (one, one_id.clone()),
            (two, two_id.clone()),
            (three, three_id.clone()),
        ]),
        BTreeMap::from([
            (one_id.clone(), one_compilation.clone()),
            (two_id.clone(), two_compilation.clone()),
            (three_id.clone(), three_compilation),
        ]),
    );
    db.db_mut().set_file_compilations(input);

    {
        let db = db.db();
        let base = classpath_type_id(db, "lib", "Base").unwrap();
        let dependence = view_matters(db, base);
        assert!(
            matches!(dependence, ViewDependence::Copies(_)),
            "Base's copies name different superclasses: {dependence:?}"
        );
        let key = |file| class_view_for_walk(db, ClassViewKey::of_file(db, file), dependence);
        assert_eq!(
            key(two),
            key(three),
            ":two and :three read Base from `second`"
        );
        assert_ne!(key(one), key(two), ":one reads Base from `first`");
        assert!(base_supertypes(db, ClassViewKey::of_file(db, one)).contains(&"lib.X".to_string()));
        assert!(base_supertypes(db, ClassViewKey::of_file(db, two)).contains(&"lib.Y".to_string()));
        *logs.lock() = Some(Vec::new());
        let in_three = base_supertypes(db, ClassViewKey::of_file(db, three));
        assert!(in_three.contains(&"lib.Y".to_string()), "{in_three:?}");
        let executed = logs.lock().take().unwrap();
        assert!(
            !executed.iter().any(|e| e.contains("supertypes_in_view")),
            ":three reads :two's walk; ran {executed:#?}"
        );
    }

    // `:three` now searches `first` before `second`, and so reads `first`'s `Base`.
    let (_, moved) = reading(":three", &[&other_path, &first_path, &second_path]);
    input.set_compilations(db.db_mut()).to(BTreeMap::from([
        (one_id, one_compilation),
        (two_id, two_compilation),
        (three_id, moved),
    ]));
    let db = db.db();
    *logs.lock() = Some(Vec::new());
    let in_three = base_supertypes(db, ClassViewKey::of_file(db, three));
    let executed = logs.lock().take().unwrap();
    assert!(in_three.contains(&"lib.X".to_string()), "{in_three:?}");
    assert!(
        executed.iter().any(|e| e.contains("supertypes_in_view")),
        "the new archive order requires a fresh walk, ran {executed:#?}"
    );
    let base = classpath_type_id(db, "lib", "Base").unwrap();
    let dependence = view_matters(db, base);
    let key = |file| class_view_for_walk(db, ClassViewKey::of_file(db, file), dependence);
    assert_ne!(
        key(two),
        key(three),
        ":three no longer reads Base from `second`"
    );
    assert!(base_supertypes(db, ClassViewKey::of_file(db, two)).contains(&"lib.Y".to_string()));
}

#[test]
fn view_matters_distinguishes_identical_differing_transitive_cyclic_and_compilation_dependent() {
    let reader = Arc::new(MemoryClasspathReader::new());
    let a1 = memory_archive(
        &reader,
        "vm-a1",
        &[
            ("lib/Same", class_file("lib/Same", "java/lang/Object")),
            ("lib/Diff", class_file("lib/Diff", "lib/X")),
            ("lib/SubOfDiff", class_file("lib/SubOfDiff", "lib/Diff")),
            ("lib/CycA", class_file("lib/CycA", "lib/CycB")),
            ("lib/CycB", class_file("lib/CycB", "lib/CycA")),
            ("lib/X", class_file("lib/X", "java/lang/Object")),
            ("lib/Y", class_file("lib/Y", "java/lang/Object")),
            ("lib/Shadowed", class_file("lib/Shadowed", "lib/WsType")),
        ],
    );
    let a2 = memory_archive(
        &reader,
        "vm-a2",
        &[
            ("lib/Same", class_file("lib/Same", "java/lang/Object")),
            ("lib/Diff", class_file("lib/Diff", "lib/Y")),
        ],
    );
    let (a1_path, a2_path) = (a1.path.clone(), a2.path.clone());
    let mut db = TestDb::new();
    db.db_mut()
        .set_classpath_reader(Some(Arc::clone(&reader) as Arc<dyn ClasspathReader>));
    let cp = ClasspathInput::new(db.db_mut(), Arc::from(vec![a1, a2]));
    db.db_mut().set_classpath(cp);
    let (_, src_file) = db.add_java("package lib; public class WsType {}");
    let (_, other_file) = db.add_java("package other; public class Plain {}");
    db.seal_workspace();

    let (c1_id, c1) = reading(":c1", &[&a1_path]);
    let (c2_id, c2) = reading(":c2", &[&a2_path, &a1_path]);
    let fc = FileCompilations::new(
        db.db(),
        BTreeMap::from([(src_file, c1_id.clone()), (other_file, c2_id.clone())]),
        BTreeMap::from([(c1_id, c1), (c2_id, c2)]),
    );
    db.db_mut().set_file_compilations(fc);

    let db = db.db();
    let same = classpath_type_id(db, "lib", "Same").unwrap();
    let diff = classpath_type_id(db, "lib", "Diff").unwrap();
    let sub_of_diff = classpath_type_id(db, "lib", "SubOfDiff").unwrap();
    let cyc_a = classpath_type_id(db, "lib", "CycA").unwrap();
    let shadowed = classpath_type_id(db, "lib", "Shadowed").unwrap();
    let plain = resolve_type_id(db, "other", "Plain").unwrap();

    assert_eq!(view_matters(db, same), ViewDependence::None);
    assert_eq!(view_matters(db, plain), ViewDependence::None);
    assert_eq!(view_matters(db, cyc_a), ViewDependence::None);
    assert!(matches!(view_matters(db, diff), ViewDependence::Copies(_)));
    assert!(
        matches!(view_matters(db, sub_of_diff), ViewDependence::Copies(_)),
        "SubOfDiff must transitively depend on Diff's copies"
    );
    assert_eq!(
        view_matters(db, shadowed),
        ViewDependence::Compilation,
        "bytecode referencing a workspace-shadowed class depends on compilation"
    );
}
