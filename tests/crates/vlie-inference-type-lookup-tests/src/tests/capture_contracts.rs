// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

use vlie_type_views::capture_fixtures::{MutualCaptures, mutual_db};

#[test]
fn unprojected_nested_capture_preserves_same_key_self_placeholder() {
    let (mut db, sf) =
        TestDb::single_java("interface Box<A, B> {}\ninterface Self<T extends Self<T>> {}");
    db.seal_workspace();
    let db = db.db();
    let file_id = sf.file_id(db);
    let view = vlie_declaration_index::ClassViewKey::of_file(db, file_id);
    let box_tid =
        vlie_declaration_index::resolve_type_id_from(db, file_id, "", "Box").expect("Box");
    let self_tid =
        vlie_declaration_index::resolve_type_id_from(db, file_id, "", "Self").expect("Self");

    // Both the outer projected capture and the inner unprojected expression
    // capture share the same `(owner, index) = (Self, 0)`.
    let self_ph = Type::capture_self_placeholder(db, self_tid, 0);
    let inner_upper = Type::new(
        db,
        TypeKind::Applied {
            base: self_tid,
            args: Box::new([TypeArg::Invariant(self_ph)]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let inner_capture = Type::new(
        db,
        TypeKind::Captured {
            owner: self_tid,
            index: 0,
            upper: inner_upper,
            lower: None,
            site: vlie_type_model::CaptureSite::Expression(1),
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );
    // Outer projected capture has upper `Box<CAP_SELF, inner_capture>`.
    let outer_upper = Type::new(
        db,
        TypeKind::Applied {
            base: box_tid,
            args: Box::new([
                TypeArg::Invariant(self_ph),
                TypeArg::Invariant(inner_capture),
            ]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let outer_capture = Type::new(
        db,
        TypeKind::Captured {
            owner: self_tid,
            index: 0,
            upper: outer_upper,
            lower: None,
            site: vlie_type_model::CaptureSite::Argument(0),
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );

    let projected = scope::project_invocation_captures(db, view, outer_capture);
    let TypeKind::Applied { base, args, .. } = projected.kind(db) else {
        panic!("expected projected Applied Box, got {projected:?}");
    };
    assert_eq!(*base, box_tid);
    assert_eq!(args.len(), 2);
    assert_eq!(
        args[0],
        TypeArg::Star,
        "outer capture's own self-placeholder must project to `?`"
    );
    assert_eq!(
        args[1],
        TypeArg::Invariant(inner_capture),
        "unprojected inner capture with the same (owner, index) must keep its own self-placeholder"
    );
}

#[test]
fn project_invocation_captures_handles_deep_nesting_and_dag_without_blowup() {
    let (db, file) = mutual_db();
    let db = db.db();
    let captures = MutualCaptures::at(db, file, CaptureSite::Receiver);
    let view = captures.view;

    // 45-level binary DAG would visit 2^45 paths without memoization.
    let mut dag = captures.s;
    for _ in 0..45 {
        dag = captures.applied("Show", [TypeArg::Invariant(dag), TypeArg::Invariant(dag)]);
    }
    let projected_dag = scope::project_invocation_captures(db, view, dag);
    assert!(
        !projected_dag.has_transient_capture(db),
        "projected DAG must eliminate transient captures"
    );

    // Deep linear nesting beyond MAX_DEPTH must not overflow the stack.
    let mut deep = captures.s;
    for _ in 0..256 {
        deep = captures.applied("Box", [TypeArg::Invariant(deep)]);
    }
    let _ = scope::project_invocation_captures(db, view, deep);
}
