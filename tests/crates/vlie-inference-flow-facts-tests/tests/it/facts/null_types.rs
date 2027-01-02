// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which types have null as their only value.

use vlie_inference_flow_facts::is_null_only_type;
use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_type_model::{Nullability, Type, TypeKind};

use crate::declared_types::Declarations;

const NOT_NULL: Nullability = Nullability::NotNull;
const NULLABLE: Nullability = Nullability::Nullable;

/// The class `kotlin.Nothing`, as a declaration names it.
fn nothing_class(types: &Declarations, nullability: Nullability) -> Type<'_> {
    let kind = TypeKind::Applied {
        base: TypeId::new(
            types.db(),
            DeclOrigin::Error,
            FqName::from_segments("kotlin", &["Nothing"]),
        ),
        args: Box::default(),
        outer: None,
    };
    Type::new(types.db(), kind, nullability)
}

/// Each type of the chain holds the one before it twice, so the last one has
/// more paths to its parts than a walk over the paths could end.
#[test]
fn a_part_that_many_types_share_is_read_once() {
    let types = Declarations::kotlin("class A\nclass B");
    let db = types.db();
    for (innermost, expected) in [(Type::null_type(db), true), (types.ty("A?"), false)] {
        let mut ty = innermost;
        for _ in 0..80 {
            let again = types.intersection(&[types.ty("B?"), ty], NULLABLE);
            ty = types.intersection(&[ty, again], NULLABLE);
        }
        assert_eq!(is_null_only_type(db, ty), expected, "{innermost:?}");
    }
}

#[test]
fn nullable_nothing_and_what_meets_it_have_only_null() {
    let types = Declarations::kotlin("class A\nclass B");
    let db = types.db();
    let null = Type::null_type(db);
    let (a, b) = (types.ty("A?"), types.ty("B?"));
    let nullable = |parts: [_; 2]| types.intersection(&parts, NULLABLE);
    for (label, ty, expected) in [
        ("the type of null", null, true),
        ("kotlin.Nothing?", nothing_class(&types, NULLABLE), true),
        ("A? & Nothing?", nullable([a, null]), true),
        ("Nothing? & A?", nullable([null, a]), true),
        (
            "B? & (A? & Nothing?)",
            nullable([b, nullable([a, null])]),
            true,
        ),
        (
            "A? & B? & (A? & B?)",
            types.intersection(&[a, b, nullable([a, b])], NULLABLE),
            false,
        ),
        ("Nothing", Type::new_never(db, NOT_NULL), false),
        ("kotlin.Nothing", nothing_class(&types, NOT_NULL), false),
        ("Java's null type", Type::java_null_type(db), false),
        ("A?", a, false),
        ("A", types.ty("A"), false),
        ("A? & B?", nullable([a, b]), false),
        ("error", Type::new_error(db), false),
        // A place of a non-null type that compared equal to null is on a
        // path that no value takes.
        (
            "A & Nothing?",
            types.intersection(&[types.ty("A"), null], NOT_NULL),
            false,
        ),
    ] {
        assert_eq!(is_null_only_type(db, ty), expected, "{label}");
    }
}
