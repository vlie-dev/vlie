// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-infer/src/walk/class_ref.rs`.

use crate::prelude::*;
    use vlie_def::ItemLoc;
    use vlie_hir::FunctionLoc;
    use vlie_resolve::import_map::file_import_map;
    use vlie_salsa::TestDb;

    use crate::infer_compat::walk::class_ref::*;

    #[test]
    fn java_rejects_kclass_java_property() {
        let mut fixture = TestDb::new();
        fixture.add_kotlin("package kotlin.reflect\ninterface KClass<T : Any>");
        let (sf, file_id) = fixture.add_java("class C { void f() {} }");
        fixture.seal_workspace();
        let db = fixture.db();
        let func = FunctionLoc::of_member(db, file_id, ItemLoc::top_level(0), 0);
        let body = vlie_hir::function_body(db, func);
        let imports = file_import_map(db, sf);
        let ctx = InferenceContext::new(db, func, body, imports);
        let string_ty = crate::infer_compat::walk::entry::string_type(db, ctx.view);
        let kclass = applied(
            &ctx,
            WellKnownType::KotlinKClass,
            TypeArg::Invariant(string_ty),
            Nullability::NotNull,
        );
        assert!(
            java_class_of_kclass(&ctx, &kclass, "java").is_none(),
            "Java code must not resolve Kotlin's KClass.java intrinsic"
        );
    }

    #[test]
    fn not_null_and_java_class_of_kclass_strip_nullable_and_platform_nullability() {
        let mut fixture = TestDb::new();
        fixture.add_kotlin("package kotlin.reflect\ninterface KClass<T : Any>");
        let (sf, file_id) = fixture.add_kotlin("class Box\nfun f() {}");
        fixture.seal_workspace();
        let db = fixture.db();
        let func = FunctionLoc::of_member(db, file_id, ItemLoc::top_level(1), 0);
        let body = vlie_hir::function_body(db, func);
        let imports = file_import_map(db, sf);
        let ctx = InferenceContext::new(db, func, body, imports);
        let box_id = vlie_def::resolve_type_id(db, "", "Box").expect("Box resolves");
        let nullable_box = Type::new(
            db,
            TypeKind::Applied {
                base: box_id,
                args: Box::default(),
                outer: None,
            },
            Nullability::Nullable,
        );
        let platform_box = Type::new(
            db,
            TypeKind::Applied {
                base: box_id,
                args: Box::default(),
                outer: None,
            },
            Nullability::Unknown,
        );
        assert_eq!(
            not_null(&ctx, nullable_box).nullability(db),
            Nullability::NotNull
        );
        assert_eq!(
            not_null(&ctx, platform_box).nullability(db),
            Nullability::NotNull
        );

        for raw in [nullable_box, platform_box] {
            let kclass = applied(
                &ctx,
                WellKnownType::KotlinKClass,
                TypeArg::Covariant(raw),
                Nullability::NotNull,
            );
            let InferTy::Resolved(java_cls) =
                java_class_of_kclass(&ctx, &kclass, "java").expect("KClass.java resolves")
            else {
                panic!("expected resolved Java Class type");
            };
            let TypeKind::Applied { args, .. } = java_cls.kind(db) else {
                panic!("expected Applied Class type");
            };
            let [TypeArg::Covariant(inner)] = args.as_ref() else {
                panic!("expected single covariant arg, got {args:?}");
            };
            assert_eq!(inner.nullability(db), Nullability::NotNull);
        }
    }
