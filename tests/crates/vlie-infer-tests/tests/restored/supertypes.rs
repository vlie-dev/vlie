// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-infer/src/supertypes.rs`.

use crate::prelude::*;
    use crate::infer_compat::supertypes::*;
    use vlie_salsa::TestDb;

    /// A class file `name` extending `superclass`, both internal names, at
    /// version 52, with no members.
    fn class_file(name: &str, superclass: &str) -> Vec<u8> {
        let utf8 = |s: &str| {
            let mut e = vec![1];
            e.extend((s.len() as u16).to_be_bytes());
            e.extend(s.as_bytes());
            e
        };
        let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 52];
        out.extend(5u16.to_be_bytes());
        for entry in [utf8(name), vec![7, 0, 1], utf8(superclass), vec![7, 0, 3]] {
            out.extend(entry);
        }
        out.extend(0x0021u16.to_be_bytes());
        out.extend([0, 2, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0]);
        out
    }

    /// A class directory holding `classes`, each an internal name and its
    /// bytes, as a classpath entry.
    fn class_directory(tag: &str, classes: &[(&str, Vec<u8>)]) -> vlie_salsa::JarEntry {
        let dir = std::env::temp_dir().join(format!("vlie-views-{}-{tag}", std::process::id()));
        for (name, bytes) in classes {
            let path = dir.join(format!("{name}.class"));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        }
        let mut hash = [0u8; 16];
        hash[..tag.len().min(16)].copy_from_slice(&tag.as_bytes()[..tag.len().min(16)]);
        hash[15] = std::process::id() as u8;
        vlie_salsa::JarEntry::new(dir, hash)
    }

    #[test]
    fn jls_lub_orders_intersection_parts_in_the_compilation_view() {
        use std::collections::BTreeMap;
        let interface = |name| {
            let mut bytes = class_file(name, "java/lang/Object");
            let flags = bytes.len() - 14;
            bytes[flags..flags + 2].copy_from_slice(&0x0601u16.to_be_bytes());
            bytes
        };
        let first = class_directory(
            "lub-kind-first",
            &[("lib/A", interface("lib/A")), ("lib/Z", interface("lib/Z"))],
        );
        let second = class_directory(
            "lub-kind-second",
            &[("lib/Z", class_file("lib/Z", "java/lang/Object"))],
        );
        let (id, compilation) = reading(":lub", &[&second.path, &first.path]);
        let mut db = TestDb::new();
        let classpath = vlie_salsa::ClasspathInput::new(db.db_mut(), Arc::from([first, second]));
        db.db_mut().set_classpath(classpath);
        let (_, file) = db.add_java("package p; class One extends lib.Z implements lib.A {} class Two extends lib.Z implements lib.A {}");
        db.seal_workspace();
        let input = vlie_salsa::FileCompilations::new(
            db.db(),
            BTreeMap::from([(file, id.clone())]),
            BTreeMap::from([(id, compilation)]),
        );
        db.db_mut().set_file_compilations(input);
        let db = db.db();
        let view = ClassViewKey::of_file(db, file);
        let class = |package, name| {
            let base = vlie_def::resolve_type_id_in_view(db, view, package, name).unwrap();
            erased_class_type(db, view, base, vlie_types::Nullability::NotNull)
        };
        let (a, z) = (class("lib", "A"), class("lib", "Z"));
        let TypeKind::Applied { base, .. } = z.kind(db) else {
            panic!("expected a class")
        };
        assert_eq!(
            vlie_def::type_decl(db, *base).kind(db),
            vlie_def::DeclKind::Interface
        );
        assert_eq!(
            vlie_def::type_decl_in(db, view, *base).kind(db),
            vlie_def::DeclKind::Class
        );
        let mut checker = crate::infer_compat::SubtypeChecker::new(db, view);
        let operands = [class("p", "One"), class("p", "Two")];
        let lub = checker.jls_lub(&operands);
        assert_eq!(lub.kind(db), &TypeKind::Intersection(Box::new([z, a])));
    }

    /// ADR-0620: a library class two archives hold with different
    /// superclasses is one type, and each compilation walks the supertypes
    /// of the copy it reads, in the subtype checker as in the supertype
    /// chain, while a class one archive holds is walked once for all.
    #[test]
    fn each_compilation_walks_the_supertypes_of_its_own_copy() {
        use std::collections::BTreeMap;
        let first = class_directory(
            "first",
            &[
                ("lib/Base", class_file("lib/Base", "lib/X")),
                ("lib/X", class_file("lib/X", "java/lang/Object")),
                ("lib/Y", class_file("lib/Y", "java/lang/Object")),
            ],
        );
        let second = class_directory("second", &[("lib/Base", class_file("lib/Base", "lib/Y"))]);
        let (first_path, second_path) = (first.path.clone(), second.path.clone());
        let mut db = TestDb::new();
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![first, second]);
        let classpath = vlie_salsa::ClasspathInput::new(db.db_mut(), jars);
        db.db_mut().set_classpath(classpath);
        let (_, one) = db.add_java("package p; class A {}");
        let (_, two) = db.add_java("package q; class B {}");
        db.seal_workspace();
        let id = |module: &str| vlie_salsa::CompilationId {
            module: module.into(),
            name: "main".into(),
        };
        let compilation = |archives: Vec<std::path::PathBuf>| vlie_salsa::Compilation {
            archives: Some(Arc::from(archives)),
            depends_on: Vec::new(),
            platform: None,
            patches: Default::default(),
            ..Default::default()
        };
        let by_file = BTreeMap::from([(one, id(":one")), (two, id(":two"))]);
        let compilations = BTreeMap::from([
            (id(":one"), compilation(vec![first_path.clone()])),
            (id(":two"), compilation(vec![second_path, first_path])),
        ]);
        let input = vlie_salsa::FileCompilations::new(db.db(), by_file, compilations);
        db.db_mut().set_file_compilations(input);

        let db = db.db();
        let class = |name: &str| {
            let tid = vlie_def::classpath_type_id(db, "lib", name).expect("class resolves");
            Type::new(
                db,
                TypeKind::Applied {
                    base: tid,
                    args: Box::new([]),
                    outer: None,
                },
                vlie_types::Nullability::NotNull,
            )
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
        let one = ClassViewKey::of_file(db, one);
        let two = ClassViewKey::of_file(db, two);
        assert!(
            supers(one).contains(&"lib.X".to_string()),
            "{:?}",
            supers(one)
        );
        assert!(
            supers(two).contains(&"lib.Y".to_string()),
            "{:?}",
            supers(two)
        );
        assert!(
            !supers(two).contains(&"lib.X".to_string()),
            "{:?}",
            supers(two)
        );
        assert!(crate::infer_compat::SubtypeChecker::new(db, one).is_subtype(class("Base"), class("X")));
        assert!(!crate::infer_compat::SubtypeChecker::new(db, two).is_subtype(class("Base"), class("X")));
        assert!(crate::infer_compat::SubtypeChecker::new(db, two).is_subtype(class("Base"), class("Y")));
        let x = vlie_def::classpath_type_id(db, "lib", "X").unwrap();
        assert_eq!(
            view_matters(db, x),
            vlie_def::ViewDependence::None,
            "one archive holds `X`"
        );

        // Only the last, nested component depends on the archive order.
        let intersection = |parts| {
            Type::new(
                db,
                TypeKind::Intersection(parts),
                vlie_types::Nullability::NotNull,
            )
        };
        let nested = intersection(Box::new([class("X"), class("Base")]));
        let ty = intersection(Box::new([class("X"), nested]));
        assert!(!parameterized_supertypes(db, one, ty).contains(&class("Y")));
        assert!(parameterized_supertypes(db, two, ty).contains(&class("Y")));
    }

    #[test]
    fn intersection_supertypes_keep_arguments_and_first_visit_order() {
        use vlie_types::Nullability;

        let (mut db, _) = TestDb::single_java(
            "interface Root<T> {} interface Left<T> extends Root<T> {}
             interface Right<T> extends Root<T> {} interface A<T> extends Left<T> {}
             interface B<T> extends Right<T> {} class Value {}",
        );
        db.seal_workspace();
        let db = db.db();
        let applied = |name, args| {
            Type::new(
                db,
                TypeKind::Applied {
                    base: vlie_def::resolve_type_id(db, "", name).unwrap(),
                    args,
                    outer: None,
                },
                Nullability::NotNull,
            )
        };
        let value = applied("Value", Box::new([]));
        let of_value = |name| applied(name, Box::new([TypeArg::Invariant(value)]));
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

    /// The supertypes `Base` reads in `view`, as qualified names.
    fn base_supertypes<'db>(db: &'db dyn Db, view: ClassViewKey<'db>) -> Vec<String> {
        let base = vlie_def::classpath_type_id(db, "lib", "Base").expect("Base resolves");
        supertype_names(db, view, base)
    }

    fn supertype_names<'db>(
        db: &'db dyn Db,
        view: ClassViewKey<'db>,
        base: TypeId<'db>,
    ) -> Vec<String> {
        let ty = Type::new(
            db,
            TypeKind::Applied {
                base,
                args: Box::new([]),
                outer: None,
            },
            vlie_types::Nullability::NotNull,
        );
        parameterized_supertypes(db, view, ty)
            .iter()
            .filter_map(|t| match t.kind(db) {
                TypeKind::Applied { base, .. } => {
                    let fqn = base.fqn(db);
                    Some(format!("{}.{}", fqn.package, fqn.class_path.join(".")))
                }
                _ => None,
            })
            .collect()
    }

    /// A `main` compilation of `module` that reads `archives`, in order.
    fn reading(
        module: &str,
        archives: &[&std::path::Path],
    ) -> (vlie_salsa::CompilationId, vlie_salsa::Compilation) {
        let archives: Vec<std::path::PathBuf> = archives.iter().map(|p| p.to_path_buf()).collect();
        (
            vlie_salsa::CompilationId {
                module: module.into(),
                name: "main".into(),
            },
            vlie_salsa::Compilation {
                archives: Some(Arc::from(archives)),
                depends_on: Vec::new(),
                platform: None,
                patches: Default::default(),
                ..vlie_salsa::Compilation::default()
            },
        )
    }

    fn mixed_release_path() -> Option<std::path::PathBuf> {
        let Some(image) = vlie_stubs::jdk_jar_entry() else {
            vlie_fixtures::testing::lacks("a JDK", false);
            return None;
        };
        let (Some(path), Some(_)) = (
            vlie_stubs::jdk_release_view(&image.path, 17),
            vlie_stubs::jdk_release_view(&image.path, 21),
        ) else {
            vlie_fixtures::testing::lacks("ct.sym with Java 17 and 21", false);
            return None;
        };
        Some(path)
    }

    /// Java 21 inserts SequencedCollection between List and Collection.
    /// Both releases read the same physical ct.sym archive.
    #[test]
    fn list_hierarchy_respects_the_platform_release() {
        use std::collections::BTreeMap;
        let Some(path) = mixed_release_path() else {
            return;
        };
        let mut test = TestDb::new();
        let jars = [17, 21]
            .map(|release| vlie_salsa::JarEntry::at_release(path.clone(), [0; 16], release));
        let cp = vlie_salsa::ClasspathInput::new(test.db(), Arc::from(jars));
        test.db_mut().set_classpath(cp);
        test.seal_workspace();
        let platform = |name, release| {
            let (id, mut c) = reading(name, &[]);
            c.platform = Some(vlie_salsa::PlatformArchive {
                path: path.clone(),
                release: Some(release),
            });
            (id, c)
        };
        let input = vlie_salsa::FileCompilations::new(
            test.db(),
            BTreeMap::new(),
            BTreeMap::from([platform("old", 17), platform("new", 21)]),
        );
        test.db_mut().set_file_compilations(input);
        let db = test.db();
        let list = vlie_def::classpath_type_id(db, "java.util", "List").unwrap();
        assert!(vlie_def::hierarchy_copies_differ(db, list));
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
        use std::collections::BTreeMap;

        let Some(path) = mixed_release_path() else {
            return;
        };
        let library = class_directory(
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
        let outer_only = class_directory(
            "outer-only",
            &[("lib/Outer", class_file("lib/Outer", "java/lang/Object"))],
        );
        let platform = |name, release, archives: &[&std::path::Path]| {
            let (id, mut compilation) = reading(name, archives);
            compilation.platform = Some(vlie_salsa::PlatformArchive {
                path: path.clone(),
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
        let jars = [
            vlie_salsa::JarEntry::at_release(path.clone(), [0; 16], 17),
            library,
            vlie_salsa::JarEntry::at_release(path, [0; 16], 21),
            outer_only,
        ];
        let cp = vlie_salsa::ClasspathInput::new(test.db(), Arc::from(jars));
        test.db_mut().set_classpath(cp);
        test.seal_workspace();
        let input = vlie_salsa::FileCompilations::new(test.db(), BTreeMap::new(), compilations);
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

        let base = vlie_def::classpath_type_id(db, "lib", "Base").unwrap();
        let outer = vlie_def::classpath_type_id(db, "lib", "Outer").unwrap();
        let inner = vlie_def::declared_nested_type_id(db, outer, "Inner").unwrap();
        assert!(vlie_def::resolve_type_id_in_view(db, view(":a"), "lib", "Outer").is_none());
        assert_eq!(direct_supertypes(db, view(":a"), base), [inner]);
        // A visible Outer must not acquire a hidden copy's Inner.
        assert!(direct_supertypes(db, view(":d"), base).is_empty());

        let dependence = view_matters(db, base);
        let shared = view(":b").for_walk(db, dependence);
        assert_eq!(shared, view(":a").for_walk(db, dependence));
        assert_ne!(shared, view(":c").for_walk(db, dependence));
        assert!(shared.compilation(db).is_none());
        // The Java 21 platform wins, Java 17 is hidden and the two
        // unrelated archives retain pool order on either side of slot 2.
        assert_eq!(vlie_def::archives_in(db, shared), [2, 1, 3]);
        assert!(vlie_def::class_copy_in(db, shared, inner).is_some());
        assert!(vlie_def::class_copy_in(db, view(":a"), inner).is_none());
    }

    /// A class two archives hold as the same class file, as every
    /// platform's `java.lang.Object` is, depends on no view: every
    /// compilation shares one walk of it, whichever copy it reads.
    #[test]
    fn copies_that_agree_are_walked_once_for_every_compilation() {
        use std::collections::BTreeMap;
        let first = class_directory(
            "agree-first",
            &[
                ("lib/Base", class_file("lib/Base", "lib/X")),
                ("lib/X", class_file("lib/X", "java/lang/Object")),
            ],
        );
        let second = class_directory(
            "agree-second",
            &[("lib/Base", class_file("lib/Base", "lib/X"))],
        );
        let (first_path, second_path) = (first.path.clone(), second.path.clone());
        let logs = Arc::new(parking_lot::Mutex::new(None));
        let mut db = TestDb::with_logs(logs.clone());
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![first, second]);
        let classpath = vlie_salsa::ClasspathInput::new(db.db_mut(), jars);
        db.db_mut().set_classpath(classpath);
        let (_, one) = db.add_java("package p; class A {}");
        let (_, two) = db.add_java("package q; class B {}");
        db.seal_workspace();
        let (one_id, one_compilation) = reading(":one", &[&first_path]);
        let (two_id, two_compilation) = reading(":two", &[&second_path, &first_path]);
        let input = vlie_salsa::FileCompilations::new(
            db.db(),
            BTreeMap::from([(one, one_id.clone()), (two, two_id.clone())]),
            BTreeMap::from([(one_id, one_compilation), (two_id, two_compilation)]),
        );
        db.db_mut().set_file_compilations(input);

        let db_ref = db.db();
        let base = vlie_def::classpath_type_id(db_ref, "lib", "Base").unwrap();
        assert_eq!(vlie_def::class_copies(db_ref, base).len(), 2);
        assert_eq!(view_matters(db_ref, base), vlie_def::ViewDependence::None);
        assert!(
            base_supertypes(db_ref, ClassViewKey::of_file(db_ref, one))
                .contains(&"lib.X".to_string())
        );
        *logs.lock() = Some(Vec::new());
        assert!(
            base_supertypes(db_ref, ClassViewKey::of_file(db_ref, two))
                .contains(&"lib.X".to_string())
        );
        let executed = logs.lock().take().unwrap();
        assert!(
            !executed.iter().any(|e| e.contains("supertypes_in_view")),
            "the second compilation reads the first one's walk; ran {executed:#?}"
        );
    }

    /// REQ-9422: compilations that search the archives holding the copies
    /// that differ in the same order share one walk of a class reaching
    /// them, whatever else their classpaths hold, and a classpath edit that
    /// changes which copy one of them reads walks it again on its own.
    #[test]
    fn compilations_reading_the_same_copies_share_one_walk() {
        use salsa::Setter as _;
        use std::collections::BTreeMap;
        let first = class_directory(
            "share-first",
            &[
                ("lib/Base", class_file("lib/Base", "lib/X")),
                ("lib/X", class_file("lib/X", "java/lang/Object")),
                ("lib/Y", class_file("lib/Y", "java/lang/Object")),
            ],
        );
        let second = class_directory(
            "share-second",
            &[("lib/Base", class_file("lib/Base", "lib/Y"))],
        );
        let other = class_directory(
            "share-other",
            &[("lib/Z", class_file("lib/Z", "java/lang/Object"))],
        );
        let (first_path, second_path, other_path) =
            (first.path.clone(), second.path.clone(), other.path.clone());
        let logs = Arc::new(parking_lot::Mutex::new(None));
        let mut db = TestDb::with_logs(logs.clone());
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![first, second, other]);
        let classpath = vlie_salsa::ClasspathInput::new(db.db_mut(), jars);
        db.db_mut().set_classpath(classpath);
        let (_, one) = db.add_java("package p; class A {}");
        let (_, two) = db.add_java("package q; class B {}");
        let (_, three) = db.add_java("package r; class C {}");
        db.seal_workspace();
        let (one_id, one_compilation) = reading(":one", &[&first_path]);
        let (two_id, two_compilation) = reading(":two", &[&second_path, &first_path]);
        let (three_id, three_compilation) =
            reading(":three", &[&other_path, &second_path, &first_path]);
        let input = vlie_salsa::FileCompilations::new(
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
            let base = vlie_def::classpath_type_id(db, "lib", "Base").unwrap();
            let dependence = view_matters(db, base);
            assert!(
                matches!(dependence, vlie_def::ViewDependence::Copies(_)),
                "Base's copies name different superclasses: {dependence:?}"
            );
            let key = |file| ClassViewKey::of_file(db, file).for_walk(db, dependence);
            assert_eq!(
                key(two),
                key(three),
                ":two and :three read Base from `second`"
            );
            assert_ne!(key(one), key(two), ":one reads Base from `first`");
            assert!(
                base_supertypes(db, ClassViewKey::of_file(db, one)).contains(&"lib.X".to_string())
            );
            assert!(
                base_supertypes(db, ClassViewKey::of_file(db, two)).contains(&"lib.Y".to_string())
            );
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
        let base = vlie_def::classpath_type_id(db, "lib", "Base").unwrap();
        let dependence = view_matters(db, base);
        let key = |file| ClassViewKey::of_file(db, file).for_walk(db, dependence);
        assert_ne!(
            key(two),
            key(three),
            ":three no longer reads Base from `second`"
        );
        assert!(base_supertypes(db, ClassViewKey::of_file(db, two)).contains(&"lib.Y".to_string()));
    }

    /// Editing a class's `extends` clause must change what its supertype chain
    /// reports on the next query.
    ///
    /// `parameterized_supertypes` is memoized, and a memo whose invalidation is
    /// wrong is invisible to every batch measurement by construction: `vlie
    /// check` never mutates an input, so a stale entry can never be observed
    /// there. It would surface only in watch mode and the LSP, as *wrong*
    /// diagnostics rather than slow ones. Being a `#[salsa::tracked]` query
    /// rather than a hand-rolled map is what makes this correct — this test
    /// exists so that staying tracked is enforced rather than assumed.
    #[test]
    fn editing_a_supertype_invalidates_the_memo() {
        use salsa::Setter as _;
        use vlie_core::ContentHash;
        use vlie_types::Nullability;

        let (mut db, sf) = TestDb::single_java("class A {} class B {} class Leaf extends A {}");
        db.seal_workspace();

        fn names(db: &TestDb) -> Vec<String> {
            let tid = vlie_def::resolve_type_id(db.db(), "", "Leaf").expect("Leaf resolves");
            let leaf_ty = Type::new(
                db.db(),
                TypeKind::Applied {
                    base: tid,
                    args: Box::new([]),
                    outer: None,
                },
                Nullability::NotNull,
            );
            parameterized_supertypes(db.db(), ClassViewKey::POOL, leaf_ty)
                .iter()
                .filter_map(|s| match s.kind(db.db()) {
                    TypeKind::Applied { base, .. } => {
                        Some(base.fqn(db.db()).class_path[0].to_string())
                    }
                    _ => None,
                })
                .collect()
        }

        assert!(
            names(&db).contains(&"A".to_string()),
            "Leaf extends A, so A must be in its chain; got {:?}",
            names(&db)
        );

        // Re-point the `extends` clause at `B` and force the memo to be
        // consulted again.
        let edited: Arc<str> = Arc::from("class A {} class B {} class Leaf extends B {}");
        sf.set_text(db.db_mut())
            .to(vlie_salsa::SourceText::Loaded(edited.clone()));
        sf.set_content_hash(db.db_mut())
            .to(ContentHash::of(&edited));

        let after = names(&db);
        assert!(
            after.contains(&"B".to_string()),
            "after editing `extends A` to `extends B`, B must appear; got {after:?}"
        );
        assert!(
            !after.contains(&"A".to_string()),
            "after the edit, the stale supertype A must be gone; got {after:?}"
        );
    }

    /// Editing a member of one class leaves another class of the same file
    /// alone: its declaration compares equal, so Salsa backdates `type_decl`
    /// and its supertypes are not computed again (ADR-0862).
    ///
    /// The edited class comes last, so the edit shifts no position the
    /// untouched class's declaration records.
    #[test]
    fn editing_one_class_keeps_another_class_supertypes() {
        use salsa::Setter as _;
        use vlie_core::ContentHash;
        use vlie_types::Nullability;

        let logs = Arc::new(parking_lot::Mutex::new(None));
        let mut db = TestDb::with_logs(logs.clone());
        let (sf, _) =
            db.add_java("class Base {} class Leaf extends Base {} class Other { void m() {} }");
        db.seal_workspace();

        fn supertypes_of_leaf(db: &TestDb) -> usize {
            let tid = vlie_def::resolve_type_id(db.db(), "", "Leaf").expect("Leaf resolves");
            let leaf = Type::new(
                db.db(),
                TypeKind::Applied {
                    base: tid,
                    args: Box::new([]),
                    outer: None,
                },
                Nullability::NotNull,
            );
            parameterized_supertypes(db.db(), ClassViewKey::POOL, leaf).len()
        }

        let before = supertypes_of_leaf(&db);
        let edited: Arc<str> =
            Arc::from("class Base {} class Leaf extends Base {} class Other { long m() {} }");
        sf.set_text(db.db_mut())
            .to(vlie_salsa::SourceText::Loaded(edited.clone()));
        sf.set_content_hash(db.db_mut())
            .to(ContentHash::of(&edited));
        *logs.lock() = Some(Vec::new());
        assert_eq!(supertypes_of_leaf(&db), before);

        let executed = logs.lock().take().unwrap_or_default();
        assert!(
            executed.iter().any(|e| e.contains("item_tree")),
            "the edit must reach the file's item tree; ran {executed:#?}"
        );
        assert!(
            !executed.iter().any(|e| e.contains("supertypes_in_view")),
            "Leaf's supertypes must stay memoized after an edit to Other; ran {executed:#?}"
        );
    }

    #[test]
    fn non_applied_returns_empty() {
        let db = TestDb::default();
        let ty = Type::new_primitive(db.db(), vlie_types::PrimitiveType::Int);
        let result = parameterized_supertypes(db.db(), ClassViewKey::POOL, ty);
        assert!(result.is_empty());
    }

    #[test]
    fn two_hop_type_param_forwarding_substitutes_past_the_first_supertype() {
        // `Mid<N> extends Grand<N>` forwards its own type parameter to a
        // *second* supertype. Walking `Leaf extends Mid<Concrete>`'s chain
        // must substitute `N` with `Concrete` at both hops — `Grand<N>` needs
        // `Mid`'s own just-substituted argument, not `Leaf`'s (empty) one.
        // Regression for a bug where the recursive walk kept reusing the
        // caller's `current_args` instead of the args just solved for the
        // supertype it was recursing into, silently degrading every
        // argument beyond the first hop to `Star`.
        let (mut db, _sf) = TestDb::single_java(
            "class Concrete {} \
             abstract class Grand<N> { protected N wrapped; } \
             abstract class Mid<N> extends Grand<N> {} \
             class Leaf extends Mid<Concrete> {}",
        );
        db.seal_workspace();
        let leaf_tid = vlie_def::resolve_type_id(db.db(), "", "Leaf").expect("Leaf resolves");
        let concrete_tid =
            vlie_def::resolve_type_id(db.db(), "", "Concrete").expect("Concrete resolves");
        let leaf_ty = Type::new(
            db.db(),
            TypeKind::Applied {
                base: leaf_tid,
                args: Box::new([]),
                outer: None,
            },
            vlie_types::Nullability::NotNull,
        );
        let supers = parameterized_supertypes(db.db(), ClassViewKey::POOL, leaf_ty);
        let grand = supers
            .iter()
            .find_map(|s| match s.kind(db.db()) {
                TypeKind::Applied { base, args, .. }
                    if base.fqn(db.db()).class_path[0] == "Grand" =>
                {
                    Some(args)
                }
                _ => None,
            })
            .expect("Grand must appear in Leaf's supertype chain");
        assert_eq!(grand.len(), 1);
        match &grand[0] {
            TypeArg::Invariant(t) => assert_eq!(
                *t.kind(db.db()),
                TypeKind::Applied {
                    base: concrete_tid,
                    args: Box::new([]),
                    outer: None,
                },
                "Grand's N must resolve to Concrete, not degrade to Star two hops up"
            ),
            other => panic!("expected Grand<Concrete>, got {other:?}"),
        }
    }

    #[test]
    fn an_unresolved_supertype_argument_is_unknown_and_a_wildcard_stays_a_wildcard() {
        // A name the clause can't resolve is one unknown type, while a `?` is
        // a wildcard, which meets no invariant argument (JLS 4.10.2).
        let (mut db, _sf) = TestDb::single_java(
            "class Box<T> {} \
             class Wild extends Box<Box<?>> {} \
             class Named extends Box<Missing> {} \
             class Arr extends Box<Missing[]> {} \
             class Bounded extends Box<Box<? extends Missing>> {}",
        );
        db.seal_workspace();
        let db = db.db();
        let box_arg = |name: &str| -> TypeArg<'_> {
            let tid = vlie_def::resolve_type_id(db, "", name).expect("class resolves");
            let ty = Type::new(
                db,
                TypeKind::Applied {
                    base: tid,
                    args: Box::new([]),
                    outer: None,
                },
                vlie_types::Nullability::NotNull,
            );
            parameterized_supertypes(db, ClassViewKey::POOL, ty)
                .iter()
                .find_map(|s| match s.kind(db) {
                    TypeKind::Applied { base, args, .. } if base.fqn(db).class_path[0] == "Box" => {
                        args.first().cloned()
                    }
                    _ => None,
                })
                .expect("Box is a supertype")
        };
        fn inner<'db>(db: &'db dyn Db, arg: TypeArg<'db>) -> TypeArg<'db> {
            match arg {
                TypeArg::Invariant(t) => match t.kind(db) {
                    TypeKind::Applied { args, .. } => args[0].clone(),
                    other => panic!("expected Box<...>, got {other:?}"),
                },
                other => panic!("expected an invariant Box<...>, got {other:?}"),
            }
        }
        let is_error = |arg: &TypeArg<'_>| matches!(arg, TypeArg::Invariant(t) if *t.kind(db) == TypeKind::Error);
        assert_eq!(inner(db, box_arg("Wild")), TypeArg::Star);
        assert!(is_error(&box_arg("Named")));
        assert!(is_error(&box_arg("Arr")));
        assert!(is_error(&inner(db, box_arg("Bounded"))));
    }

    #[test]
    fn error_type_returns_empty() {
        let db = TestDb::default();
        let ty = Type::new_error(db.db());
        let result = parameterized_supertypes(db.db(), ClassViewKey::POOL, ty);
        assert!(result.is_empty());
    }

    #[test]
    fn applied_with_empty_index_returns_empty() {
        let db = TestDb::default();
        let base = TypeId::new(
            db.db(),
            vlie_salsa::DeclOrigin::Error,
            vlie_salsa::FqName::empty(),
        );
        let ty = Type::new(
            db.db(),
            TypeKind::Applied {
                base,
                args: Box::new([]),
                outer: None,
            },
            vlie_types::Nullability::NotNull,
        );
        let result = parameterized_supertypes(db.db(), ClassViewKey::POOL, ty);
        assert!(result.is_empty());
    }

    #[test]
    fn unit_type_returns_empty() {
        let db = TestDb::default();
        let ty = Type::new_unit(db.db());
        let result = parameterized_supertypes(db.db(), ClassViewKey::POOL, ty);
        assert!(result.is_empty());
    }

    /// The argument a `?` gives `Y` when `class` is read with every argument
    /// `?`.
    fn y_arg_of_wildcard_class<'db>(db: &'db dyn Db, class: &str, arity: usize) -> TypeArg<'db> {
        let tid = vlie_def::resolve_type_id(db, "", class).expect("class resolves");
        let ty = Type::new(
            db,
            TypeKind::Applied {
                base: tid,
                args: vec![TypeArg::Star; arity].into_boxed_slice(),
                outer: None,
            },
            vlie_types::Nullability::NotNull,
        );
        parameterized_supertypes(db, ClassViewKey::POOL, ty)
            .iter()
            .find_map(|s| match s.kind(db) {
                TypeKind::Applied { base, args, .. } if base.fqn(db).class_path[0] == "Y" => {
                    args.first().cloned()
                }
                _ => None,
            })
            .expect("Y is a supertype")
    }

    #[test]
    fn a_wildcard_takes_its_parameters_declared_bound_into_the_supertype() {
        // `N<?>` is an `N<? extends Base>` (JLS 4.10.2, 5.1.10), so its `Y`
        // is `Y<? extends Base>`, not `Y<?>`.
        let (mut db, _sf) = TestDb::single_java(
            "class Base {} interface Y<T> {} class N<C extends Base> implements Y<C> {}",
        );
        db.seal_workspace();
        let db = db.db();
        let base = vlie_def::resolve_type_id(db, "", "Base").expect("Base resolves");
        match y_arg_of_wildcard_class(db, "N", 1) {
            TypeArg::Covariant(bound) => assert!(
                matches!(bound.kind(db), TypeKind::Applied { base: b, .. } if *b == base),
                "N<?>'s Y must be Y<? extends Base>, got Y<? extends {:?}>",
                bound.kind(db)
            ),
            other => panic!("expected Y<? extends Base>, got Y<{other:?}>"),
        }
    }

    #[test]
    fn a_wildcard_bound_naming_another_parameter_stays_a_wildcard() {
        // `B extends A` read through `X<?, ?>` names `A`, which is out of
        // scope in `Y`, so `X<?, ?>`'s `Y` is `Y<?>`, never `Y<? extends A>`.
        let (mut db, _sf) =
            TestDb::single_java("interface Y<T> {} class X<A, B extends A> implements Y<B> {}");
        db.seal_workspace();
        let db = db.db();
        assert_eq!(y_arg_of_wildcard_class(db, "X", 2), TypeArg::Star);
    }

    #[test]
    fn java_body_member_class_preserves_parameterized_supertype() {
        let (mut db, sf) = TestDb::single_java(
            "class String {} \
             class Holder { \
                 void m() { \
                     class L { \
                         class B<T> { T get() { return null; } } \
                         class C extends B<String> {} \
                     } \
                 } \
             }",
        );
        db.seal_workspace();
        let db = db.db();
        let file = sf.file_id(db);
        let view = ClassViewKey::of_file(db, file);
        let (func, bwsm) = vlie_hir::file_functions(db, sf)
            .iter()
            .copied()
            .find_map(|f| {
                let bwsm = vlie_hir::function_body(db, f);
                bwsm.body
                    .local_classes
                    .iter()
                    .any(|c| c.name.as_str() == "B")
                    .then_some((f, bwsm))
            })
            .expect("Holder.m");
        let b_idx = bwsm
            .body
            .local_classes
            .iter()
            .position(|c| c.name.as_str() == "B")
            .expect("local member B") as u32;
        let c_idx = bwsm
            .body
            .local_classes
            .iter()
            .position(|c| c.name.as_str() == "C")
            .expect("local member C") as u32;
        let b_tid = vlie_hir::local_class_type_id(db, &bwsm.body, func, b_idx).expect("B tid");
        let c_tid = vlie_hir::local_class_type_id(db, &bwsm.body, func, c_idx).expect("C tid");
        let string_tid = vlie_def::resolve_type_id(db, "", "String").expect("String tid");
        let c_ty = Type::new(
            db,
            TypeKind::Applied {
                base: c_tid,
                args: Box::new([]),
                outer: None,
            },
            vlie_types::Nullability::NotNull,
        );
        let b_args = parameterized_supertypes(db, view, c_ty)
            .iter()
            .find_map(|s| match s.kind(db) {
                TypeKind::Applied { base, args, .. } if *base == b_tid => Some(args.clone()),
                _ => None,
            })
            .expect("B must appear in C's parameterized supertypes");
        assert_eq!(b_args.len(), 1, "C extends B<String> must not become raw B");
        assert!(
            matches!(
                &b_args[0],
                TypeArg::Invariant(arg)
                    if matches!(arg.kind(db), TypeKind::Applied { base, .. } if *base == string_tid)
            ),
            "expected B<String>, got B<{b_args:?}>"
        );
    }

    #[test]
    fn kotlin_body_member_class_preserves_parameterized_supertype() {
        let (mut db, sf) = TestDb::single_kotlin(
            "class Tag\n\
             fun m() {\n\
                 class L {\n\
                     open inner class B<T> {\n\
                         fun get(): T = TODO()\n\
                     }\n\
                     inner class C : B<Tag>()\n\
                 }\n\
             }\n",
        );
        db.seal_workspace();
        let db = db.db();
        let file = sf.file_id(db);
        let view = ClassViewKey::of_file(db, file);
        let func = vlie_hir::file_functions(db, sf)
            .iter()
            .copied()
            .find(|f| f.inner_class(db).is_none())
            .expect("fun m");
        let bwsm = vlie_hir::function_body(db, func);
        let b_idx = bwsm
            .body
            .local_classes
            .iter()
            .position(|c| c.name.as_str() == "B")
            .expect("local member B") as u32;
        let c_idx = bwsm
            .body
            .local_classes
            .iter()
            .position(|c| c.name.as_str() == "C")
            .expect("local member C") as u32;
        let b_tid = vlie_hir::local_class_type_id(db, &bwsm.body, func, b_idx).expect("B tid");
        let c_tid = vlie_hir::local_class_type_id(db, &bwsm.body, func, c_idx).expect("C tid");
        let tag_tid = vlie_def::resolve_type_id(db, "", "Tag").expect("Tag tid");
        let c_ty = Type::new(
            db,
            TypeKind::Applied {
                base: c_tid,
                args: Box::new([]),
                outer: None,
            },
            vlie_types::Nullability::NotNull,
        );
        let b_args = parameterized_supertypes(db, view, c_ty)
            .iter()
            .find_map(|s| match s.kind(db) {
                TypeKind::Applied { base, args, .. } if *base == b_tid => Some(args.clone()),
                _ => None,
            })
            .expect("B must appear in C's parameterized supertypes");
        assert_eq!(b_args.len(), 1, "C : B<Tag>() must retain Tag");
        assert!(
            matches!(
                &b_args[0],
                TypeArg::Invariant(arg)
                    if matches!(arg.kind(db), TypeKind::Applied { base, .. } if *base == tag_tid)
            ),
            "expected B<Tag>, got B<{b_args:?}>"
        );
    }

    #[test]
    fn qualified_anonymous_nested_anonymous_and_local_inherit_members() {
        let (mut db, sf) = TestDb::single_java(
            "package p;\n\
             class Outer {\n\
                 class Inner {\n\
                     class Deep {\n\
                         void m() {}\n\
                     }\n\
                 }\n\
             }\n\
             class Use {\n\
                 void f(Outer outer) {\n\
                     outer.new Inner() {\n\
                         void run() {\n\
                             new Deep() {\n\
                                 void call() { m(); }\n\
                             };\n\
                             class Sub extends Deep {\n\
                                 void call2() { m(); }\n\
                             }\n\
                         }\n\
                     };\n\
                 }\n\
             }\n",
        );
        db.seal_workspace();
        let db = db.db();
        let file = sf.file_id(db);
        let view = ClassViewKey::of_file(db, file);
        let fim = vlie_resolve::file_import_map(db, sf);
        let outer_tid = vlie_def::resolve_type_id(db, "p", "Outer").expect("Outer");
        let inner_tid = vlie_resolve::resolved_nested_type(
            db,
            outer_tid,
            vlie_salsa::Name::new(db, smol_str::SmolStr::new_static("Inner")),
        )
        .expect("Outer.Inner");
        let deep_tid = vlie_resolve::resolved_nested_type(
            db,
            inner_tid,
            vlie_salsa::Name::new(db, smol_str::SmolStr::new_static("Deep")),
        )
        .expect("Outer.Inner.Deep");
        let functions = vlie_hir::file_functions(db, sf);
        let run_func = functions
            .iter()
            .copied()
            .find(|&f| {
                vlie_hir::inner_member_item(db, f).is_some_and(
                    |m| matches!(m, vlie_def::MemberItem::Method(m) if m.name.as_str() == "run"),
                )
            })
            .expect("run method");
        let run_body = vlie_hir::function_body(db, run_func);
        assert_eq!(run_body.body.anonymous_classes.len(), 1);
        let nested_anon_tid = vlie_hir::anonymous_class_type_id(db, run_func, 0);
        let sub_tid =
            vlie_hir::local_class_type_id(db, &run_body.body, run_func, 0).expect("Sub tid");

        assert!(
            direct_supertypes(db, view, nested_anon_tid).contains(&deep_tid),
            "nested anonymous creation inside qualified anonymous must extend Deep"
        );
        assert!(supertypes_resolved(db, view, nested_anon_tid));
        assert!(
            direct_supertypes(db, view, sub_tid).contains(&deep_tid),
            "nested local class inside qualified anonymous must extend Deep"
        );
        assert!(supertypes_resolved(db, view, sub_tid));

        for method_name in ["call", "call2"] {
            let method_func = functions
                .iter()
                .copied()
                .find(|&f| {
                    vlie_hir::inner_member_item(db, f).is_some_and(|m| {
                        matches!(m, vlie_def::MemberItem::Method(m) if m.name.as_str() == method_name)
                    })
                })
                .expect("inner call method");
            let bwsm = vlie_hir::function_body(db, method_func);
            let scope = bwsm.scopes.root;
            let resolved = crate::infer_compat::resolve_callee_in_body(
                db,
                &fim,
                method_func,
                &bwsm,
                scope,
                "m",
                &crate::infer_compat::InferredFacts,
            );
            assert!(
                resolved.iter().any(|r| matches!(
                    r,
                    vlie_resolve::ResolvedName::Member { owner, .. } if *owner == deep_tid
                )),
                "{method_name} must resolve m() to Outer.Inner.Deep::m, got {resolved:?}"
            );
        }
    }

    #[test]
    fn same_package_local_qualified_anonymous_sees_package_private_member_type() {
        let (mut db, sf) = TestDb::single_java(
            "package p;\n\
             class Use {\n\
                 void f() {\n\
                     class O {\n\
                         class I {\n\
                             class N {}\n\
                         }\n\
                     }\n\
                     O o = new O();\n\
                     o.new I() {\n\
                         N member;\n\
                     };\n\
                 }\n\
             }\n",
        );
        db.seal_workspace();
        let db = db.db();
        let file = sf.file_id(db);
        let view = ClassViewKey::of_file(db, file);
        let fim = vlie_resolve::file_import_map(db, sf);
        let func = vlie_hir::file_functions(db, sf)
            .iter()
            .copied()
            .find(|f| f.inner_class(db).is_none())
            .expect("Use.f");
        let bwsm = vlie_hir::function_body(db, func);
        let n_idx = bwsm
            .body
            .local_classes
            .iter()
            .position(|c| c.name.as_str() == "N")
            .expect("local member N") as u32;
        let n_tid = vlie_hir::local_class_type_id(db, &bwsm.body, func, n_idx).expect("N tid");
        let anon_tid = vlie_hir::anonymous_class_type_id(db, func, 0);
        let found =
            body_class_signature_name(db, view, &fim, anon_tid, SignatureScope::Members, "N");
        assert!(
            matches!(found, Some(SignatureTypeName::Class(tid)) if tid == n_tid),
            "same-package qualified anonymous creation must see package-private local member N, got {found:?}"
        );
    }

    #[test]
    fn hierarchy_resolved_handles_intersections() {
        use vlie_types::Nullability;

        let (mut db, _) = TestDb::single_java(
            "interface A {}\n\
             interface B {}\n\
             interface Bad extends Missing {}\n",
        );
        db.seal_workspace();
        let db = db.db();
        let applied = |name| {
            Type::new(
                db,
                TypeKind::Applied {
                    base: vlie_def::resolve_type_id(db, "", name).expect("class"),
                    args: Box::new([]),
                    outer: None,
                },
                Nullability::NotNull,
            )
        };
        let a = applied("A");
        let b = applied("B");
        let bad = applied("Bad");

        let ok = Type::new(
            db,
            TypeKind::Intersection(Box::new([a, b])),
            Nullability::NotNull,
        );
        assert!(hierarchy_resolved(db, ClassViewKey::POOL, ok));

        let unresolved = Type::new(
            db,
            TypeKind::Intersection(Box::new([a, bad])),
            Nullability::NotNull,
        );
        assert!(!hierarchy_resolved(db, ClassViewKey::POOL, unresolved));

        let with_error = Type::new(
            db,
            TypeKind::Intersection(Box::new([a, Type::new_error(db)])),
            Nullability::NotNull,
        );
        assert!(!hierarchy_resolved(db, ClassViewKey::POOL, with_error));
    }

    #[test]
    fn stated_supertype_arg_applies_to_contravariant_and_skips_primitives() {
        use vlie_def::SupertypeTypeArg;
        use vlie_types::{Nullability, PrimitiveType};

        let (mut db, _) = TestDb::single_java("class Item {}");
        db.seal_workspace();
        let db = db.db();
        let item_tid = vlie_def::resolve_type_id(db, "", "Item").expect("Item");
        let item_unknown = Type::new(
            db,
            TypeKind::Applied {
                base: item_tid,
                args: Box::new([]),
                outer: None,
            },
            Nullability::Unknown,
        );
        let item_nullable = Type::new(
            db,
            TypeKind::Applied {
                base: item_tid,
                args: Box::new([]),
                outer: None,
            },
            Nullability::Nullable,
        );
        let item_not_null = Type::new(
            db,
            TypeKind::Applied {
                base: item_tid,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );

        let contra = [TypeArg::Contravariant(item_unknown)];
        let stated_nullable = SupertypeTypeArg::Stated {
            nullable: true,
            ty: std::sync::Arc::new(SupertypeTypeArg::OwnTypeParam(0)),
        };
        let stated_not_null = SupertypeTypeArg::Stated {
            nullable: false,
            ty: std::sync::Arc::new(SupertypeTypeArg::OwnTypeParam(0)),
        };
        assert_eq!(
            type_arg_from_supertype_arg(db, ClassViewKey::POOL, None, &contra, &stated_nullable),
            TypeArg::Contravariant(item_nullable),
        );
        assert_eq!(
            type_arg_from_supertype_arg(db, ClassViewKey::POOL, None, &contra, &stated_not_null),
            TypeArg::Contravariant(item_not_null),
        );

        let int_ty = Type::new_primitive(db, PrimitiveType::Int);
        let unit_ty = Type::new_unit(db);
        assert_eq!(
            type_arg_from_supertype_arg(
                db,
                ClassViewKey::POOL,
                None,
                &[TypeArg::Invariant(int_ty)],
                &stated_nullable,
            ),
            TypeArg::Invariant(int_ty),
        );
        assert_eq!(
            type_arg_from_supertype_arg(
                db,
                ClassViewKey::POOL,
                None,
                &[TypeArg::Invariant(unit_ty)],
                &stated_nullable,
            ),
            TypeArg::Invariant(unit_ty),
        );
    }

    #[test]
    fn diamond_supertypes_are_deduplicated() {
        use vlie_types::Nullability;

        let (mut db, _) = TestDb::single_java(
            "interface Root<T> {}\n\
             interface Left<T> extends Root<T> {}\n\
             interface Right<T> extends Root<T> {}\n\
             class Diamond<T> implements Left<T>, Right<T> {}\n\
             class Item {}\n",
        );
        db.seal_workspace();
        let db = db.db();
        let diamond_tid = vlie_def::resolve_type_id(db, "", "Diamond").expect("Diamond");
        let root_tid = vlie_def::resolve_type_id(db, "", "Root").expect("Root");
        let item_ty = Type::new(
            db,
            TypeKind::Applied {
                base: vlie_def::resolve_type_id(db, "", "Item").expect("Item"),
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let diamond_ty = Type::new(
            db,
            TypeKind::Applied {
                base: diamond_tid,
                args: Box::new([TypeArg::Invariant(item_ty)]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let supertypes = parameterized_supertypes(db, ClassViewKey::POOL, diamond_ty);
        let root_count = supertypes
            .iter()
            .filter(|t| matches!(t.kind(db), TypeKind::Applied { base, .. } if *base == root_tid))
            .count();
        assert_eq!(
            root_count, 1,
            "diamond Root<Item> must appear once: {supertypes:?}"
        );
    }
