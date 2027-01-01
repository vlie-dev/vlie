// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-infer/src/walk/kotlin_call/candidate.rs`.

use crate::prelude::*;
    use crate::infer_compat::walk::kotlin_call::candidate::*;
    use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};
    use vlie_types::TypeArg;

    #[test]
    fn equivalent_generic_signatures_matches_platform_recursive_bounds() {
        let tdb = TestDb::default();
        let db = tdb.db();
        let a_owner = TypeId::new(
            db,
            DeclOrigin::Bytecode,
            FqName::new("p".into(), Box::new(["A".into()])),
        );
        let b_owner = TypeId::new(
            db,
            DeclOrigin::Bytecode,
            FqName::new("p".into(), Box::new(["B".into()])),
        );
        let comparable = TypeId::new(
            db,
            DeclOrigin::Bytecode,
            FqName::new("java.lang".into(), Box::new(["Comparable".into()])),
        );
        let a_plat = Type::new(
            db,
            TypeKind::TypeParam {
                owner: a_owner,
                index: 0,
            },
            Nullability::Unknown,
        );
        let b_plat = Type::new(
            db,
            TypeKind::TypeParam {
                owner: b_owner,
                index: 0,
            },
            Nullability::Unknown,
        );
        let b_non_null = Type::new(
            db,
            TypeKind::TypeParam {
                owner: b_owner,
                index: 0,
            },
            Nullability::NotNull,
        );
        let bound = |param| {
            Type::new(
                db,
                TypeKind::Applied {
                    base: comparable,
                    args: Box::new([TypeArg::Invariant(param)]),
                    outer: None,
                },
                Nullability::Unknown,
            )
        };
        let a_bounds = [vec![bound(a_plat)]];
        let b_plat_bounds = [vec![bound(b_plat)]];
        let b_non_null_bounds = [vec![bound(b_non_null)]];
        assert!(equivalent_generic_signatures(
            db,
            &GenericSignature {
                owner: a_owner,
                bounds: &a_bounds,
                receiver: None,
                params: &[a_plat],
            },
            &GenericSignature {
                owner: b_owner,
                bounds: &b_plat_bounds,
                receiver: None,
                params: &[b_plat],
            },
            1,
        ));
        assert!(!equivalent_generic_signatures(
            db,
            &GenericSignature {
                owner: a_owner,
                bounds: &a_bounds,
                receiver: None,
                params: &[a_plat],
            },
            &GenericSignature {
                owner: b_owner,
                bounds: &b_non_null_bounds,
                receiver: None,
                params: &[b_non_null],
            },
            1,
        ));
    }
