// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Subtyping in code that has the type variables of both types in scope.

use vlie_declaration_index::ClassViewKey;
use vlie_inference_context::is_subtype_in_scope;
use vlie_salsa::{Db, TypeId};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

use crate::support::{class_id, java, kotlin};

fn parameter<'db>(db: &'db dyn Db, owner: TypeId<'db>, index: u16) -> Type<'db> {
    Type::new(
        db,
        TypeKind::TypeParam { owner, index },
        Nullability::NotNull,
    )
}

fn applied<'db>(db: &'db dyn Db, base: TypeId<'db>, args: &[Type<'db>]) -> Type<'db> {
    let kind = TypeKind::Applied {
        base,
        args: args.iter().map(|&ty| TypeArg::Invariant(ty)).collect(),
        outer: None,
    };
    Type::new(db, kind, Nullability::NotNull)
}

/// JLS 4.10.2: a type variable is a subtype of itself and of its bound, and of
/// no other variable, because it stands for one unknown type.
#[test]
fn a_type_variable_is_a_subtype_of_itself_and_its_bound() {
    let source = "class Base {} class Sub extends Base {}
        class Pair<T extends Base, U extends Sub> {}";
    let (db, file) = java(source);
    let view = ClassViewKey::of_file(&*db, file.file_id(&*db));
    let pair = class_id(&*db, file, "Pair");
    let (t, u) = (parameter(&*db, pair, 0), parameter(&*db, pair, 1));
    let base = applied(&*db, class_id(&*db, file, "Base"), &[]);
    let sub = applied(&*db, class_id(&*db, file, "Sub"), &[]);
    for (name, lower, upper, expected) in [
        ("T <: T", t, t, true),
        ("T <: U", t, u, false),
        ("U <: T", u, t, false),
        ("T <: Base", t, base, true),
        ("U <: Base", u, base, true),
        ("T <: Sub", t, sub, false),
        ("Base <: T", base, t, false),
        ("Sub <: Base", sub, base, true),
        ("Base <: Sub", base, sub, false),
    ] {
        assert_eq!(
            is_subtype_in_scope(&*db, view, lower, upper),
            expected,
            "{name}"
        );
    }
}

/// A variable inside a type argument counts as in scope too.
#[test]
fn a_type_variable_in_an_argument_stands_for_one_type() {
    let (db, file) = kotlin("class Box<T>\nclass Pair<T, U>");
    let view = ClassViewKey::of_file(&*db, file.file_id(&*db));
    let (pair, boxed) = (class_id(&*db, file, "Pair"), class_id(&*db, file, "Box"));
    let of = |index| applied(&*db, boxed, &[parameter(&*db, pair, index)]);
    assert!(is_subtype_in_scope(&*db, view, of(0), of(0)));
    assert!(!is_subtype_in_scope(&*db, view, of(0), of(1)));
    assert!(!is_subtype_in_scope(&*db, view, of(1), of(0)));
}
