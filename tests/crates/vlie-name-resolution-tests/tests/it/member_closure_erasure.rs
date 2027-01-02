// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Signature-erasure and bytecode member-closure shadowing tests (JLS 8.4.2,
//! 8.4.8.1, REQ-2522, REQ-2523, REQ-9420).

use std::sync::Arc;

use vlie_declaration_types::ItemLoc;
use vlie_name_resolution::members_over_type_closure;
use vlie_salsa::{DeclOrigin, SourceFile, TypeId};
use vlie_test_mocks::TestDb;

fn top_level_type(db: &TestDb, sf: SourceFile, index: u32) -> TypeId<'_> {
    TypeId::new(
        db.db(),
        DeclOrigin::Source(sf.file_id(db.db())),
        vlie_declaration_index::compute_fqn(
            sf.file_id(db.db()),
            vlie_item_tree::queries::item_tree(db.db(), sf),
            &ItemLoc::top_level(index),
        ),
    )
}

#[test]
fn member_closure_shadows_primitive_array_vararg_transitive_bounds_and_qualified_names() {
    let (mut db, sf) = TestDb::single_java(
        "class Str {} \
         class Num {} \
         class Base<T> { \
             void f(T x) {} \
             void g(T[] xs) {} \
             void v(Str... xs) {} \
             void w(Str[] xs) {} \
         } \
         class Sub extends Base<int[]> { \
             void f(int[] x) {} \
             void v(Str[] xs) {} \
             void w(Str... xs) {} \
         } \
         class StrSub extends Base<Str> { void g(Str[] xs) {} } \
         class Outer { static class T {} } \
         class ObjBase { void k(Object x) {} } \
         class QualSub<T> extends ObjBase { void k(Outer.T x) {} } \
         class BoundBase<T extends Num> { \
             <U extends T> void t(U x) {} \
             <X extends X> void cyc(X x) {} \
         } \
         class BoundSub extends BoundBase<Num> { void t(Num x) {} }",
    );
    db.seal_workspace();
    let file = sf.file_id(db.db());

    let sub = top_level_type(&db, sf, 3);
    assert_eq!(
        members_over_type_closure(db.db(), sub, "f", file).len(),
        1,
        "Sub.f(int[]) must shadow Base<int[]>.f(T)"
    );
    assert_eq!(
        members_over_type_closure(db.db(), sub, "v", file).len(),
        1,
        "Sub.v(Str[]) must shadow Base.v(Str...)"
    );
    assert_eq!(
        members_over_type_closure(db.db(), sub, "w", file).len(),
        1,
        "Sub.w(Str...) must shadow Base.w(Str[])"
    );

    let str_sub = top_level_type(&db, sf, 4);
    assert_eq!(
        members_over_type_closure(db.db(), str_sub, "g", file).len(),
        1,
        "StrSub.g(Str[]) must shadow Base<Str>.g(T[])"
    );

    let qual_sub = top_level_type(&db, sf, 7);
    assert_eq!(
        members_over_type_closure(db.db(), qual_sub, "k", file).len(),
        2,
        "QualSub.k(Outer.T) must not erase Outer.T as type parameter T"
    );

    let bound_sub = top_level_type(&db, sf, 9);
    assert_eq!(
        members_over_type_closure(db.db(), bound_sub, "t", file).len(),
        1,
        "BoundSub.t(Num) must shadow BoundBase.<U extends T> t(U)"
    );
    assert_eq!(
        members_over_type_closure(db.db(), bound_sub, "cyc", file).len(),
        1,
        "cyclic type-variable bound <X extends X> must terminate cleanly"
    );
}

#[test]
fn member_closure_shadows_kotlin_function_named_function_and_definitely_non_null() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Str\n\
         open class Base<T> {\n\
             open fun h(f: T) {}\n\
             open fun d(x: T & Any) {}\n\
             open fun n(f: kotlin.Function1<Int, String>) {}\n\
         }\n\
         class Sub : Base<(Int) -> String>() {\n\
             override fun h(f: (Int) -> String) {}\n\
             override fun n(f: (Int) -> String) {}\n\
         }\n\
         class DnnSub : Base<Str>() {\n\
             override fun d(x: Str) {}\n\
         }",
    );
    db.seal_workspace();
    let file = sf.file_id(db.db());

    let sub = top_level_type(&db, sf, 2);
    assert_eq!(
        members_over_type_closure(db.db(), sub, "h", file).len(),
        1,
        "Sub.h((Int) -> String) must shadow Base<(Int) -> String>.h(T)"
    );
    assert_eq!(
        members_over_type_closure(db.db(), sub, "n", file).len(),
        1,
        "Sub.n((Int) -> String) must shadow Base.n(kotlin.Function1<Int, String>)"
    );

    let dnn_sub = top_level_type(&db, sf, 3);
    assert_eq!(
        members_over_type_closure(db.db(), dnn_sub, "d", file).len(),
        1,
        "DnnSub.d(Str) must shadow Base<Str>.d(T & Any)"
    );
}

#[test]
fn member_closure_shadows_bytecode_override_while_keeping_sibling_overload() {
    let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let mut db = TestDb::new();
    let cp = vlie_salsa::ClasspathInput::new(db.db(), Arc::from(std::slice::from_ref(jdk)));
    db.db_mut().set_classpath(cp);
    // `java.util.AbstractList` declares both `add(E)` and `add(int, E)`
    // alongside nested classes and fields; overriding `add(int, String)` must
    // shadow only the 2-arg bytecode overload while keeping inherited `add(E)`.
    let (sf, _) = db.add_java(
        "import java.util.AbstractList; \
         class MyList extends AbstractList<String> { \
             public String get(int i) { return null; } \
             public int size() { return 0; } \
             public void add(int index, String element) {} \
         }",
    );
    db.seal_workspace();

    let my_list = top_level_type(&db, sf, 0);
    let add_hits = members_over_type_closure(db.db(), my_list, "add", sf.file_id(db.db()));
    assert_eq!(
        add_hits.len(),
        2,
        "MyList.add(int, String) must shadow AbstractList.add(int, E) and keep AbstractList.add(E), got {add_hits:?}"
    );
}
