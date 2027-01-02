// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_mocks::TestDb;

use rowan::TextSize;
use vlie_ide_symbol_queries::moniker::*;

/// A Kotlin built-in's JVM class name puts a nested class after `$`.
#[test]
fn a_mapped_name_is_a_binary_name() {
    assert_eq!(jvm_binary_name("java.lang.Object"), "java/lang/Object");
    assert_eq!(
        jvm_binary_name("java.util.Map.Entry"),
        "java/util/Map$Entry"
    );
    assert_eq!(
        jvm_binary_name("java.lang.annotation.Annotation"),
        "java/lang/annotation/Annotation"
    );
}

fn at(text: &str, needle: &str, nth: usize) -> TextSize {
    TextSize::from(text.match_indices(needle).nth(nth).unwrap().0 as u32)
}

#[test]
fn a_method_moniker_names_its_class_and_descriptor() {
    // Local types only: the test database has no JDK to resolve
    // `String` against.
    let lib = "package p;\npublic class Lib {\n  public static class In {}\n  \
               public <T> void take(int n, In s, In[] all, T any) {}\n  void hidden() {}\n}";
    let user = "package q;\nimport p.Lib;\nclass User { void f(Lib lib, Lib.In in) { lib.take(1, in, null, in); } }";
    let mut db = TestDb::new();
    let lib_file = db.add_java(lib).0;
    let user_file = db.add_java(user).0;
    db.seal_workspace();
    let declared = moniker(db.db(), lib_file, at(lib, "take", 0)).unwrap();
    assert_eq!(
        declared.identifier,
        "p/Lib#take(ILp/Lib$In;[Lp/Lib$In;Ljava/lang/Object;)"
    );
    assert_eq!(declared.unique, MonikerUnique::Global);
    assert_eq!(declared.kind, MonikerKind::Export);
    // The same identifier at a use, in another file.
    let used = moniker(db.db(), user_file, at(user, "take", 0)).unwrap();
    assert_eq!(used.identifier, declared.identifier);
    assert_eq!(used.kind, MonikerKind::Import);
    let hidden = moniker(db.db(), lib_file, at(lib, "hidden", 0)).unwrap();
    assert_eq!(hidden.unique, MonikerUnique::Document);
}

#[test]
fn a_kotlin_member_uses_jvm_names() {
    let text = "package k\nclass Box {\n  fun put(n: Int, m: Int?, b: Box) {}\n}";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    let found = moniker(db.db(), file, at(text, "put", 0)).unwrap();
    assert_eq!(found.identifier, "k/Box#put(ILjava/lang/Integer;Lk/Box;)");
}

/// A Kotlin extension compiles its receiver to its first parameter, so
/// two extensions that differ only by receiver get two monikers.
#[test]
fn a_kotlin_extension_moniker_names_its_receiver() {
    let text =
        "package k\nclass Box\nclass Bag\nfun Box.shout(n: Int) {}\nfun Bag.shout(n: Int) {}";
    let mut db = TestDb::new();
    let file = db
        .add_file_at("k/Ext.kt", text, vlie_salsa::Language::Kotlin)
        .0;
    db.seal_workspace();
    let box_shout = moniker(db.db(), file, at(text, "shout", 0)).unwrap();
    assert_eq!(box_shout.identifier, "k/ExtKt#shout(Lk/Box;I)");
    let bag_shout = moniker(db.db(), file, at(text, "shout", 1)).unwrap();
    assert_eq!(bag_shout.identifier, "k/ExtKt#shout(Lk/Bag;I)");
}

#[test]
fn kotlin_arrays_typealiases_and_function_arity_match_jvm_descriptors() {
    let text = "package k\n\
                typealias Num = Int\n\
                typealias MaybeInt = Int?\n\
                typealias Ints = Array<Int>\n\
                typealias Boxed<A> = Array<A>\n\
                typealias Callback = (Int) -> Unit\n\
                class Box {\n\
                  fun take(\n\
                    a: IntArray,\n\
                    b: Array<Int>,\n\
                    c: Num,\n\
                    d: Num?,\n\
                    e: MaybeInt,\n\
                    f: Ints,\n\
                    g: Boxed<Num>,\n\
                    h: Callback,\n\
                    fn1: kotlin.Function1<Int, Int>,\n\
                    sfn1: kotlin.coroutines.SuspendFunction1<Int, Int>,\n\
                    s: suspend (Int) -> Int,\n\
                    many: (Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int) -> Unit,\n\
                    manySuspend: suspend (Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int) -> Unit\n\
                  ) {}\n\
                }";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    let found = moniker(db.db(), file, at(text, "take", 0)).unwrap();
    assert_eq!(
        found.identifier,
        "k/Box#take([I[Ljava/lang/Integer;ILjava/lang/Integer;Ljava/lang/Integer;[Ljava/lang/Integer;[Ljava/lang/Integer;Lkotlin/jvm/functions/Function1;Lkotlin/jvm/functions/Function1;Lkotlin/jvm/functions/Function2;Lkotlin/jvm/functions/Function2;Lkotlin/jvm/functions/FunctionN;Lkotlin/jvm/functions/FunctionN;)"
    );
}

#[test]
fn named_kotlin_function_arity_rejects_noncanonical_arities() {
    use vlie_salsa::Language;
    let mut db = TestDb::new();
    db.add_file_at(
        "kotlin/Function02.kt",
        "package kotlin\nclass Function02<A, B>\n",
        Language::Kotlin,
    );
    db.add_file_at(
        "kotlin/coroutines/SuspendFunction01.kt",
        "package kotlin.coroutines\nclass SuspendFunction01<A>\n",
        Language::Kotlin,
    );
    let text = "package k\n\
                class Check {\n\
                  fun use(a: kotlin.Function02<Int, Int>, b: kotlin.coroutines.SuspendFunction01<Int>) {}\n\
                }\n";
    let (file, _) = db.add_file_at("k/Check.kt", text, Language::Kotlin);
    db.seal_workspace();
    let found = moniker(db.db(), file, at(text, "use", 0)).unwrap();
    assert_eq!(
        found.identifier,
        "k/Check#use(Lkotlin/Function02;Lkotlin/coroutines/SuspendFunction01;)"
    );
}
