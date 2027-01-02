// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Walks over the parts of a type.

use std::cell::RefCell;

use vlie_salsa::{TestDb, WellKnownType};
use vlie_type_model::{
    CaptureSite, IntegerConstant, Nullability, PrimitiveType, Type, TypeArg, TypeKind,
    WarningEnhancementOrigin,
};

use super::{applied, captured, class, class_id, holders, infer_var, not_null, param};

const ORIGIN: WarningEnhancementOrigin = WarningEnhancementOrigin::JavaAnnotation;

/// A type made twice is one interned value, so comparing two types compares
/// two ids.
#[test]
fn a_type_made_twice_is_one_interned_value() {
    use salsa::plumbing::AsId as _;
    let db = TestDb::default();
    let db = db.db();
    let other = class(db, "Other", []);
    let of = |name| holders(db, class(db, name, []), other);
    for (((place, a), (_, b)), (_, c)) in of("S").into_iter().zip(of("S")).zip(of("R")) {
        assert_eq!(a.as_id(), b.as_id(), "{place}");
        assert_ne!(a.as_id(), c.as_id(), "{place}");
    }
}

#[test]
fn a_type_parameter_is_found_and_replaced_in_every_part() {
    let db = TestDb::default();
    let db = db.db();
    let owner = class_id(db, "p", "Owner");
    let string = class(db, "S", []);
    let replaced = holders(db, string, class(db, "Other", []));
    for ((place, holder), (_, expected)) in holders(db, param(db, 1), class(db, "Other", []))
        .into_iter()
        .zip(replaced)
    {
        assert!(holder.mentions_type_param(db, owner, 1), "{place}");
        assert!(!holder.mentions_type_param(db, owner, 0), "{place}");
        assert!(holder.mentions_type_param_of(db, owner), "{place}");
        let other = class_id(db, "p", "Other");
        assert!(!holder.mentions_type_param_of(db, other), "{place}");
        let result = holder.replace_type_params(db, |_, _, _| Some(string));
        assert_eq!(result, expected, "{place}");
        let kept = holder.replace_type_params(db, |_, _, _| None);
        assert_eq!(kept, holder, "{place}");
    }
}

#[test]
fn a_replacement_sees_the_occurrence_and_is_not_searched() {
    let db = TestDb::default();
    let db = db.db();
    let owner = class_id(db, "p", "Owner");
    let nullable = param(db, 0).or_null(db);
    let pair = class(
        db,
        "Pair",
        [
            TypeArg::Invariant(nullable),
            TypeArg::Covariant(param(db, 1)),
        ],
    );
    let seen = RefCell::new(Vec::new());
    // `A` becomes `List<B>`, whose `B` must not be replaced in turn.
    let list = class(db, "List", [TypeArg::Invariant(param(db, 1))]);
    let result = pair.replace_type_params(db, |occurrence, of, index| {
        seen.borrow_mut().push((occurrence, of, index));
        Some(if index == 0 { list } else { class(db, "S", []) })
    });
    let expected = [
        TypeArg::Invariant(list),
        TypeArg::Covariant(class(db, "S", [])),
    ];
    assert_eq!(result, class(db, "Pair", expected));
    let mut seen = seen.into_inner();
    seen.sort_by_key(|(_, _, index)| *index);
    assert_eq!(seen, [(nullable, owner, 0), (param(db, 1), owner, 1)]);
}

#[test]
fn a_replaced_part_keeps_the_nullability_and_warning_around_it() {
    let db = TestDb::default();
    let db = db.db();
    let string = class(db, "S", []);
    let list = |part, nullability| {
        class(db, "List", [TypeArg::Invariant(part)]).with_top_nullability(db, nullability)
    };
    let warned = |part| {
        list(part, Nullability::Unknown).with_warning_enhancement(
            db,
            list(part, Nullability::Nullable),
            ORIGIN,
        )
    };
    let result = warned(param(db, 0)).replace_type_params(db, |_, _, _| Some(string));
    assert_eq!(result, warned(string));

    // The occurrence's own enhancement moves to what takes its place.
    let occurrence = param(db, 0)
        .with_top_nullability(db, Nullability::Unknown)
        .with_warning_enhancement(db, param(db, 0), ORIGIN);
    let nullable = string.or_null(db);
    let result = occurrence.replace_type_params(db, |ty, _, _| {
        Some(if ty == param(db, 0) { string } else { nullable })
    });
    assert_eq!(
        result,
        nullable.with_warning_enhancement(db, string, ORIGIN)
    );
}

/// A parameter that only the enhanced type names is a part of the type too.
#[test]
fn a_type_parameter_is_found_and_replaced_in_a_warning_enhancement() {
    let db = TestDb::default();
    let db = db.db();
    let owner = class_id(db, "p", "Owner");
    let string = class(db, "S", []);
    for leaf in [string, infer_var(db), Type::null_type(db)] {
        let warned = leaf.with_warning_enhancement(db, param(db, 0), ORIGIN);
        assert!(warned.mentions_type_param(db, owner, 0), "{leaf:?}");
        let list = class(db, "List", []);
        assert_eq!(
            warned.replace_type_params(db, |_, _, _| Some(list)),
            leaf.with_warning_enhancement(db, list, ORIGIN),
            "{leaf:?}"
        );
    }
}

#[test]
fn a_type_without_parameters_is_returned_unasked() {
    let db = TestDb::default();
    let db = db.db();
    let constant = IntegerConstant {
        value: None,
        unsigned: true,
    };
    for ty in [
        class(db, "List", [TypeArg::Star]),
        Type::new_error(db),
        Type::new_unit(db),
        Type::null_type(db),
        Type::new_primitive(db, PrimitiveType::Int),
        not_null(db, TypeKind::IntegerLiteral(constant)),
        infer_var(db),
    ] {
        let result = ty.replace_type_params(db, |_, _, _| panic!("no parameter in {ty:?}"));
        assert_eq!(result, ty);
        assert!(!ty.mentions_type_param_where(db, &|_, _| panic!("none in {ty:?}")));
    }
}

/// JLS 4.7.
#[test]
fn reifiable_types_keep_nothing_that_erasure_loses() {
    let db = TestDb::default();
    let db = db.db();
    let object = applied(db, class_id(db, "java.lang", "Object"), [], None);
    let string = class(db, "S", []);
    let list = |arg| class(db, "List", [arg]);
    let inner = |outer| applied(db, class_id(db, "p", "Inner"), [], Some(outer));
    let array = |element| not_null(db, TypeKind::Array(element));
    for ty in [
        Type::new_primitive(db, PrimitiveType::Long),
        string,
        string.or_null(db),
        list(TypeArg::Star),
        list(TypeArg::Covariant(object)),
        class(db, "Map", [TypeArg::Star, TypeArg::Star]),
        inner(string),
        inner(list(TypeArg::Star)),
        array(array(string)),
        array(Type::new_primitive(db, PrimitiveType::Int)),
        Type::new_error(db),
        Type::new_unit(db),
        Type::null_type(db),
    ] {
        assert!(ty.is_reifiable(db), "{:?}", ty.kind(db));
    }
    let constant = IntegerConstant {
        value: Some(1),
        unsigned: false,
    };
    for ty in [
        list(TypeArg::Invariant(string)),
        list(TypeArg::Invariant(object)),
        list(TypeArg::Covariant(string)),
        list(TypeArg::Contravariant(object)),
        class(db, "Map", [TypeArg::Star, TypeArg::Invariant(string)]),
        inner(list(TypeArg::Invariant(string))),
        array(list(TypeArg::Invariant(string))),
        array(param(db, 0)),
        param(db, 0),
        infer_var(db),
        captured(db, CaptureSite::Receiver, string, None),
        not_null(db, TypeKind::Intersection(Box::new([string, object]))),
        not_null(
            db,
            TypeKind::Flexible {
                lower: string,
                upper: object,
            },
        ),
        not_null(
            db,
            TypeKind::Function {
                receiver: None,
                params: Box::default(),
                ret: string,
                suspend: false,
            },
        ),
        not_null(db, TypeKind::IntegerLiteral(constant)),
    ] {
        assert!(!ty.is_reifiable(db), "{:?}", ty.kind(db));
    }
}

/// `?` and `? extends Object` are one wildcard (JLS 4.5.1). Kotlin's
/// `out Any` isn't it.
#[test]
fn an_unbounded_wildcard_has_no_bound_or_object() {
    let db = TestDb::default();
    let db = db.db();
    let object = applied(db, class_id(db, "java.lang", "Object"), [], None);
    assert!(object.is_bare(db, WellKnownType::JavaLangObject));
    let any = applied(db, class_id(db, "kotlin", "Any"), [], None);
    for (arg, inner, unbounded) in [
        (TypeArg::Star, None, true),
        (TypeArg::Covariant(object), Some(object), true),
        (
            TypeArg::Covariant(object.or_null(db)),
            Some(object.or_null(db)),
            true,
        ),
        (TypeArg::Covariant(any), Some(any), false),
        (TypeArg::Invariant(object), Some(object), false),
        (TypeArg::Contravariant(object), Some(object), false),
    ] {
        assert_eq!(arg.inner(), inner, "{arg:?}");
        assert_eq!(arg.is_unbounded_wildcard(db), unbounded, "{arg:?}");
    }
}
