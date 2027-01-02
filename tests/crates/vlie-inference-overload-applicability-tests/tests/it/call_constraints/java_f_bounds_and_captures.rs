// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for mutually dependent F-bounded cycles and blind vs. captured
//! Java solution projections (`types`, `inputs`, `resolutions`).

use vlie_inference_overload_applicability::call_constraints::solve;
use vlie_type_model::{Nullability, Type, TypeKind};

use super::{cov, inv, japp, java_ctx, java_db, java_problem, jcls, tparam};
use crate::common::resolve_class;

#[test]
fn java_mutually_dependent_f_bounded_cycle_resolves_simultaneously() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let a = tparam(db, owner, 0, Nullability::Unknown);
    let b = tparam(db, owner, 1, Nullability::Unknown);
    let box_b = japp(db, "test", "Box", &[inv(b)]);
    let box_a = japp(db, "test", "Box", &[inv(a)]);

    let p = java_problem(owner, vec![vec![box_b], vec![box_a]], vec![], None);
    let sol = solve(&ctx, &p);

    assert!(!sol.inconsistent);
    assert_eq!(sol.informed, vec![false, false]);
    let box_cls = resolve_class(db, "test", "Box");
    for ty in &sol.types {
        assert!(matches!(
            ty.map(|t| t.kind(db)),
            Some(TypeKind::Applied { base, args, .. }) if *base == box_cls && args.len() == 1
        ));
    }
}

#[test]
fn java_blind_and_captured_variables_report_distinct_types_inputs_and_resolutions() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let a = tparam(db, owner, 0, Nullability::Unknown);
    let b = tparam(db, owner, 1, Nullability::Unknown);
    let num = jcls(db, "java.lang", "Number");
    let obj = jcls(db, "java.lang", "Object");
    let box_a = japp(db, "test", "Box", &[inv(a)]);
    let box_cov_num = japp(db, "test", "Box", &[cov(num)]);

    let p = java_problem(
        owner,
        vec![vec![], vec![]],
        vec![(box_a, box_cov_num), (b, Type::new_error(db))],
        None,
    );
    let sol = solve(&ctx, &p);

    assert!(!sol.inconsistent);
    assert_eq!(sol.types, vec![Some(num), None]);
    assert!(matches!(
        sol.inputs[0].map(|ty| ty.kind(db)),
        Some(TypeKind::Captured { .. })
    ));
    assert_eq!(sol.inputs[1], None);
    assert!(matches!(
        sol.resolutions[0].map(|ty| ty.kind(db)),
        Some(TypeKind::Captured { .. })
    ));
    assert_eq!(sol.resolutions[1], Some(obj));
}
