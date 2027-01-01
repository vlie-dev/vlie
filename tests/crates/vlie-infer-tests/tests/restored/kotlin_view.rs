// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-infer/src/kotlin_view.rs`.

use crate::prelude::*;
    use vlie_salsa::TestDb;

    use crate::infer_compat::kotlin_view::*;

    /// The views a Java file's and a Kotlin file's reader takes.
    fn views(db: &TestDb, java: vlie_salsa::SourceFile) -> [ClassViewKey<'_>; 2] {
        let java = ClassViewKey::of_file(db.db(), java.file_id(db.db()));
        [java, ClassViewKey::POOL]
    }

    #[test]
    fn a_value_type_is_a_primitive_to_java_and_a_class_to_kotlin() {
        let (db, java) = TestDb::single_java("class A { }");
        let [java, kotlin] = views(&db, java);
        let db = db.db();
        assert_eq!(
            value_type(db, java, PrimitiveType::Int),
            Type::new_primitive(db, PrimitiveType::Int)
        );
        assert_eq!(unit_type(db, java), Type::new_unit(db));
        let int = value_type(db, kotlin, PrimitiveType::Int);
        assert!(int.is_bare(db, WellKnownType::KotlinInt));
        let kotlin_unit = unit_type(db, kotlin);
        assert!(kotlin_unit.is_bare(db, WellKnownType::KotlinUnit));
        assert!(is_unit(db, java, Type::new_unit(db)));
        assert!(!is_unit(db, java, kotlin_unit));
        assert!(is_unit(db, kotlin, Type::new_unit(db)));
        assert!(is_unit(db, kotlin, kotlin_unit));
        assert_eq!(primitive_of(db, int), Some(PrimitiveType::Int));
        assert_eq!(primitive_of(db, int.or_null(db)), None);
    }

    #[test]
    fn kotlin_reads_java_primitives_with_modeled_builtins_without_stdlib() {
        let (db, _) = TestDb::single_kotlin("fun f() = 1");
        let db = db.db();
        let view = ClassViewKey::POOL;
        for primitive in PrimitiveType::ALL {
            let name = primitive.kotlin_name();
            assert!(vlie_def::resolve_type_id_in_view(db, view, "kotlin", name).is_none());
            let expected = vlie_def::kotlin_builtin_type_id(db, name).unwrap();
            assert_eq!(expected.origin(db), vlie_salsa::DeclOrigin::Error);
            let jvm = Type::new_primitive(db, primitive);
            let read = crate::infer_compat::platform_reading::canonicalize_type_in_view(db, view, jvm);
            assert!(matches!(read.kind(db), TypeKind::Applied { base, args, .. }
                if *base == expected && args.is_empty()));
            assert_eq!(primitive_of_kotlin_class(db, read), Some(primitive));
            if primitive == PrimitiveType::Int {
                let number = builtin(db, view, "Number");
                let any = builtin(db, view, "Any");
                let mut checker = crate::infer_compat::subtype_checker::SubtypeChecker::new(db, view);
                assert!(checker.is_subtype(read, number));
                assert!(checker.is_subtype(number, any));
            }
        }
    }

    #[test]
    fn non_null_intersection_refines_components_idempotently() {
        let (mut db, file) = TestDb::single_kotlin("class Box<T>");
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::of_file(db, file.file_id(db));
        let int = value_type(db, view, PrimitiveType::Int);
        let nullable_int = int.with_top_nullability(db, Nullability::Nullable);
        let null_only = Type::new(
            db,
            TypeKind::Intersection(Box::new([nullable_int, Type::null_type(db)])),
            Nullability::Nullable,
        );
        let bottom = Type::new_never(db, Nullability::NotNull);
        let narrowed = non_null(db, view, null_only);
        assert!(matches!(narrowed.kind(db), TypeKind::Intersection(parts)
            if parts.as_ref() == [int, bottom]));
        assert_eq!(non_null(db, view, narrowed), narrowed);

        let owner = vlie_def::resolve_type_id_in_view(db, view, "", "Box").unwrap();
        let variable = Type::new(
            db,
            TypeKind::TypeParam { owner, index: 0 },
            Nullability::Nullable,
        );
        let definitely = non_null(db, view, variable);
        assert!(matches!(definitely.kind(db), TypeKind::Intersection(_)));
        assert_eq!(non_null(db, view, definitely), definitely);
        let nested = Type::new(
            db,
            TypeKind::Intersection(Box::new([definitely, int])),
            Nullability::NotNull,
        );
        assert_eq!(non_null(db, view, nested), nested);
    }

    #[test]
    fn kotlin_reads_java_int_as_the_builtin_visible_in_its_compilation() {
        use std::collections::BTreeMap;

        use vlie_salsa::{Compilation, CompilationId, FileCompilations};

        let mut db = TestDb::new();
        let (_, hidden) = db.add_kotlin("package kotlin; class Int");
        let (_, visible) = db.add_kotlin("package kotlin; class Int");
        let (_, reader) = db.add_kotlin("fun f() = 1");
        db.seal_workspace();
        let id = |name: &str| CompilationId {
            module: "stdlib".into(),
            name: name.into(),
        };
        let compilations = FileCompilations::new(
            db.db(),
            BTreeMap::from([
                (hidden, id("hidden")),
                (visible, id("visible")),
                (reader, id("visible")),
            ]),
            BTreeMap::from([
                (id("hidden"), Compilation::default()),
                (id("visible"), Compilation::default()),
            ]),
        );
        db.db_mut().set_file_compilations(compilations);
        let db = db.db();
        let jvm = Type::new_primitive(db, PrimitiveType::Int);
        let mut read_classes = Vec::new();
        for (file, declaration) in [(hidden, hidden), (reader, visible)] {
            let view = ClassViewKey::of_file(db, file);
            assert_ne!(view, ClassViewKey::POOL);
            let expected = vlie_def::resolve_type_id_in_view(db, view, "kotlin", "Int").unwrap();
            assert_eq!(
                expected.origin(db),
                vlie_salsa::DeclOrigin::Source(declaration)
            );
            let read = crate::infer_compat::platform_reading::canonicalize_type_in_view(db, view, jvm);
            assert!(matches!(read.kind(db), TypeKind::Applied { base, args, .. }
                if *base == expected && args.is_empty()));
            assert_eq!(
                primitive_of_kotlin_class(db, read),
                Some(PrimitiveType::Int)
            );
            read_classes.push(read);
        }
        assert_ne!(read_classes[0], read_classes[1]);
    }

    #[test]
    fn kotlin_reads_a_java_array_as_an_array_class() {
        let (db, _) = TestDb::single_java("class A { }");
        let db = db.db();
        let view = ClassViewKey::POOL;
        let int = Type::new_primitive(db, PrimitiveType::Int);
        let row = Type::new(db, TypeKind::Array(int), Nullability::Unknown);
        let grid = Type::new(db, TypeKind::Array(row), Nullability::Unknown);
        let read = |ty| crate::infer_compat::platform_reading::canonicalize_type_in_view(db, view, ty);

        let row = read(row);
        assert!(matches!(row.kind(db), TypeKind::Applied { base, args, .. }
            if base.fqn(db).class_path[..] == ["IntArray"] && args.is_empty()));
        assert_eq!(row.nullability(db), Nullability::Unknown);
        assert_eq!(
            array_element(db, view, row),
            Some(value_type(db, view, PrimitiveType::Int))
        );
        assert_eq!(array_element(db, view, read(grid)), Some(row));
        assert!(!read(grid).has_java_type(db));
    }
