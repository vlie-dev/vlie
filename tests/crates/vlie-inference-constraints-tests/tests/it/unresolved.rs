// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whether a type names something that did not resolve.

use vlie_inference_constraints::contains_unresolved_type;
use vlie_salsa::{Db, DeclOrigin, FqName, TestDb, TypeId};
use vlie_type_model::{
    CaptureBounds, CaptureSite, InferVarFlavour, InferVarId, IntegerConstant, Nullability,
    PrimitiveType, Type, TypeArg, TypeKind,
};

fn built<'db>(db: &'db dyn Db, kind: TypeKind<'db>) -> Type<'db> {
    Type::new(db, kind, Nullability::NotNull)
}

fn applied<'db>(
    db: &'db dyn Db,
    base: TypeId<'db>,
    args: Vec<TypeArg<'db>>,
    outer: Option<Type<'db>>,
) -> Type<'db> {
    built(
        db,
        TypeKind::Applied {
            base,
            args: args.into_boxed_slice(),
            outer,
        },
    )
}

/// The class `package.path` that no declaration was found for.
fn undeclared<'db>(db: &'db dyn Db, package: &str, path: &[&str]) -> Type<'db> {
    let base = TypeId::new(db, DeclOrigin::Error, FqName::from_segments(package, path));
    applied(db, base, Vec::new(), None)
}

/// A workspace that declares `Known` and `Box<T>`.
fn declared() -> TestDb {
    let mut db = TestDb::new();
    db.add_java("class Known {} class Box<T> { class Inner {} }");
    db.seal_workspace();
    db
}

fn known<'db>(db: &'db dyn Db, name: &str) -> TypeId<'db> {
    vlie_declaration_index::workspace_type_index(db).lookup("", name)[0]
}

/// Every way a type holds another one, each built around `part`.
fn holders<'db>(db: &'db dyn Db, part: Type<'db>) -> Vec<(&'static str, Type<'db>)> {
    let fine = applied(db, known(db, "Known"), Vec::new(), None);
    let boxed = known(db, "Box");
    let arg = |arg| applied(db, boxed, vec![TypeArg::Invariant(fine), arg], None);
    let function = |receiver, params: [Type<'db>; 2], ret| {
        built(
            db,
            TypeKind::Function {
                receiver,
                params: Box::new(params),
                ret,
                suspend: false,
            },
        )
    };
    let capture = |upper, lower| {
        let group = [CaptureBounds {
            index: 0,
            upper,
            lower,
        }];
        Type::capture_group(
            db,
            boxed,
            CaptureSite::Receiver,
            &group,
            Nullability::NotNull,
        )[0]
    };
    // Two captures whose bounds name each other store each other's bounds.
    let placeholder = |index| Type::capture_self_placeholder(db, boxed, index);
    let siblings = [(0, 1, fine), (1, 0, part)].map(|(index, sibling, held)| CaptureBounds {
        index,
        upper: function(None, [placeholder(sibling), held], fine),
        lower: None,
    });
    vec![
        ("invariant argument", arg(TypeArg::Invariant(part))),
        ("covariant argument", arg(TypeArg::Covariant(part))),
        ("contravariant argument", arg(TypeArg::Contravariant(part))),
        ("outer type", applied(db, boxed, Vec::new(), Some(part))),
        ("array element", built(db, TypeKind::Array(part))),
        (
            "function receiver",
            function(Some(part), [fine, fine], fine),
        ),
        (
            "function parameter",
            function(Some(fine), [fine, part], fine),
        ),
        ("function result", function(None, [fine, fine], part)),
        (
            "intersection part",
            built(db, TypeKind::Intersection(Box::new([fine, part]))),
        ),
        (
            "flexible lower bound",
            built(
                db,
                TypeKind::Flexible {
                    lower: part,
                    upper: fine,
                },
            ),
        ),
        (
            "flexible upper bound",
            built(
                db,
                TypeKind::Flexible {
                    lower: fine,
                    upper: part,
                },
            ),
        ),
        ("capture's upper bound", capture(part, None)),
        ("capture's lower bound", capture(fine, Some(part))),
        (
            "capture's sibling bound",
            Type::capture_group(
                db,
                boxed,
                CaptureSite::Receiver,
                &siblings,
                Nullability::NotNull,
            )[0],
        ),
    ]
}

#[test]
fn a_class_without_a_declaration_is_found_wherever_a_type_holds_it() {
    let db = declared();
    let db = db.db();
    let missing = undeclared(db, "p", &["Missing"]);
    for part in [missing, Type::new_error(db)] {
        assert!(contains_unresolved_type(db, part));
        for (place, holder) in holders(db, part) {
            assert!(contains_unresolved_type(db, holder), "{place}");
            assert!(
                contains_unresolved_type(db, built(db, TypeKind::Array(holder))),
                "{place}, one level down"
            );
        }
    }
}

#[test]
fn a_type_made_of_declared_classes_is_resolved() {
    let db = declared();
    let db = db.db();
    let fine = applied(db, known(db, "Known"), Vec::new(), None);
    for (place, holder) in holders(db, fine) {
        assert!(!contains_unresolved_type(db, holder), "{place}");
    }
    let star = applied(db, known(db, "Box"), vec![TypeArg::Star], None);
    assert!(!contains_unresolved_type(db, star));
}

#[test]
fn a_builtin_without_a_class_file_is_resolved_and_what_it_holds_still_counts() {
    let db = declared();
    let db = db.db();
    let missing = undeclared(db, "p", &["Missing"]);
    for (package, name, flagged) in [
        ("kotlin", "Any", true),
        ("kotlin", "Nothing", true),
        ("kotlin", "Array", true),
        ("java.lang", "Object", true),
        ("kotlin", "Int", false),
    ] {
        let base = TypeId::new(
            db,
            DeclOrigin::Error,
            FqName::from_segments(package, &[name]),
        );
        let bare = applied(db, base, Vec::new(), None);
        // The type model flags all of these but the value classes, so the walk
        // is what tells a builtin from a missing class.
        assert_eq!(bare.has_error(db), flagged, "{package}.{name}");
        assert!(!contains_unresolved_type(db, bare), "{package}.{name}");
        let holding = applied(db, base, vec![TypeArg::Invariant(missing)], None);
        assert!(contains_unresolved_type(db, holding), "{package}.{name}");
    }
}

#[test]
fn a_class_that_only_looks_like_a_builtin_is_unresolved() {
    let db = declared();
    let db = db.db();
    for (package, path) in [
        ("kotlin", &["NoSuchBuiltin"][..]),
        ("kotlin", &["Int", "Missing"]),
        ("kotlin.other", &["Int"]),
        ("java.lang", &["String"]),
    ] {
        assert!(
            contains_unresolved_type(db, undeclared(db, package, path)),
            "{package}.{path:?}"
        );
    }
}

#[test]
fn a_type_that_names_no_class_is_resolved() {
    let db = declared();
    let db = db.db();
    let constant = IntegerConstant {
        value: Some(1),
        unsigned: false,
    };
    for t in [
        Type::new_unit(db),
        Type::null_type(db),
        Type::new_primitive(db, PrimitiveType::Int),
        built(db, TypeKind::IntegerLiteral(constant)),
        built(
            db,
            TypeKind::TypeParam {
                owner: known(db, "Box"),
                index: 0,
            },
        ),
        built(
            db,
            TypeKind::InferVar {
                id: InferVarId::new(0),
                flavour: InferVarFlavour::Invocation,
            },
        ),
    ] {
        assert!(!contains_unresolved_type(db, t), "{:?}", t.kind(db));
    }
}

/// `((Int, Int) -> Int, (Int, Int) -> Int) -> ..` forty levels deep names its
/// leaf 3^40 times, so the walk ends only by visiting a shared part once.
#[test]
fn a_type_that_shares_its_parts_is_walked_once_for_each_of_them() {
    let db = declared();
    let db = db.db();
    let int = undeclared(db, "kotlin", &["Int"]);
    let missing = undeclared(db, "p", &["Missing"]);
    for (leaf, unresolved) in [(int, false), (missing, true)] {
        let deep = (0..40).fold(leaf, |t, _| {
            built(
                db,
                TypeKind::Function {
                    receiver: None,
                    params: Box::new([t, t]),
                    ret: t,
                    suspend: false,
                },
            )
        });
        assert_eq!(contains_unresolved_type(db, deep), unresolved);
    }
}

#[test]
fn a_cancelled_revision_unwinds_the_walk() {
    let db = declared();
    let db = db.db();
    let missing = undeclared(db, "p", &["Missing"]);
    salsa::Database::cancellation_token(db).cancel();
    let walked = salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
        contains_unresolved_type(db, missing)
    }));
    assert!(matches!(walked, Err(salsa::Cancelled::Local)), "{walked:?}");
}
