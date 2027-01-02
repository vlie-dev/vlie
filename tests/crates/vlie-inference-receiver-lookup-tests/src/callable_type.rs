// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::fixture::{applied, flexible, nominal};
use vlie_inference_receiver_lookup::callable_type::unwrap_callable_type;
use vlie_test_mocks::TestDb;
use vlie_type_model::Nullability;

#[test]
fn callable_unwrap_preserves_outer_and_leaf_nullability() {
    let fixture = TestDb::new();
    let db = fixture.db();
    let value = applied(db, nominal(db, "p", "Callable"), &[]);
    let nullable = value.or_null(db);
    assert_eq!(unwrap_callable_type(db, value), value);
    let inner = flexible(db, value, nullable);
    assert_eq!(unwrap_callable_type(db, inner), value);
    let nested = flexible(db, inner, nullable);
    assert_eq!(unwrap_callable_type(db, nested), value);
    assert_eq!(
        unwrap_callable_type(db, nested.with_top_nullability(db, Nullability::Nullable)),
        nullable
    );
    let inner_nullable = flexible(db, nullable, nullable);
    assert_eq!(unwrap_callable_type(db, inner_nullable), nullable);
}

#[test]
fn callable_unwrap_depth_bound_keeps_remaining_structure() {
    let fixture = TestDb::new();
    let db = fixture.db();
    let value = applied(db, nominal(db, "p", "Callable"), &[]);
    let leaf = flexible(db, value, value.or_null(db));
    let mut nested = leaf;
    for _ in 0..16 {
        nested = flexible(db, nested, value.or_null(db));
    }
    assert_eq!(unwrap_callable_type(db, nested), leaf);
}
