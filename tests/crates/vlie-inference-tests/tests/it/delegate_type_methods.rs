// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_declaration_index::{ClassViewKey, resolve_type_id_in_view};
use vlie_test_mocks::TestDb;
use vlie_type_model::Nullability;

use vlie_type_model::{Type, TypeArg, TypeKind};
use vlie_type_overrides::delegates::delegated_type_methods;

#[test]
fn methods_of_erases_raw_delegate_and_substitutes_parameterized_and_wildcard_args() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public class String {}");
    let (_, file) = db.add_java(
        "public class Box<T> {\n\
             public void put(T item) {}\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);
    let box_id = resolve_type_id_in_view(db, view, "", "Box").expect("Box");
    let string_ty = Type::new(
        db,
        TypeKind::Applied {
            base: resolve_type_id_in_view(db, view, "java.lang", "String").expect("String"),
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let mk_box = |args: Box<[_]>| {
        Type::new(
            db,
            TypeKind::Applied {
                base: box_id,
                args,
                outer: None,
            },
            Nullability::NotNull,
        )
    };
    let put_erasure = |ty| {
        delegated_type_methods(db, file, ty)
            .into_iter()
            .find(|m| m.name.as_str() == "put")
            .expect("put method")
            .erasures
    };

    assert_eq!(
        put_erasure(mk_box(Box::new([TypeArg::Invariant(string_ty)]))).as_ref(),
        &["java.lang.String".to_owned()]
    );
    assert_eq!(
        put_erasure(mk_box(Box::new([]))).as_ref(),
        &["java.lang.Object".to_owned()],
        "raw delegate must erase supertype type arguments"
    );
    assert_eq!(
        put_erasure(mk_box(Box::new([TypeArg::Star]))).as_ref(),
        &["java.lang.Object".to_owned()]
    );
    assert_eq!(
        put_erasure(mk_box(Box::new([TypeArg::Covariant(string_ty)]))).as_ref(),
        &["java.lang.String".to_owned()]
    );
}
