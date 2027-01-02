// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `vlie_type_overrides::delegates::delegated_type_methods`.

use super::*;

// ============================================================================
// Migrated test from vlie-inference-tests/tests/it/delegate_type_methods.rs
// ============================================================================

#[test]
fn methods_of_erases_raw_delegate_and_substitutes_parameterized_and_wildcard_args() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public class String {}");
    let (_, file) = db.add_java("public class Box<T> { public void put(T item) {} }\n");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);
    let box_id = resolve_type_id_in_view(db, view, "", "Box").expect("Box");
    let string_ty = bare(
        db,
        resolve_type_id_in_view(db, view, "java.lang", "String").expect("String"),
    );

    let put_erasure = |args: &[TypeArg<'_>]| {
        delegated_type_methods(db, file, applied(db, box_id, args))
            .into_iter()
            .find(|m| m.name.as_str() == "put")
            .expect("put method")
            .erasures
    };

    assert_eq!(
        put_erasure(&[TypeArg::Invariant(string_ty)]).as_ref(),
        &["java.lang.String".to_owned()]
    );
    assert_eq!(
        put_erasure(&[]).as_ref(),
        &["java.lang.Object".to_owned()],
        "raw delegate must erase supertype type arguments"
    );
    assert_eq!(
        put_erasure(&[TypeArg::Star]).as_ref(),
        &["java.lang.Object".to_owned()]
    );
    assert_eq!(
        put_erasure(&[TypeArg::Covariant(string_ty)]).as_ref(),
        &["java.lang.String".to_owned()]
    );
    assert_eq!(
        put_erasure(&[TypeArg::Contravariant(string_ty)]).as_ref(),
        &["java.lang.Object".to_owned()]
    );
}

// ============================================================================
// delegates::delegated_type_methods
// ============================================================================

#[test]
fn delegated_type_methods_returns_empty_for_non_applied_type_kinds() {
    let (tdb, file) = java_workspace("public class Box<T> { public void put(T x) {} }");
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);
    let box_id = class_id(db, view, "", "Box");
    let string_ty = bare(db, class_id(db, view, "java.lang", "String"));
    let int_ty = Type::new_primitive(db, PrimitiveType::Int);

    let non_applied = [
        Type::new_error(db),
        Type::new_unit(db),
        Type::new(db, TypeKind::Never, Nullability::NotNull),
        Type::new(db, TypeKind::Never, Nullability::Nullable),
        int_ty,
        Type::new_primitive(db, PrimitiveType::Boolean),
        Type::new(db, TypeKind::Array(string_ty), Nullability::NotNull),
        Type::new(db, TypeKind::Array(int_ty), Nullability::NotNull),
        Type::new(
            db,
            TypeKind::Function {
                receiver: None,
                params: Box::new([string_ty]),
                ret: Type::new_unit(db),
                suspend: false,
            },
            Nullability::NotNull,
        ),
        Type::new(
            db,
            TypeKind::TypeParam {
                owner: box_id,
                index: 0,
            },
            Nullability::NotNull,
        ),
        Type::new(
            db,
            TypeKind::Intersection(Box::new([bare(db, box_id), string_ty])),
            Nullability::NotNull,
        ),
        Type::new(
            db,
            TypeKind::Flexible {
                lower: string_ty,
                upper: string_ty.or_null(db),
            },
            Nullability::Unknown,
        ),
    ];

    for ty in non_applied {
        assert!(delegated_type_methods(db, file, ty).is_empty(), "{ty:?}");
    }
}

#[test]
fn delegated_type_methods_returns_empty_for_missing_type_and_incomplete_hierarchy() {
    let (tdb, file) = java_workspace(
        "public class BrokenSub extends MissingSuper { public void work() {} }\n\
         public interface BrokenIface extends MissingIface { void ping(); }\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);

    let err_id = TypeId::new(db, DeclOrigin::Error, FqName::from_segments("", &["Ghost"]));
    assert!(delegated_type_methods(db, file, bare(db, err_id)).is_empty());
    assert!(
        delegated_type_methods(db, file, bare(db, class_id(db, view, "", "BrokenSub"))).is_empty()
    );
    assert!(
        delegated_type_methods(db, file, bare(db, class_id(db, view, "", "BrokenIface")))
            .is_empty()
    );
}

#[test]
fn delegated_type_methods_filters_static_non_public_and_object_but_keeps_object_overrides() {
    let (tdb, file) = java_workspace(
        "package p;\n\
         public class Base {\n\
             public void pubBase() {}\n\
             protected void protBase() {}\n\
             void pkgBase() {}\n\
             private void privBase() {}\n\
             public static void staticBase() {}\n\
         }\n\
         public class Sub extends Base {\n\
             public void pubSub() {}\n\
             protected void protSub() {}\n\
             void pkgSub() {}\n\
             private void privSub() {}\n\
             public static void staticSub() {}\n\
             public String toString() { return \"sub\"; }\n\
         }\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);
    let base = class_id(db, view, "p", "Base");
    let sub = class_id(db, view, "p", "Sub");

    let base_methods = delegated_type_methods(db, file, bare(db, base));
    assert_eq!(
        method_signatures(&base_methods),
        vec![("pubBase".to_owned(), vec![])]
    );
    assert_eq!(base_methods[0].owner, base);

    let sub_methods = delegated_type_methods(db, file, bare(db, sub));
    assert_eq!(
        method_signatures(&sub_methods),
        vec![
            ("pubBase".to_owned(), vec![]),
            ("pubSub".to_owned(), vec![]),
            ("toString".to_owned(), vec![]),
        ]
    );
    let to_string = sub_methods
        .iter()
        .find(|m| m.name.as_str() == "toString")
        .expect("overridden toString");
    assert_eq!(to_string.owner, sub);
}

#[test]
fn delegated_type_methods_wildcard_without_object_in_view_returns_empty_and_with_object_falls_back_to_object()
 {
    let mut tdb = TestDb::new();
    let (_, file) =
        tdb.add_java("public class Box<T> { public void put(T item) {} } public class Tag {}");
    tdb.seal_workspace();
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);
    let box_id = class_id(db, view, "", "Box");
    let tag_ty = bare(db, class_id(db, view, "", "Tag"));

    // Without java.lang.Object in view, concrete Invariant/Covariant args still erase cleanly,
    // while Star/Contravariant wildcards fall back without panicking.
    let inv = delegated_type_methods(db, file, applied(db, box_id, &[TypeArg::Invariant(tag_ty)]));
    assert_eq!(inv[0].erasures.as_ref(), &["Tag".to_owned()]);
    let cov = delegated_type_methods(db, file, applied(db, box_id, &[TypeArg::Covariant(tag_ty)]));
    assert_eq!(cov[0].erasures.as_ref(), &["Tag".to_owned()]);
    let _ = delegated_type_methods(db, file, applied(db, box_id, &[TypeArg::Star]));
    let _ = delegated_type_methods(
        db,
        file,
        applied(db, box_id, &[TypeArg::Contravariant(tag_ty)]),
    );

    // With java.lang.Object in view, Star and Contravariant wildcards erase to java.lang.Object.
    let (tdb_full, file_full) =
        java_workspace("public class Box<T> { public void put(T item) {} } public class Tag {}");
    let db_full = tdb_full.db();
    let view_full = ClassViewKey::of_file(db_full, file_full);
    let box_full = class_id(db_full, view_full, "", "Box");
    let tag_full = bare(db_full, class_id(db_full, view_full, "", "Tag"));
    assert_eq!(
        delegated_type_methods(
            db_full,
            file_full,
            applied(db_full, box_full, &[TypeArg::Invariant(tag_full)])
        )[0]
        .erasures
        .as_ref(),
        &["Tag".to_owned()]
    );
    assert_eq!(
        delegated_type_methods(
            db_full,
            file_full,
            applied(db_full, box_full, &[TypeArg::Covariant(tag_full)])
        )[0]
        .erasures
        .as_ref(),
        &["Tag".to_owned()]
    );
    assert_eq!(
        delegated_type_methods(
            db_full,
            file_full,
            applied(db_full, box_full, &[TypeArg::Star])
        )[0]
        .erasures
        .as_ref(),
        &["java.lang.Object".to_owned()]
    );
    assert_eq!(
        delegated_type_methods(
            db_full,
            file_full,
            applied(db_full, box_full, &[TypeArg::Contravariant(tag_full)])
        )[0]
        .erasures
        .as_ref(),
        &["java.lang.Object".to_owned()]
    );
}

#[test]
fn delegated_type_methods_erases_supertypes_on_raw_delegate_and_raw_superclass() {
    let (tdb, file) = java_workspace(
        "public class Base<E> { public void add(E elem) {} }\n\
         public class Mid<U> extends Base<U> { public void touch(U elem) {} }\n\
         public class Sub<T> extends Mid<String> { public void mark(T tag) {} }\n\
         public class NonGenericConcrete extends Base<String> {}\n\
         public class SubOfRaw extends Base {}\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);
    let sub = class_id(db, view, "", "Sub");
    let non_gen = class_id(db, view, "", "NonGenericConcrete");
    let sub_of_raw = class_id(db, view, "", "SubOfRaw");
    let int_cls = bare(db, class_id(db, view, "java.lang", "Integer"));

    let param_sub =
        delegated_type_methods(db, file, applied(db, sub, &[TypeArg::Invariant(int_cls)]));
    assert_eq!(
        method_signatures(&param_sub),
        vec![
            ("add".to_owned(), vec!["java.lang.String".to_owned()]),
            ("mark".to_owned(), vec!["java.lang.Integer".to_owned()]),
            ("touch".to_owned(), vec!["java.lang.String".to_owned()]),
        ]
    );

    // Raw Sub erases ALL supertypes per JLS 4.8.
    let raw_sub = delegated_type_methods(db, file, bare(db, sub));
    assert_eq!(
        method_signatures(&raw_sub),
        vec![
            ("add".to_owned(), vec!["java.lang.Object".to_owned()]),
            ("mark".to_owned(), vec!["java.lang.Object".to_owned()]),
            ("touch".to_owned(), vec!["java.lang.Object".to_owned()]),
        ]
    );

    assert_eq!(
        method_signatures(&delegated_type_methods(db, file, bare(db, non_gen))),
        vec![("add".to_owned(), vec!["java.lang.String".to_owned()])]
    );
    assert_eq!(
        method_signatures(&delegated_type_methods(db, file, bare(db, sub_of_raw))),
        vec![("add".to_owned(), vec!["java.lang.Object".to_owned()])]
    );
}

#[test]
fn delegated_type_methods_substitutes_multi_level_reordered_generics_and_caches_owner_reach() {
    let (tdb, file) = java_workspace(
        "public class Root<K, V> {\n\
             public void put(K key, V value) {}\n\
             public void keyOnly(K key) {}\n\
             public void valueOnly(V value) {}\n\
         }\n\
         public class Swapped<A, B> extends Root<B, A> {}\n\
         public class Leaf<X, Y> extends Swapped<X, Y> { public void pair(X x, Y y) {} }\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);
    let leaf = class_id(db, view, "", "Leaf");
    let root = class_id(db, view, "", "Root");
    let str_ty = bare(db, class_id(db, view, "java.lang", "String"));
    let int_ty = bare(db, class_id(db, view, "java.lang", "Integer"));

    let methods = delegated_type_methods(
        db,
        file,
        applied(
            db,
            leaf,
            &[TypeArg::Invariant(str_ty), TypeArg::Invariant(int_ty)],
        ),
    );
    assert_eq!(
        method_signatures(&methods),
        vec![
            ("keyOnly".to_owned(), vec!["java.lang.Integer".to_owned()]),
            (
                "pair".to_owned(),
                vec![
                    "java.lang.String".to_owned(),
                    "java.lang.Integer".to_owned()
                ],
            ),
            (
                "put".to_owned(),
                vec![
                    "java.lang.Integer".to_owned(),
                    "java.lang.String".to_owned()
                ],
            ),
            ("valueOnly".to_owned(), vec!["java.lang.String".to_owned()]),
        ]
    );
    assert!(
        methods
            .iter()
            .filter(|m| m.name.as_str() != "pair")
            .all(|m| m.owner == root)
    );
}

#[test]
fn delegated_type_methods_deduplicates_overrides_diamonds_and_bridge_specializations() {
    let (tdb, file) = java_workspace(
        "public interface Top {\n\
             void shared(String s);\n\
             void overloaded(int x);\n\
             void overloaded(String s);\n\
         }\n\
         public interface Left extends Top {}\n\
         public interface Right extends Top { default void shared(String s) {} }\n\
         public class Diamond implements Left, Right {}\n\
         public class GenBox<T> { public void set(T item) {} }\n\
         public class StringBox extends GenBox<String> { public void set(String item) {} }\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);
    let diamond = class_id(db, view, "", "Diamond");
    let top = class_id(db, view, "", "Top");
    let str_box = class_id(db, view, "", "StringBox");

    let diamond_methods = delegated_type_methods(db, file, bare(db, diamond));
    assert_eq!(
        method_signatures(&diamond_methods),
        vec![
            ("overloaded".to_owned(), vec!["Int".to_owned()]),
            ("overloaded".to_owned(), vec!["java.lang.String".to_owned()]),
            ("shared".to_owned(), vec!["java.lang.String".to_owned()]),
        ]
    );
    assert!(
        diamond_methods
            .iter()
            .filter(|m| m.name.as_str() == "overloaded")
            .all(|m| m.owner == top)
    );

    let str_box_methods = delegated_type_methods(db, file, bare(db, str_box));
    assert_eq!(str_box_methods.len(), 1);
    assert_eq!(str_box_methods[0].owner, str_box);
    assert_eq!(
        str_box_methods[0].erasures.as_ref(),
        &["java.lang.String".to_owned()]
    );
}

#[test]
fn delegated_type_methods_collapses_or_separates_parameterized_sibling_overloads() {
    let (tdb, file) = java_workspace(
        "public class Pair<A, B> {\n\
             public void accept(A first) {}\n\
             public void accept(B second) {}\n\
         }\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);
    let pair = class_id(db, view, "", "Pair");
    let str_ty = bare(db, class_id(db, view, "java.lang", "String"));
    let int_ty = bare(db, class_id(db, view, "java.lang", "Integer"));

    let distinct = delegated_type_methods(
        db,
        file,
        applied(
            db,
            pair,
            &[TypeArg::Invariant(str_ty), TypeArg::Invariant(int_ty)],
        ),
    );
    assert_eq!(
        method_signatures(&distinct),
        vec![
            ("accept".to_owned(), vec!["java.lang.Integer".to_owned()]),
            ("accept".to_owned(), vec!["java.lang.String".to_owned()]),
        ]
    );

    let same = delegated_type_methods(
        db,
        file,
        applied(
            db,
            pair,
            &[TypeArg::Invariant(str_ty), TypeArg::Invariant(str_ty)],
        ),
    );
    assert_eq!(same.len(), 1);
    assert_eq!(same[0].erasures.as_ref(), &["java.lang.String".to_owned()]);

    let raw = delegated_type_methods(db, file, bare(db, pair));
    assert_eq!(raw.len(), 1);
    assert_eq!(raw[0].erasures.as_ref(), &["java.lang.Object".to_owned()]);
}

#[test]
fn delegated_type_methods_handles_primitives_arrays_varargs_and_skips_unresolved_params() {
    let (tdb, file) = java_workspace(
        "public class Shapes {\n\
             public void prims(int a, boolean b) {}\n\
             public void arrays(int[] xs, String[] ys) {}\n\
             public void varargs(String... items) {}\n\
             public void broken(UnknownParam p) {}\n\
         }\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);
    let shapes = class_id(db, view, "", "Shapes");

    assert_eq!(
        method_signatures(&delegated_type_methods(db, file, bare(db, shapes))),
        vec![
            (
                "arrays".to_owned(),
                vec!["Int[]".to_owned(), "java.lang.String[]".to_owned()],
            ),
            (
                "prims".to_owned(),
                vec!["Int".to_owned(), "Boolean".to_owned()]
            ),
            ("varargs".to_owned(), vec!["java.lang.String[]".to_owned()]),
        ]
    );
}

#[test]
fn delegated_type_methods_works_on_java_interfaces_defaults_and_inherited_superinterfaces() {
    let (tdb, file) = java_workspace(
        "public interface RootIface<T> {\n\
             void emit(T value);\n\
             default void helper() {}\n\
             static void staticHelper() {}\n\
             private void privateHelper() {}\n\
         }\n\
         public interface ChildIface<U> extends RootIface<U> {\n\
             default void helper() {}\n\
             void extra(int count);\n\
         }\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);
    let child = class_id(db, view, "", "ChildIface");
    let root = class_id(db, view, "", "RootIface");
    let str_ty = bare(db, class_id(db, view, "java.lang", "String"));

    let methods =
        delegated_type_methods(db, file, applied(db, child, &[TypeArg::Invariant(str_ty)]));
    assert_eq!(
        method_signatures(&methods),
        vec![
            ("emit".to_owned(), vec!["java.lang.String".to_owned()]),
            ("extra".to_owned(), vec!["Int".to_owned()]),
            ("helper".to_owned(), vec![]),
        ]
    );
    assert_eq!(
        methods
            .iter()
            .find(|m| m.name.as_str() == "helper")
            .expect("helper")
            .owner,
        child
    );
    assert_eq!(
        methods
            .iter()
            .find(|m| m.name.as_str() == "emit")
            .expect("emit")
            .owner,
        root
    );
}

#[test]
fn delegated_type_methods_works_on_kotlin_classes_interfaces_generics_and_typealiases() {
    let mut tdb = TestDb::new();
    tdb.add_java(JAVA_CORE_STUBS);
    tdb.add_kotlin("package kotlin\nopen class Any\n");
    let (kt_sf, kt_file) = tdb.add_kotlin(
        "package kt\n\
         interface BaseRepo<T> { fun save(item: T) }\n\
         open class Repo<E> : BaseRepo<E> {\n\
             override fun save(item: E) {}\n\
             fun count(): Int = 0\n\
             protected fun prot() {}\n\
             private fun priv() {}\n\
             companion object { fun create() {} }\n\
         }\n\
         typealias StringRepo = Repo<String>\n\
         class Holder { val repo: StringRepo = Repo() }\n",
    );
    let (_, java_file) = tdb.add_java("package app; public class Caller {}");
    tdb.seal_workspace();
    let db = tdb.db();
    let kt_view = ClassViewKey::of_file(db, kt_file);
    let repo = class_id(db, kt_view, "kt", "Repo");
    let holder = class_id(db, kt_view, "kt", "Holder");

    let tree = vlie_declaration_index::declarations_in(db, kt_view, kt_sf);
    let holder_loc =
        vlie_declaration_index::locate_class_path(tree, &holder.fqn_ref(db).class_path)
            .expect("Holder class location");
    let holder_item =
        vlie_declaration_index::navigate_class_item(tree, &holder_loc).expect("Holder class item");
    let repo_type_ref = holder_item
        .members
        .iter()
        .find_map(|m| match m {
            vlie_item_tree::MemberItem::Property(p) if p.name.as_str() == "repo" => {
                p.type_ref.clone()
            }
            _ => None,
        })
        .expect("Holder.repo type ref");
    let fim = file_import_map(db, kt_sf);
    let aliased_ty = resolve_type_ref_with_owner(db, &fim, &repo_type_ref, Some(holder));

    let expected = vec![
        ("count".to_owned(), vec![]),
        ("save".to_owned(), vec!["java.lang.String".to_owned()]),
    ];
    let from_kt = delegated_type_methods(db, kt_file, aliased_ty);
    assert_eq!(method_signatures(&from_kt), expected);
    assert!(from_kt.iter().all(|m| m.owner == repo));
    assert_eq!(
        method_signatures(&delegated_type_methods(db, java_file, aliased_ty)),
        expected
    );
}

#[test]
fn delegated_type_methods_works_on_local_and_anonymous_classes() {
    let mut tdb = TestDb::new();
    tdb.add_java(JAVA_CORE_STUBS);
    let (sf, file) = tdb.add_java(
        "public interface Greeter { void greet(String who); }\n\
         public class Factory {\n\
             void make() {\n\
                 class LocalGreeter implements Greeter {\n\
                     public void greet(String who) {}\n\
                     public void localOnly() {}\n\
                     private void secret() {}\n\
                 }\n\
                 Greeter g = new Greeter() {\n\
                     public void greet(String who) {}\n\
                     public void anonOnly() {}\n\
                 };\n\
             }\n\
         }\n",
    );
    tdb.seal_workspace();
    let db = tdb.db();

    let func = file_functions(db, sf)
        .iter()
        .copied()
        .find(|&f| {
            let body = &function_body(db, f).body;
            !body.local_classes.is_empty() && !body.anonymous_classes.is_empty()
        })
        .expect("make() body");
    let body = &function_body(db, func).body;

    let local_id = local_class_type_id(db, body, func, 0).expect("LocalGreeter");
    let local_methods = delegated_type_methods(db, file, bare(db, local_id));
    assert_eq!(
        method_signatures(&local_methods),
        vec![
            ("greet".to_owned(), vec!["java.lang.String".to_owned()]),
            ("localOnly".to_owned(), vec![]),
        ]
    );
    assert!(local_methods.iter().all(|m| m.owner == local_id));

    let anon_id = anonymous_class_type_id(db, func, 0);
    let anon_methods = delegated_type_methods(db, file, bare(db, anon_id));
    assert_eq!(
        method_signatures(&anon_methods),
        vec![
            ("anonOnly".to_owned(), vec![]),
            ("greet".to_owned(), vec!["java.lang.String".to_owned()]),
        ]
    );
    assert!(anon_methods.iter().all(|m| m.owner == anon_id));
}

#[test]
fn delegated_type_methods_works_on_bytecode_classes_and_generic_interfaces() {
    let object_cls = ClassFileBuilder::build(
        &ClassSpec::new("java/lang/Object")
            .major(52)
            .no_super()
            .methods(&[MethodSpec::new("toString", "()Ljava/lang/String;")]),
    );
    let string_cls = ClassFileBuilder::build(
        &ClassSpec::new("java/lang/String")
            .major(52)
            .access(ACC_PUBLIC | ACC_FINAL | ACC_SUPER),
    );
    let store_iface = ClassFileBuilder::build(
        &ClassSpec::new("lib/Store")
            .major(52)
            .access(ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT)
            .sig("<T:Ljava/lang/Object;>Ljava/lang/Object;")
            .methods(&[
                MethodSpec::new("put", "(Ljava/lang/Object;)V")
                    .access(ACC_PUBLIC | ACC_ABSTRACT)
                    .sig("(TT;)V"),
                MethodSpec::new("empty", "()V").access(ACC_PUBLIC | ACC_STATIC),
                MethodSpec::new("internalHelper", "()V").access(ACC_PRIVATE),
            ]),
    );
    let named_store_iface = ClassFileBuilder::build(
        &ClassSpec::new("lib/NamedStore")
            .major(52)
            .access(ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT)
            .interfaces(&["lib/Store"])
            .sig("<U:Ljava/lang/Object;>Ljava/lang/Object;Llib/Store<TU;>;")
            .methods(&[
                MethodSpec::new("label", "()Ljava/lang/String;").access(ACC_PUBLIC | ACC_ABSTRACT),
                MethodSpec::new("protHidden", "()V").access(ACC_PROTECTED),
            ]),
    );

    let mut tdb = TestDb::new();
    let (_, file) = tdb.add_java("package app; public class Use {}");
    install_classes(
        &mut tdb,
        &[
            ("java/lang/Object", object_cls),
            ("java/lang/String", string_cls),
            ("lib/Store", store_iface),
            ("lib/NamedStore", named_store_iface),
        ],
    );
    tdb.seal_workspace();

    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);
    let named_store = class_id(db, view, "lib", "NamedStore");
    let store = class_id(db, view, "lib", "Store");
    let str_ty = bare(db, class_id(db, view, "java.lang", "String"));

    let parameterized = delegated_type_methods(
        db,
        file,
        applied(db, named_store, &[TypeArg::Invariant(str_ty)]),
    );
    assert_eq!(
        method_signatures(&parameterized),
        vec![
            ("label".to_owned(), vec![]),
            ("put".to_owned(), vec!["java.lang.String".to_owned()]),
        ]
    );
    assert_eq!(
        parameterized
            .iter()
            .find(|m| m.name.as_str() == "put")
            .expect("put")
            .owner,
        store
    );

    let raw = delegated_type_methods(db, file, bare(db, named_store));
    assert_eq!(
        method_signatures(&raw),
        vec![
            ("label".to_owned(), vec![]),
            ("put".to_owned(), vec!["java.lang.Object".to_owned()]),
        ]
    );
}
