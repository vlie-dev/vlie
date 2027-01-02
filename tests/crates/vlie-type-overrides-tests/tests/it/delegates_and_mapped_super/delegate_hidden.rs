// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `delegates::delegates`, `delegates::delegated_methods`, and `Delegate::hidden`.

use super::*;

#[test]
fn delegates_and_delegated_methods_return_empty_without_plugins_and_for_non_java_owners() {
    let obj_cls = ClassFileBuilder::build(&ClassSpec::new("java/lang/Object").major(52).no_super());
    let bin_cls = ClassFileBuilder::build(&ClassSpec::new("lib/Compiled").major(52));

    let mut tdb = TestDb::new();
    let (_, java_file) = tdb.add_java("package app; public class PlainJava { int x; }");
    let (_, kt_file) = tdb.add_kotlin("package app\nclass PlainKotlin");
    install_classes(
        &mut tdb,
        &[("java/lang/Object", obj_cls), ("lib/Compiled", bin_cls)],
    );
    tdb.seal_workspace();

    let db = tdb.db();
    let java_view = ClassViewKey::of_file(db, java_file);
    let kt_view = ClassViewKey::of_file(db, kt_file);

    for (file, owner) in [
        (java_file, class_id(db, java_view, "app", "PlainJava")),
        (kt_file, class_id(db, kt_view, "app", "PlainKotlin")),
        (java_file, class_id(db, java_view, "lib", "Compiled")),
        (
            java_file,
            TypeId::new(db, DeclOrigin::Error, FqName::from_segments("", &["None"])),
        ),
        (
            java_file,
            TypeId::new(
                db,
                DeclOrigin::Source(FileId::new(9999)),
                FqName::from_segments("app", &["MissingFile"]),
            ),
        ),
    ] {
        assert!(delegates(db, file, owner).is_empty());
        assert!(delegated_methods(db, file, owner).is_empty());
    }
}

#[test]
fn delegate_hidden_returns_empty_for_non_applied_or_incomplete_delegate_type() {
    let (tdb, file) =
        java_workspace("public class Broken extends Unresolved { public void f() {} }");
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);
    let broken = class_id(db, view, "", "Broken");

    for ty in [
        Type::new_error(db),
        Type::new_primitive(db, PrimitiveType::Int),
        Type::new(
            db,
            TypeKind::Array(Type::new_primitive(db, PrimitiveType::Int)),
            Nullability::NotNull,
        ),
        bare(db, broken),
    ] {
        let delegate = Delegate {
            ty,
            methods: Vec::new(),
        };
        assert!(delegate.hidden(db, file, "f").is_empty());
    }
}

#[test]
fn delegate_hidden_partitions_kept_excluded_static_private_and_overridden_methods() {
    let (tdb, file) = java_workspace(
        "public class Base {\n\
             public void act(String s) {}\n\
             public void act(int x) {}\n\
         }\n\
         public class Sub extends Base {\n\
             public void act(String s) {}\n\
             public static void act(boolean b) {}\n\
             private void act(long n) {}\n\
         }\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);
    let base = class_id(db, view, "", "Base");
    let sub = class_id(db, view, "", "Sub");
    let sub_ty = bare(db, sub);

    let all_kept = delegated_type_methods(db, file, sub_ty);
    assert_eq!(all_kept.len(), 2);

    // Keeping all delegated methods still hides Base's overridden act(String), Sub's static act(boolean),
    // and Sub's private act(long).
    let full_delegate = Delegate {
        ty: sub_ty,
        methods: all_kept.clone(),
    };
    let hidden_full = full_delegate.hidden(db, file, "act");
    assert_eq!(hidden_full.len(), 3);
    for kept in &all_kept {
        assert!(!hidden_full.contains(&(kept.owner, kept.index)));
    }
    assert!(hidden_full.iter().any(|&(owner, _)| owner == base));

    // Dropping one overload adds that exact (owner, index) to hidden.
    let dropped = all_kept
        .iter()
        .find(|m| m.erasures.as_ref() == ["Int"])
        .expect("act(int)")
        .clone();
    let partial_delegate = Delegate {
        ty: sub_ty,
        methods: all_kept
            .iter()
            .filter(|m| (m.owner, m.index) != (dropped.owner, dropped.index))
            .cloned()
            .collect(),
    };
    let hidden_partial = partial_delegate.hidden(db, file, "act");
    assert_eq!(hidden_partial.len(), 4);
    assert!(hidden_partial.contains(&(dropped.owner, dropped.index)));

    // Empty `methods` marks every `act` declaration in the closure as hidden.
    let empty_delegate = Delegate {
        ty: sub_ty,
        methods: Vec::new(),
    };
    let hidden_all: FxHashSet<_> = empty_delegate.hidden(db, file, "act");
    assert_eq!(hidden_all.len(), 5);
    for m in &all_kept {
        assert!(hidden_all.contains(&(m.owner, m.index)));
    }

    assert!(full_delegate.hidden(db, file, "nonexistent").is_empty());
}

#[test]
fn delegated_method_struct_preserves_identity_and_equality() {
    let (tdb, file) = java_workspace("public class Svc { public void run(String arg) {} }");
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);
    let svc = class_id(db, view, "", "Svc");
    let run_idx = member_index_by_name(db, view, svc, "run");

    let methods = delegated_type_methods(db, file, bare(db, svc));
    let expected = DelegatedMethod {
        owner: svc,
        index: run_idx,
        name: Name::new("run"),
        erasures: Box::new(["java.lang.String".to_owned()]),
    };
    assert_eq!(methods, vec![expected.clone()]);
    assert!(format!("{expected:?}").contains("run"));
}
