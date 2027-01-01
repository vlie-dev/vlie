// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-infer/src/refinements/join.rs`.

use crate::prelude::*;
    use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};

    use crate::infer_compat::refinements::join::*;

    #[test]
    fn upper_type_joining_unmarked_type_params_stays_non_null() {
        let db = TestDb::default();
        let db = db.db();
        let owner = TypeId::new(
            db,
            DeclOrigin::Source(vlie_core::FileId::new(1)),
            FqName::from_segments("test", &["Owner"]),
        );
        let t = Type::new(
            db,
            TypeKind::TypeParam { owner, index: 0 },
            Nullability::NotNull,
        );
        let u = Type::new(
            db,
            TypeKind::TypeParam { owner, index: 1 },
            Nullability::NotNull,
        );
        let joined = upper_type(
            db,
            ClassViewKey::POOL,
            &[Narrowing::IsType(t), Narrowing::IsType(u)],
            false,
        )
        .expect("intersection upper type");
        assert!(matches!(joined.kind(db), TypeKind::Intersection(_)));
        assert_eq!(joined.nullability(db), Nullability::NotNull);

        let t_null = Type::new(
            db,
            TypeKind::TypeParam { owner, index: 0 },
            Nullability::Nullable,
        );
        let u_null = Type::new(
            db,
            TypeKind::TypeParam { owner, index: 1 },
            Nullability::Nullable,
        );
        let joined_null = upper_type(
            db,
            ClassViewKey::POOL,
            &[Narrowing::IsType(t_null), Narrowing::IsType(u_null)],
            false,
        )
        .expect("nullable intersection upper type");
        assert_eq!(joined_null.nullability(db), Nullability::Nullable);
    }
