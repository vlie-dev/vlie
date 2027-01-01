// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-infer/src/walk/receiver_bounds.rs`.

use crate::prelude::*;
    use vlie_hir::FunctionLoc;
    use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};
    use vlie_types::{Nullability, Type, TypeKind};

    use crate::infer_compat::walk::receiver_bounds::*;

    #[test]
    fn applied_with_error_origin_returns_unresolved() {
        let mut fixture = TestDb::new();
        let (sf, file) = fixture.add_kotlin("fun f() {}\n");
        fixture.seal_workspace();
        let db = fixture.db();
        let func = FunctionLoc::of_member(db, file, vlie_def::ItemLoc::top_level(0), 0);
        let bwsm = vlie_hir::function_body(db, func);
        let fim = vlie_resolve::file_import_map(db, sf);
        let ctx = InferenceContext::new(db, func, bwsm, fim);

        let missing_id = TypeId::new(
            db,
            DeclOrigin::Error,
            FqName::from_segments("p", &["Missing"]),
        );
        let missing_ty = Type::new(
            db,
            TypeKind::Applied {
                base: missing_id,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        // Fast path.
        assert!(matches!(
            receiver_bound_classes(&ctx, missing_ty),
            ReceiverBounds::Unresolved(_)
        ));
        // A flexible type goes through the pending bounds loop.
        let flexible = Type::new(
            db,
            TypeKind::Flexible {
                lower: missing_ty,
                upper: missing_ty.or_null(db),
            },
            Nullability::Unknown,
        );
        assert!(matches!(
            receiver_bound_classes(&ctx, flexible),
            ReceiverBounds::Unresolved(_)
        ));
        // Modeled Kotlin builtin without stdlib still resolves to `Classes`.
        let string_id = TypeId::new(
            db,
            DeclOrigin::Error,
            FqName::from_segments("kotlin", &["String"]),
        );
        let string_ty = Type::new(
            db,
            TypeKind::Applied {
                base: string_id,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        assert!(matches!(
            receiver_bound_classes(&ctx, string_ty),
            ReceiverBounds::Classes(_)
        ));
    }
