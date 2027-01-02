// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Candidate identity is the structural equality used by Salsa backdating.

use vlie_declaration_index::resolve_type_id_from;
use vlie_hir_queries::function_body;
use vlie_name_completion::{CompletionCandidate, CompletionCandidateKind as Kind};
use vlie_salsa::{FileId, TestDb};

use crate::common::func_loc;

#[test]
fn candidate_equality_includes_every_declaration_identity_field() {
    let (mut db, file) =
        TestDb::single_java("class A { void f(int x, int y) {} void g(int z) {} } class B {}");
    db.seal_workspace();
    let first = func_loc(&db, file, 0);
    let second = func_loc(&db, file, 1);
    let body = function_body(db.db(), first);
    let mut bindings = body.body.bindings.iter().map(|(id, _)| id);
    let x = bindings.next().unwrap();
    let y = bindings.next().unwrap();
    let file = file.file_id(db.db());
    let a = resolve_type_id_from(db.db(), file, "", "A").unwrap();
    let b = resolve_type_id_from(db.db(), file, "", "B").unwrap();

    let candidate = |name: &str, kind| CompletionCandidate {
        name: name.into(),
        kind,
    };
    for (same_name, changed_identity) in [
        (Kind::Local(x), Kind::Local(y)),
        (
            Kind::Captured {
                owner: first,
                binding: x,
            },
            Kind::Captured {
                owner: second,
                binding: x,
            },
        ),
        (
            Kind::Captured {
                owner: first,
                binding: x,
            },
            Kind::Captured {
                owner: first,
                binding: y,
            },
        ),
        (
            Kind::TopLevel {
                file,
                item_index: 0,
            },
            Kind::TopLevel {
                file: FileId::new(77),
                item_index: 0,
            },
        ),
        (
            Kind::TopLevel {
                file,
                item_index: 0,
            },
            Kind::TopLevel {
                file,
                item_index: 1,
            },
        ),
        (
            Kind::Member {
                owner: a,
                member_index: 0,
            },
            Kind::Member {
                owner: b,
                member_index: 0,
            },
        ),
        (
            Kind::Member {
                owner: a,
                member_index: 0,
            },
            Kind::Member {
                owner: a,
                member_index: 1,
            },
        ),
        (Kind::Type(a), Kind::Type(b)),
        (
            Kind::Extension {
                receiver: a,
                member_index: 0,
            },
            Kind::Extension {
                receiver: b,
                member_index: 0,
            },
        ),
        (
            Kind::Extension {
                receiver: a,
                member_index: 0,
            },
            Kind::Extension {
                receiver: a,
                member_index: 1,
            },
        ),
        (
            Kind::Member {
                owner: a,
                member_index: 0,
            },
            Kind::Extension {
                receiver: a,
                member_index: 0,
            },
        ),
    ] {
        let original = candidate("x", same_name);
        assert_eq!(original, original.clone());
        assert_ne!(original, candidate("x", changed_identity));
        assert_ne!(original, candidate("y", original.kind.clone()));
    }
}
