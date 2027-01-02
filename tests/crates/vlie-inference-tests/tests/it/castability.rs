// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_declaration_index::ClassViewKey;
use vlie_salsa::{Db, DeclOrigin, FqName, TypeId};
use vlie_test_mocks::TestDb;
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};
use vlie_type_relations::castability::{Castability, castability, is_unconditional_pattern_match};

fn applied<'db>(db: &'db dyn Db, base: TypeId<'db>, args: &[TypeArg<'db>]) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::from(args),
            outer: None,
        },
        Nullability::NotNull,
    )
}

#[test]
fn array_class_castability_follows_jls_5_5() {
    let mut db = TestDb::new();
    let (_, java_file) = db.add_java(
        "package java.lang; public class Object {} public interface Cloneable {} \
             public class String {}",
    );
    db.add_java("package java.io; public interface Serializable {}");
    db.add_java("package java.util; public interface List<E> {}");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, java_file);
    let lookup = |pkg: &str, name: &str| {
        vlie_declaration_index::workspace_type_index(db)
            .lookup(pkg, name)
            .first()
            .copied()
            .expect("declared in fixture")
    };
    let object = applied(db, lookup("java.lang", "Object"), &[]);
    let cloneable = applied(db, lookup("java.lang", "Cloneable"), &[]);
    let serializable = applied(db, lookup("java.io", "Serializable"), &[]);
    let string = applied(db, lookup("java.lang", "String"), &[]);
    let string_array = Type::new(db, TypeKind::Array(string), Nullability::NotNull);
    let list_of_string = applied(
        db,
        lookup("java.util", "List"),
        &[TypeArg::Invariant(string)],
    );
    let non_reifiable_array = Type::new(db, TypeKind::Array(list_of_string), Nullability::NotNull);

    for sup in [object, cloneable, serializable] {
        assert_eq!(
            castability(db, view, string_array, sup),
            Castability::Checked
        );
        assert_eq!(
            castability(db, view, sup, string_array),
            Castability::Checked
        );
        assert_eq!(
            castability(db, view, sup, non_reifiable_array),
            Castability::Unchecked
        );
    }
    assert_eq!(
        castability(db, view, string_array, string),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, string, string_array),
        Castability::Never
    );
}

#[test]
fn unconditional_pattern_match_handles_primitives_errors_and_arrays() {
    let mut db = TestDb::new();
    let (_, java_file) =
        db.add_java("package java.lang; public class Object {} public class String {}");
    db.add_java("class Animal {} class Dog extends Animal {}");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, java_file);
    let lookup = |pkg: &str, name: &str| {
        vlie_declaration_index::workspace_type_index(db)
            .lookup(pkg, name)
            .first()
            .copied()
            .expect("declared in fixture")
    };
    let int_ty = Type::new_primitive(db, PrimitiveType::Int);
    let long_ty = Type::new_primitive(db, PrimitiveType::Long);
    let float_ty = Type::new_primitive(db, PrimitiveType::Float);
    let object = applied(db, lookup("java.lang", "Object"), &[]);
    let string = applied(db, lookup("java.lang", "String"), &[]);
    let animal = applied(db, lookup("", "Animal"), &[]);
    let dog = applied(db, lookup("", "Dog"), &[]);
    let string_array = Type::new(db, TypeKind::Array(string), Nullability::NotNull);
    let error_applied = applied(
        db,
        TypeId::new(
            db,
            DeclOrigin::Error,
            FqName::from_segments("", &["Missing"]),
        ),
        &[],
    );

    assert_eq!(
        is_unconditional_pattern_match(db, view, int_ty, long_ty),
        Some(true)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, int_ty, float_ty),
        Some(false)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, string, int_ty),
        Some(false)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, dog, animal),
        Some(true)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, animal, dog),
        Some(false)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, string_array, object),
        Some(true)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, error_applied, animal),
        None
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, animal, error_applied),
        None
    );
}
