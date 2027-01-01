// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-infer/src/walk/java_property.rs`.

use crate::prelude::*;
    use vlie_def::ItemLoc;
    use vlie_hir::FunctionLoc;
    use vlie_resolve::import_map::file_import_map;
    use vlie_salsa::TestDb;
    use vlie_types::PrimitiveType;

    use crate::infer_compat::walk::java_property::*;

    #[test]
    fn same_type_handles_deeply_nested_applied_and_array_types_without_overflow() {
        let (mut fixture, sf) = TestDb::single_kotlin("class Box<T>\nfun f() {}");
        fixture.seal_workspace();
        let db = fixture.db();
        let func = FunctionLoc::of_member(db, sf.file_id(db), ItemLoc::top_level(1), 0);
        let body = vlie_hir::function_body(db, func);
        let imports = file_import_map(db, sf);
        let ctx = InferenceContext::new(db, func, body, imports);
        let box_id = vlie_def::resolve_type_id(db, "", "Box").expect("Box resolves");

        let mut applied_a = Type::new_primitive(db, PrimitiveType::Int);
        let mut applied_b = Type::new_primitive(db, PrimitiveType::Long);
        let mut array_a = Type::new_primitive(db, PrimitiveType::Int);
        let mut array_b = Type::new_primitive(db, PrimitiveType::Long);
        for _ in 0..200 {
            applied_a = Type::new(
                db,
                TypeKind::Applied {
                    base: box_id,
                    args: Box::new([TypeArg::Invariant(applied_a)]),
                    outer: None,
                },
                Nullability::NotNull,
            );
            applied_b = Type::new(
                db,
                TypeKind::Applied {
                    base: box_id,
                    args: Box::new([TypeArg::Invariant(applied_b)]),
                    outer: None,
                },
                Nullability::NotNull,
            );
            array_a = Type::new(db, TypeKind::Array(array_a), Nullability::NotNull);
            array_b = Type::new(db, TypeKind::Array(array_b), Nullability::NotNull);
        }

        assert!(same_type(&ctx, applied_a, applied_a));
        assert!(same_type(&ctx, array_a, array_a));
        assert!(!same_type(&ctx, applied_a, applied_b));
        assert!(!same_type(&ctx, array_a, array_b));
    }
