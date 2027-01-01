// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-infer/src/lowering_facts.rs`.

use crate::prelude::*;
    use vlie_def::{ClassViewKey, resolve_type_id_in_view};
    use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};

    use crate::infer_compat::lowering_facts::*;

    #[test]
    fn kotlin_invalid_sam_and_suspend_mismatches_record_no_coercion() {
        let (mut db, sf) = TestDb::single_kotlin(
            "fun interface Consumer { fun accept(x: Int) }\n\
             fun interface Runnable { fun run() }",
        );
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::of_file(db, sf.file_id(db));
        let consumer_id = resolve_type_id_in_view(db, view, "", "Consumer").expect("Consumer");
        let consumer = Type::new(
            db,
            TypeKind::Applied {
                base: consumer_id,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let int_ty = crate::infer_compat::kotlin_view::value_type(db, view, PrimitiveType::Int);
        let string_ty = Type::new(
            db,
            TypeKind::Applied {
                base: TypeId::new(
                    db,
                    DeclOrigin::Error,
                    FqName::from_segments("kotlin", &["String"]),
                ),
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let unit_ty = crate::infer_compat::kotlin_view::unit_type(db, view);
        let fn_ty = |params: &[_], suspend: bool| {
            Type::new(
                db,
                TypeKind::Function {
                    receiver: None,
                    params: params.into(),
                    ret: unit_ty,
                    suspend,
                },
                Nullability::NotNull,
            )
        };

        let mut out = Vec::new();
        // Arity mismatch: () -> Unit to Consumer(Int)
        classify_value_coercions(
            db,
            view,
            SamRule::Kotlin,
            fn_ty(&[], false),
            consumer,
            false,
            &mut out,
        );
        assert!(
            out.iter().all(|c| c.kind != CoercionKind::SamConversion),
            "arity mismatch must not record SamConversion: {out:?}"
        );

        // Parameter type mismatch: (String) -> Unit to Consumer(Int)
        out.clear();
        classify_value_coercions(
            db,
            view,
            SamRule::Kotlin,
            fn_ty(&[string_ty], false),
            consumer,
            false,
            &mut out,
        );
        assert!(
            out.iter().all(|c| c.kind != CoercionKind::SamConversion),
            "param type mismatch must not record SamConversion: {out:?}"
        );

        // Valid SAM conversion: (Int) -> Unit to Consumer(Int)
        out.clear();
        classify_value_coercions(
            db,
            view,
            SamRule::Kotlin,
            fn_ty(&[int_ty], false),
            consumer,
            false,
            &mut out,
        );
        assert!(out.iter().any(|c| c.kind == CoercionKind::SamConversion));

        // Invalid suspend conversions (arity and parameter type mismatches)
        for bad_from in [fn_ty(&[], false), fn_ty(&[string_ty], false)] {
            out.clear();
            classify_value_coercions(
                db,
                view,
                SamRule::Kotlin,
                bad_from,
                fn_ty(&[int_ty], true),
                false,
                &mut out,
            );
            assert!(
                out.iter()
                    .all(|c| c.kind != CoercionKind::SuspendConversion),
                "invalid suspend mismatch must not record SuspendConversion: {out:?}"
            );
        }

        // Valid suspend conversion: (Int) -> Unit to suspend (Int) -> Unit
        out.clear();
        classify_value_coercions(
            db,
            view,
            SamRule::Kotlin,
            fn_ty(&[int_ty], false),
            fn_ty(&[int_ty], true),
            false,
            &mut out,
        );
        assert!(
            out.iter()
                .any(|c| c.kind == CoercionKind::SuspendConversion)
        );
    }

    #[test]
    fn argument_targets_and_coercions_dedup_deterministically() {
        let db = TestDb::default();
        let db = db.db();
        let e0: ExprId<'_> = la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(0));
        let int_ty = Type::new_primitive(db, PrimitiveType::Int);
        let long_ty = Type::new_primitive(db, PrimitiveType::Long);
        let double_ty = Type::new_primitive(db, PrimitiveType::Double);

        let mut t1 = vec![(e0, long_ty), (e0, int_ty), (e0, long_ty)];
        let mut t2 = vec![(e0, int_ty), (e0, long_ty), (e0, int_ty)];
        sort_and_dedup_argument_targets(db, &mut t1);
        sort_and_dedup_argument_targets(db, &mut t2);
        assert_eq!(t1, t2);
        assert_eq!(t1.len(), 2);

        let c_a = Coercion {
            kind: CoercionKind::PrimitiveWidening,
            from: int_ty,
            to: long_ty,
        };
        let c_b = Coercion {
            kind: CoercionKind::PrimitiveWidening,
            from: int_ty,
            to: double_ty,
        };
        let mut e1 = vec![(e0, c_b), (e0, c_a), (e0, c_b)];
        let mut e2 = vec![(e0, c_a), (e0, c_b), (e0, c_a)];
        sort_and_dedup_coercions(db, &mut e1);
        sort_and_dedup_coercions(db, &mut e2);
        assert_eq!(e1, e2);
        assert_eq!(e1.len(), 2);
    }

    #[test]
    fn sam_conversion_compatible_handles_contravariant_and_star_wildcards() {
        let mut db = TestDb::new();
        db.add_java("package java.lang; public class Object {}");
        db.add_java("package java.lang; public class String {}");
        db.add_java("package java.lang; public class Integer {}");
        let (_, java_file) = db.add_java("interface Consumer<T> { void accept(T t); }\n");
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::of_file(db, java_file);
        let consumer_id = resolve_type_id_in_view(db, view, "", "Consumer").expect("Consumer");
        let applied = |pkg: &str, name: &str| {
            Type::new(
                db,
                TypeKind::Applied {
                    base: resolve_type_id_in_view(db, view, pkg, name).expect(name),
                    args: Box::new([]),
                    outer: None,
                },
                Nullability::NotNull,
            )
        };
        let object_ty = applied("java.lang", "Object");
        let string_ty = applied("java.lang", "String");
        let integer_ty = applied("java.lang", "Integer");
        let unit_ty = Type::new_unit(db);
        let fn_of = |param| {
            Type::new(
                db,
                TypeKind::Function {
                    receiver: None,
                    params: Box::new([param]),
                    ret: unit_ty,
                    suspend: false,
                },
                Nullability::NotNull,
            )
        };
        let consumer_super_string = Type::new(
            db,
            TypeKind::Applied {
                base: consumer_id,
                args: Box::new([vlie_types::TypeArg::Contravariant(string_ty)]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let consumer_star = Type::new(
            db,
            TypeKind::Applied {
                base: consumer_id,
                args: Box::new([vlie_types::TypeArg::Star]),
                outer: None,
            },
            Nullability::NotNull,
        );

        let mut checker = SubtypeChecker::new(db, view).with_sam_rule(SamRule::Java);
        assert!(
            sam_conversion_compatible(
                db,
                view,
                SamRule::Java,
                &mut checker,
                fn_of(string_ty),
                consumer_super_string,
            ),
            "(String) -> void must convert to Consumer<? super String>"
        );
        assert!(
            sam_conversion_compatible(
                db,
                view,
                SamRule::Java,
                &mut checker,
                fn_of(object_ty),
                consumer_super_string,
            ),
            "(Object) -> void must convert to Consumer<? super String>"
        );
        assert!(
            !sam_conversion_compatible(
                db,
                view,
                SamRule::Java,
                &mut checker,
                fn_of(integer_ty),
                consumer_super_string,
            ),
            "(Integer) -> void must not convert to Consumer<? super String>"
        );
        assert!(
            sam_conversion_compatible(
                db,
                view,
                SamRule::Java,
                &mut checker,
                fn_of(object_ty),
                consumer_star,
            ),
            "(Object) -> void must convert to Consumer<?>"
        );
        assert!(
            !sam_conversion_compatible(
                db,
                view,
                SamRule::Java,
                &mut checker,
                fn_of(integer_ty),
                consumer_star,
            ),
            "(Integer) -> void must not convert to Consumer<?>"
        );
    }

    #[test]
    fn sam_descriptor_adaptation_erases_raw_targets_and_preserves_partial_wildcard_bounds() {
        let mut db = TestDb::new();
        db.add_java("package java.lang; public class Object {}");
        db.add_java("package java.lang; public class String {}");
        let (_, java_file) = db.add_java(
            "class Box<T> {}\n\
             interface RawConsumer<T> { void accept(Box<T> b); }\n\
             interface Bounded<M extends Box<Missing>> { void on(M m); }\n",
        );
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::of_file(db, java_file);
        let box_id = resolve_type_id_in_view(db, view, "", "Box").expect("Box");
        let raw_consumer_id =
            resolve_type_id_in_view(db, view, "", "RawConsumer").expect("RawConsumer");
        let bounded_id = resolve_type_id_in_view(db, view, "", "Bounded").expect("Bounded");
        let string_ty = Type::new(
            db,
            TypeKind::Applied {
                base: resolve_type_id_in_view(db, view, "java.lang", "String").expect("String"),
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let raw_box = Type::new(
            db,
            TypeKind::Applied {
                base: box_id,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let box_of_string = Type::new(
            db,
            TypeKind::Applied {
                base: box_id,
                args: Box::new([vlie_types::TypeArg::Invariant(string_ty)]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let unit_ty = Type::new_unit(db);
        let fn_of = |param| {
            Type::new(
                db,
                TypeKind::Function {
                    receiver: None,
                    params: Box::new([param]),
                    ret: unit_ty,
                    suspend: false,
                },
                Nullability::NotNull,
            )
        };

        // 1. Raw functional interface: `RawConsumer` erases `Box<T>` to raw `Box`
        // (JLS 9.9), NOT `Box<Object>`.
        let t_param = Type::new(
            db,
            TypeKind::TypeParam {
                owner: raw_consumer_id,
                index: 0,
            },
            Nullability::NotNull,
        );
        let box_of_t = Type::new(
            db,
            TypeKind::Applied {
                base: box_id,
                args: Box::new([vlie_types::TypeArg::Invariant(t_param)]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let raw_adapt = SamDescriptorAdaptation::new(db, view, raw_consumer_id, &[], None)
            .expect("raw adaptation");
        assert!(raw_adapt.is_raw());
        let adapted_raw_param = raw_adapt.adapt(db, view, box_of_t);
        assert!(
            matches!(
                adapted_raw_param.kind(db),
                TypeKind::Applied { base, args, .. } if *base == box_id && args.is_empty()
            ),
            "raw RawConsumer must erase Box<T> to raw Box, got {adapted_raw_param:?}"
        );

        let raw_consumer = Type::new(
            db,
            TypeKind::Applied {
                base: raw_consumer_id,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let mut checker = SubtypeChecker::new(db, view).with_sam_rule(SamRule::Java);
        assert!(
            sam_conversion_compatible(
                db,
                view,
                SamRule::Java,
                &mut checker,
                fn_of(raw_box),
                raw_consumer,
            ),
            "(Box) -> void must convert to raw RawConsumer"
        );
        assert!(
            sam_conversion_compatible(
                db,
                view,
                SamRule::Java,
                &mut checker,
                fn_of(box_of_string),
                raw_consumer,
            ),
            "(Box<String>) -> void must convert to raw RawConsumer via erased Box"
        );
        assert!(
            !sam_conversion_compatible(
                db,
                view,
                SamRule::Java,
                &mut checker,
                fn_of(string_ty),
                raw_consumer,
            ),
            "(String) -> void must not convert to raw RawConsumer"
        );

        // 2. Wildcard functional interface with partially unresolved bound
        // `Bounded<M extends Box<Missing>>` used as `Bounded<?>`: preserves
        // the outer classifier `Box` rather than collapsing to `Object`.
        let m_param = Type::new(
            db,
            TypeKind::TypeParam {
                owner: bounded_id,
                index: 0,
            },
            Nullability::NotNull,
        );
        let star_adapt =
            SamDescriptorAdaptation::new(db, view, bounded_id, &[vlie_types::TypeArg::Star], None)
                .expect("wildcard adaptation");
        assert!(!star_adapt.is_raw());
        let adapted_bounded_param = star_adapt.adapt(db, view, m_param);
        assert!(
            matches!(
                adapted_bounded_param.kind(db),
                TypeKind::Applied { base, .. } if *base == box_id
            ),
            "Bounded<?> must preserve outer Box from `M extends Box<Missing>`, got {adapted_bounded_param:?}"
        );

        let bounded_star = Type::new(
            db,
            TypeKind::Applied {
                base: bounded_id,
                args: Box::new([vlie_types::TypeArg::Star]),
                outer: None,
            },
            Nullability::NotNull,
        );
        assert!(
            sam_conversion_compatible(
                db,
                view,
                SamRule::Java,
                &mut checker,
                fn_of(box_of_string),
                bounded_star,
            ),
            "(Box<String>) -> void must convert to Bounded<?>"
        );
        assert!(
            !sam_conversion_compatible(
                db,
                view,
                SamRule::Java,
                &mut checker,
                fn_of(string_ty),
                bounded_star,
            ),
            "(String) -> void must not convert to Bounded<?>"
        );
    }
