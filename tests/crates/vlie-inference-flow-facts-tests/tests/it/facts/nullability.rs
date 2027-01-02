// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which types are proven to exclude null.

use vlie_inference_flow_facts::excludes_null;
use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_type_hierarchy::kotlin_nullability::definitely_non_null;
use vlie_type_model::{
    CaptureSite, IntegerConstant, Nullability, PrimitiveType, Type, TypeArg, TypeKind,
};

use crate::declared_types::Declarations;

const NOT_NULL: Nullability = Nullability::NotNull;
const NULLABLE: Nullability = Nullability::Nullable;
const PLATFORM: Nullability = Nullability::Unknown;

const SOURCE: &str = "\
open class A
interface B
class Bounds<T : A?, U : B?, V : A, W, X : V, Y : T>
class Both<T> where T : A?, T : B
class Cycle<T : U, U : T>
class CycleBelowA<T : U, U> where U : T, U : A
class OtherCycleBelowA<T : U, U> where U : A, U : T
class Ordered<T : Comparable<T>>
";

fn check(types: &Declarations, cases: &[(&str, Type<'_>, bool)]) {
    for (label, ty, expected) in cases {
        assert_eq!(
            excludes_null(types.db(), types.view(), *ty),
            *expected,
            "{label}"
        );
    }
}

/// A class type named `package.name` that no source or library declares.
fn undeclared<'db>(types: &'db Declarations, package: &str, name: &str) -> TypeKind<'db> {
    TypeKind::Applied {
        base: TypeId::new(
            types.db(),
            DeclOrigin::Error,
            FqName::from_segments(package, &[name]),
        ),
        args: Box::default(),
        outer: None,
    }
}

fn captured<'db>(
    types: &'db Declarations,
    upper: Type<'db>,
    nullability: Nullability,
) -> Type<'db> {
    let kind = TypeKind::Captured {
        owner: types.class("Bounds"),
        index: 0,
        upper,
        lower: None,
        site: CaptureSite::Receiver,
        siblings: Box::default(),
    };
    Type::new(types.db(), kind, nullability)
}

#[test]
fn the_marker_of_a_class_type_decides() {
    let types = Declarations::kotlin(SOURCE);
    check(
        &types,
        &[
            ("A", types.ty("A"), true),
            ("A?", types.ty("A?"), false),
            ("A!", types.ty("A!"), false),
        ],
    );
}

#[test]
fn a_kind_without_bounds_follows_its_marker() {
    let types = Declarations::kotlin(SOURCE);
    let db = types.db();
    let int = Type::new_primitive(db, PrimitiveType::Int);
    let function = || TypeKind::Function {
        receiver: None,
        params: Box::default(),
        ret: types.ty("A?"),
        suspend: false,
    };
    check(
        &types,
        &[
            ("primitive", int, true),
            ("Unit", Type::new_unit(db), true),
            (
                "integer constant",
                Type::new(
                    db,
                    TypeKind::IntegerLiteral(IntegerConstant {
                        value: Some(1),
                        unsigned: false,
                    }),
                    NOT_NULL,
                ),
                true,
            ),
            ("Nothing", Type::new_never(db, NOT_NULL), true),
            ("Nothing?", Type::null_type(db), false),
            ("Java's null type", Type::java_null_type(db), false),
            (
                "array",
                Type::new(db, TypeKind::Array(types.ty("A?")), NOT_NULL),
                true,
            ),
            (
                "platform array",
                Type::new(db, TypeKind::Array(int), PLATFORM),
                false,
            ),
            ("() -> A?", Type::new(db, function(), NOT_NULL), true),
            ("(() -> A?)?", Type::new(db, function(), NULLABLE), false),
        ],
    );
}

#[test]
fn a_type_variable_excludes_null_when_one_of_its_bounds_does() {
    let types = Declarations::kotlin(SOURCE);
    let bounds = |index| types.variable("Bounds", index);
    let with = |index, nullability| {
        Type::new(
            types.db(),
            bounds(index).kind(types.db()).clone(),
            nullability,
        )
    };
    check(
        &types,
        &[
            ("T : A?", bounds(0), false),
            ("U : B?", bounds(1), false),
            ("V : A", bounds(2), true),
            ("V?", with(2, NULLABLE), false),
            ("V!", with(2, PLATFORM), false),
            ("W", bounds(3), false),
            ("X : V", bounds(4), true),
            ("Y : T", bounds(5), false),
            ("T : A?, T : B", types.variable("Both", 0), true),
            ("T : Comparable<T>", types.variable("Ordered", 0), true),
        ],
    );
}

#[test]
fn a_type_variable_proves_nothing_by_unknown_or_cyclic_bounds() {
    let types = Declarations::kotlin(SOURCE);
    check(
        &types,
        &[
            ("no such parameter", types.variable("Bounds", 99), false),
            ("no such class", types.variable("Missing", 0), false),
            ("T : U", types.variable("Cycle", 0), false),
            ("U : T", types.variable("Cycle", 1), false),
            (
                "T : U, U : T, U : A",
                types.variable("CycleBelowA", 0),
                true,
            ),
            (
                "T : U, U : A, U : T",
                types.variable("OtherCycleBelowA", 0),
                true,
            ),
        ],
    );
}

#[test]
fn an_intersection_excludes_null_when_one_part_does() {
    let types = Declarations::kotlin(SOURCE);
    let (a, nullable_a, nullable_b) = (types.ty("A"), types.ty("A?"), types.ty("B?"));
    let (t, u) = (types.variable("Bounds", 0), types.variable("Bounds", 1));
    let meet = |parts: [_; 2]| types.intersection(&parts, NOT_NULL);
    check(
        &types,
        &[
            ("A? & B?", meet([nullable_a, nullable_b]), false),
            ("T & U", meet([t, u]), false),
            ("T & A", meet([t, a]), true),
            ("A & T", meet([a, t]), true),
            ("T & A?", meet([t, nullable_a]), false),
            (
                "T & Any",
                definitely_non_null(types.db(), types.view(), t),
                true,
            ),
            ("(A & B)?", types.intersection(&[a, t], NULLABLE), false),
            (
                "a platform intersection of non-null parts",
                types.intersection(&[a, t], PLATFORM),
                true,
            ),
            (
                "nested parts",
                types.intersection(&[types.intersection(&[t, u], NOT_NULL), a], NOT_NULL),
                true,
            ),
        ],
    );
}

#[test]
fn a_flexible_type_excludes_null_when_its_upper_bound_does() {
    let types = Declarations::kotlin(SOURCE);
    let a = types.ty("A");
    let flexible = |upper, nullability| {
        Type::new(
            types.db(),
            TypeKind::Flexible { lower: a, upper },
            nullability,
        )
    };
    check(
        &types,
        &[
            ("A..A?", flexible(types.ty("A?"), NOT_NULL), false),
            ("A..A", flexible(a, NOT_NULL), true),
            ("A..A of a platform", flexible(a, PLATFORM), true),
            ("(A..A)?", flexible(a, NULLABLE), false),
            (
                "A..T",
                flexible(types.variable("Bounds", 0), NOT_NULL),
                false,
            ),
        ],
    );
}

#[test]
fn a_capture_excludes_null_when_its_upper_bound_does() {
    let types = Declarations::kotlin(SOURCE);
    let (a, nullable_a) = (types.ty("A"), types.ty("A?"));
    let (t, u) = (types.variable("Bounds", 0), types.variable("Bounds", 1));
    check(
        &types,
        &[
            ("below A", captured(&types, a, NOT_NULL), true),
            ("below A?", captured(&types, nullable_a, NOT_NULL), false),
            ("below A, platform", captured(&types, a, PLATFORM), false),
            ("below A, nullable", captured(&types, a, NULLABLE), false),
            (
                "below T & U",
                captured(&types, types.intersection(&[t, u], NOT_NULL), NOT_NULL),
                false,
            ),
        ],
    );
}

#[test]
fn an_unresolved_or_unsolved_type_proves_nothing() {
    let types = Declarations::kotlin(SOURCE);
    let db = types.db();
    let error = Type::new_error(db);
    let (a, unsolved) = (types.ty("A"), types.unsolved());
    let missing = Type::new(db, undeclared(&types, "lib", "Missing"), NOT_NULL);
    check(
        &types,
        &[
            ("error", error, false),
            ("unsolved", unsolved, false),
            ("no such class", missing, false),
            (
                "array of an error",
                Type::new(db, TypeKind::Array(error), NOT_NULL),
                false,
            ),
            (
                "error and A",
                types.intersection(&[error, a], NOT_NULL),
                true,
            ),
            (
                "unsolved and A",
                types.intersection(&[unsolved, a], NOT_NULL),
                true,
            ),
        ],
    );
}

/// The language defines what `String` and `Any` are, so they are known in a
/// compilation without the standard library too.
#[test]
fn a_modeled_kotlin_class_needs_no_library() {
    let types = Declarations::kotlin(SOURCE);
    let db = types.db();
    let error = Type::new_error(db);
    let list = |nullability| {
        let TypeKind::Applied { base, .. } = undeclared(&types, "kotlin.collections", "List")
        else {
            unreachable!("a class type");
        };
        let kind = TypeKind::Applied {
            base,
            args: Box::new([TypeArg::Invariant(error)]),
            outer: None,
        };
        Type::new(db, kind, nullability)
    };
    let string = || undeclared(&types, "kotlin", "String");
    check(
        &types,
        &[
            ("String", Type::new(db, string(), NOT_NULL), true),
            ("String?", Type::new(db, string(), NULLABLE), false),
            ("String!", Type::new(db, string(), PLATFORM), false),
            (
                "Any",
                Type::new(db, undeclared(&types, "kotlin", "Any"), NOT_NULL),
                true,
            ),
            ("List<error>", list(NOT_NULL), true),
            ("List<error>?", list(NULLABLE), false),
        ],
    );
}

#[test]
fn a_proof_that_needs_too_many_types_claims_nothing() {
    let types = Declarations::kotlin(SOURCE);
    let nullable = |count: usize| -> Vec<_> {
        (0..count)
            .map(|index| types.ty(&format!("N{index}?")))
            .collect()
    };
    let a = types.ty("A");
    // The intersection is the first type of the proof, and its parts are
    // taken from the last to the first.
    for (count, expected) in [(0, true), (254, true), (255, false), (400, false)] {
        let mut parts = vec![a];
        parts.extend(nullable(count));
        assert_eq!(
            excludes_null(
                types.db(),
                types.view(),
                types.intersection(&parts, NOT_NULL)
            ),
            expected,
            "{count} nullable parts before the one that proves it"
        );
    }
}
