// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_symbols::{
    callables::{MAX_BOUND_DEPTH, ReceiverKeys},
    navigation::view_of,
};
use vlie_test_mocks::TestDb;
use vlie_type_model::Nullability;
use vlie_type_model::{Type, TypeKind};

#[test]
fn receiver_keys_revisits_type_param_at_shallower_depth() {
    let (mut db, file) =
        TestDb::single_kotlin("package p\ninterface Base\nclass Box<T : Base, A : T>\n");
    db.seal_workspace();
    let db_ref = db.db();
    let view = view_of(db_ref, file);
    let box_tid =
        vlie_declaration_index::resolve_type_id_from(db_ref, file.file_id(db_ref), "p", "Box")
            .expect("Box type");
    let t_param = Type::new(
        db_ref,
        TypeKind::TypeParam {
            owner: box_tid,
            index: 0,
        },
        Nullability::NotNull,
    );
    let a_param = Type::new(
        db_ref,
        TypeKind::TypeParam {
            owner: box_tid,
            index: 1,
        },
        Nullability::NotNull,
    );
    let intersection = Type::new(
        db_ref,
        TypeKind::Intersection(Box::new([a_param, t_param])),
        Nullability::NotNull,
    );
    // Convergent DAG in a single add_type call: A is popped first at
    // MAX_BOUND_DEPTH - 1 and pushes T at MAX_BOUND_DEPTH (where T's
    // bounds are not expanded); the intersection's own T then arrives at
    // MAX_BOUND_DEPTH - 1 and must still expand T's bound `p.Base`.
    let mut keys = ReceiverKeys::new(db_ref, view);
    keys.add_type(intersection, MAX_BOUND_DEPTH - 1);
    assert!(
        keys.keys().iter().any(|k| k == "p.Base"),
        "expected p.Base when T is revisited at shallower depth, got {:?}",
        keys.keys()
    );
}
