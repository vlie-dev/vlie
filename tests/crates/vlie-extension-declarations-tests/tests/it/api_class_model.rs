// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The extension model of the classes, members and top-level declarations of
//! a source file: what the source writes, and what its language adds.

use vlie_declaration_index::ClassViewKey;
use vlie_extension_abi::{self as api, Declaration};
use vlie_extension_declarations::{
    alias_declaration, class_declaration, declared_member_declaration,
};
use vlie_salsa::{FileId, TestDb};

// It resolves the supertypes of a class, which a port asks for.
use vlie_declaration_resolution as _;

use crate::support::*;

fn java(source: &str) -> (TestDb, FileId) {
    let mut db = TestDb::new();
    let (_, id) = db.add_java(source);
    db.seal_workspace();
    (db, id)
}

fn kotlin(source: &str) -> (TestDb, FileId) {
    let mut db = TestDb::new();
    let (_, id) = db.add_kotlin(source);
    db.seal_workspace();
    (db, id)
}

/// The header of the class `path`. What a type says of null is the subject
/// of the type model's tests, and its mark is left out here.
fn header((db, id): &(TestDb, FileId), path: &str) -> String {
    head_text(&source_class(db, *id, "", path)).replace('!', "")
}

/// The member lines of the class `path`, without its header.
fn lines((db, id): &(TestDb, FileId), path: &str) -> Vec<String> {
    let lines = class_lines(&source_class(db, *id, "", path)).split_off(1);
    lines.iter().map(|line| line.replace('!', "")).collect()
}

#[test]
fn a_java_class_has_the_kind_and_modality_its_header_gives() {
    for (source, expected) in [
        ("class C {}", "package open class /C"),
        ("public class C {}", "public open class /C"),
        ("final class C {}", "package final class /C [final]"),
        (
            "abstract class C {}",
            "package abstract class /C [abstract]",
        ),
        (
            "sealed class C permits D {} final class D extends C {}",
            "package sealed class /C [sealed]",
        ),
        (
            "non-sealed class C extends B {} sealed class B permits C {}",
            "package open class /C [non-sealed] extends B",
        ),
        ("strictfp class C {}", "package open class /C [strictfp]"),
        ("interface C {}", "package abstract interface /C"),
        (
            "sealed interface C permits D {} record D() implements C {}",
            "package sealed interface /C [sealed]",
        ),
        ("@interface C {}", "package abstract annotation /C"),
        // An enum is final unless a constant has a body (JLS 8.9).
        ("enum C { A }", "package final enum /C"),
        ("enum C { A {} }", "package sealed enum /C"),
        // A record is final (JLS 8.10.1).
        ("record C(int x) {}", "package final record /C"),
        (
            "class C<T, U extends Number & Runnable> extends B<T> implements Runnable, a.I<U> {}",
            "package open class /C<T, U: Number & Runnable> extends B<T> \
             implements Runnable implements a.I<U>",
        ),
        (
            "interface C extends A, B {}",
            "package abstract interface /C implements A implements B",
        ),
    ] {
        assert_eq!(header(&java(source), "C"), expected, "{source}");
    }
    let members = java(concat!(
        "class O { private static class P {} protected class Q {} ",
        "public static final class R {} interface I { class In {} } }"
    ));
    for (path, expected) in [
        ("O.P", "private open class /O.P [static]"),
        ("O.Q", "protected open class /O.Q"),
        ("O.R", "public final class /O.R [static, final]"),
    ] {
        assert_eq!(header(&members, path), expected);
    }
    // A member class of an interface is public and static (JLS 9.5).
    let inner = source_class(&members.0, members.1, "", "O.I.In");
    assert_eq!(inner.access, api::Access::Public);
    assert_eq!(inner.enclosing, ["O", "I"]);
}

#[test]
fn a_kotlin_class_has_the_kind_and_modality_its_header_gives() {
    for (source, expected) in [
        ("class C", "public final class /C"),
        ("open class C", "public open class /C [open]"),
        (
            "internal abstract class C",
            "internal abstract class /C [abstract]",
        ),
        ("private sealed class C", "private sealed class /C [sealed]"),
        ("data class C(val x: Int)", "public final class /C [data]"),
        (
            "@JvmInline value class C(val x: Int)",
            "@JvmInline:? public final value_class /C [value]",
        ),
        // The word of Kotlin 1.3 to 1.4 for the same kind of class.
        (
            "inline class C(val x: Int)",
            "public final value_class /C [inline]",
        ),
        ("interface C", "public abstract interface /C"),
        ("sealed interface C", "public sealed interface /C [sealed]"),
        (
            "fun interface C { fun f() }",
            "public abstract fun_interface /C",
        ),
        ("annotation class C", "public final annotation /C"),
        ("enum class C { A }", "public final enum /C"),
        ("object C", "public final object /C"),
        ("data object C", "public final object /C [data]"),
        ("expect class C", "public final class /C [expect]"),
        ("actual class C", "public final class /C [actual]"),
        (
            "class C<T, out U : Any> : B<T>(), I, Comparable<C<T, U>>",
            "public final class /C<T, U: Any> extends B<T> implements I \
             implements Comparable<C<T, U>>",
        ),
    ] {
        assert_eq!(header(&kotlin(source), "C"), expected, "{source}");
    }
    let members = kotlin(
        "class O { protected inner class P; companion object; companion object Q; object R }",
    );
    for (path, expected) in [
        ("O.P", "protected final class /O.P [inner]"),
        ("O.Companion", "public final companion_object /O.Companion"),
        ("O.R", "public final object /O.R"),
    ] {
        assert_eq!(header(&members, path), expected);
    }
}

/// Kotlin writes the superclass and the interfaces in one list, and each
/// name's class tells which it is. Only a class can extend one.
#[test]
fn a_kotlin_class_has_its_superclass_wherever_it_writes_it() {
    for (header, expected) in [
        ("class C : B(), I", "class /C extends B implements I"),
        ("class C : I, B()", "class /C extends B implements I"),
        (
            "class C : I, J<Int>, B()",
            "class /C extends B implements I implements J<Int>",
        ),
        ("class C : I", "class /C implements I"),
        ("object C : I, B()", "object /C extends B implements I"),
        // An alias is what it stands for.
        ("class C : AI, AB()", "class /C extends AB implements AI"),
        // A member class of the class around it.
        (
            "class C : O.N, O.M()",
            "class /C extends O.M implements O.N",
        ),
        ("class C : p.B()", "class /C extends p.B"),
        // A type parameter of the same name is another thing.
        ("class C<I> : B()", "class /C<I> extends B"),
        // A name that means nothing can only be taken for a class.
        ("class C : I, Gone()", "class /C extends Gone implements I"),
        (
            "class C : Gone, Lost",
            "class /C extends Gone implements Lost",
        ),
    ] {
        let source = format!(
            "package p\nopen class B\ninterface I\ninterface J<T>\ntypealias AI = I\n\
             typealias AB = B\nclass O {{ interface N; open class M }}\n{header}"
        );
        let (db, id) = kotlin(&source);
        let found = head_text(&source_class(&db, id, "p", "C")).replace('!', "");
        let found = found.replace("p/C", "/C");
        assert_eq!(found, format!("public final {expected}"), "{header}");
    }
    for (header, expected) in [
        (
            "interface C : I, Gone",
            "abstract interface /C implements I implements Gone",
        ),
        (
            "enum class C : Gone, I",
            "final enum /C implements Gone implements I",
        ),
    ] {
        assert_eq!(
            self::header(&kotlin(&format!("interface I\n{header}")), "C"),
            format!("public {expected}"),
            "{header}"
        );
    }
}

/// A constructor of an enum is private (JLS 8.9.2), and in Kotlin one of a
/// sealed class is protected, when neither says so.
#[test]
fn a_constructor_has_the_access_its_class_gives_it() {
    for (source, expected) in [
        ("class C { C() {} }", "package"),
        ("public class C { protected C() {} }", "protected"),
        ("enum C { A; C() {} }", "private"),
        ("enum C { A; private C() {} }", "private"),
        (
            "sealed class C permits D { C() {} } final class D extends C {}",
            "package",
        ),
    ] {
        assert_eq!(constructor_access(&java(source)), expected, "{source}");
    }
    for (source, expected) in [
        ("class C(x: Int)", "public"),
        ("class C internal constructor(x: Int)", "internal"),
        ("enum class C(x: Int) { A(1) }", "private"),
        ("sealed class C(x: Int)", "protected"),
        ("sealed class C private constructor(x: Int)", "private"),
        ("sealed class C { constructor(x: Int) }", "protected"),
        ("abstract class C(x: Int)", "public"),
    ] {
        assert_eq!(constructor_access(&kotlin(source)), expected, "{source}");
    }
}

fn constructor_access((db, id): &(TestDb, FileId)) -> &'static str {
    let class = source_class(db, *id, "", "C");
    let [constructor] = &class.constructors[..] else {
        panic!("one constructor: {:?}", class.constructors);
    };
    constructor.access.as_str()
}

/// A method is open unless something closes it: `final`, `private`, or in
/// Kotlin the lack of `open`. Without a body in an interface it is abstract.
#[test]
fn a_method_has_the_modality_its_class_gives_it() {
    let java_methods = [
        ("class C { void m() {} }", "package open m(): void"),
        (
            "class C { final void m() {} }",
            "package final m(): void [final]",
        ),
        ("class C { private void m() {} }", "private final m(): void"),
        (
            "class C { static void m() {} }",
            "package open m(): void [static]",
        ),
        (
            "abstract class C { protected abstract void m(); }",
            "protected abstract m(): void [abstract]",
        ),
        (
            "interface C { void m(); }",
            "public abstract m(): void [abstract]",
        ),
        (
            "interface C { default void m() {} }",
            "public open m(): void [default]",
        ),
        (
            "interface C { static void m() {} }",
            "public open m(): void [static]",
        ),
        (
            "interface C { private void m() {} }",
            "private final m(): void",
        ),
        (
            "@interface C { int m(); }",
            "public abstract m(): int [abstract]",
        ),
        (
            "class C { synchronized native int m(); }",
            "package open m(): int [native, synchronized]",
        ),
    ];
    for (source, expected) in java_methods {
        assert_eq!(
            lines(&java(source), "C"),
            [format!("#0 method {expected}")],
            "{source}"
        );
    }
    for (source, expected) in [
        ("class C { fun m() {} }", "public final m(): -"),
        (
            "open class C { open fun m() {} }",
            "public open m(): - [open]",
        ),
        ("class C { override fun m() {} }", "public open m(): -"),
        (
            "class C { final override fun m() {} }",
            "public final m(): - [final]",
        ),
        ("class C { private fun m() {} }", "private final m(): -"),
        (
            "abstract class C { abstract fun m(): Int }",
            "public abstract m(): Int [abstract]",
        ),
        (
            "interface C { fun m() }",
            "public abstract m(): - [abstract]",
        ),
        ("interface C { fun m() {} }", "public open m(): -"),
        ("interface C { private fun m() {} }", "private final m(): -"),
        (
            "class C { internal inline fun <reified T> T.m(x: T, f: (T) -> Unit): T = x }",
            "internal final <T>T.m(T x, ((T)->Unit) f): T [inline]",
        ),
        (
            "class C { operator fun plus(o: C) = o }",
            "public final plus(C o): - [operator]",
        ),
        (
            "class C { suspend infix fun m(o: C) = o }",
            "public final m(C o): - [infix, suspend]",
        ),
    ] {
        let expected = format!("#0 method {expected}");
        assert_eq!(lines(&kotlin(source), "C"), [expected], "{source}");
    }
}

#[test]
fn a_property_has_the_modality_its_class_gives_it() {
    for (source, expected) in [
        ("class C { val p: Int = 1 }", "val public final p: Int ="),
        ("class C { var p = 1 }", "var public final p: - ="),
        (
            "open class C { open val p = 1 }",
            "val public open p: - = [open]",
        ),
        ("class C { override val p = 1 }", "val public open p: - ="),
        ("class C { private val p = 1 }", "val private final p: - ="),
        (
            "class C { lateinit var p: String }",
            "var public final p: String [lateinit]",
        ),
        (
            "object C { const val p = 1 }",
            "val public final p: - = [const]",
        ),
        ("interface C { val p: Int }", "val public abstract p: Int"),
        (
            "interface C { val p: Int get() = 1 }",
            "val public open p: Int",
        ),
        (
            "interface C { private val p: Int get() = 1 }",
            "val private final p: Int",
        ),
        (
            "abstract class C { protected abstract val p: Int }",
            "val protected abstract p: Int [abstract]",
        ),
        (
            "class C { val String.p: Int get() = 1 }",
            "val public final String.p: Int",
        ),
    ] {
        let expected = format!("#0 {expected}");
        assert_eq!(lines(&kotlin(source), "C"), [expected], "{source}");
    }
}

/// The members keep the slots of the item tree, by which a plugin names them
/// again. An initializer and an enum constant take a slot and are no member
/// of the model.
#[test]
fn the_members_of_a_java_class_keep_their_slots() {
    let model = java(concat!(
        "class C<T> {\n",
        "    { }\n",
        "    private static final int A = 1;\n",
        "    protected volatile transient T b, c = null;\n",
        "    <X extends Exception> C(final T first, int... rest) throws X {}\n",
        "    static { }\n",
        "    <U> U[] find(java.util.List<? super T> list, int[] at) throws E, a.F { return null; }\n",
        "    enum E { ONE }\n",
        "    interface I {}\n",
        "}\n",
    ));
    assert_eq!(
        lines(&model, "C"),
        [
            "#1 field private int A = [static, final]",
            "#2 field protected T b [transient, volatile]",
            "#3 field protected T c = [transient, volatile]",
            "#4 constructor package <X: Exception>(T first, int[] rest) throws X",
            "#6 method package open <U>find(java.util.List<? super T> list, int[] at): U[] \
             throws E, a.F",
            "#7 enum E",
            "#8 interface I",
        ]
    );
    // An interface's fields are public, static and final (JLS 9.3).
    assert_eq!(
        lines(&java("interface I { int N = 1; }"), "I"),
        ["#0 field public int N = [static, final]"]
    );
}

/// A record has the members JLS 8.10.3 gives it, and an enum the two methods
/// of JLS 8.9.3.
#[test]
fn a_record_and_an_enum_have_their_implicit_members() {
    assert_eq!(
        lines(
            &java("public record R(int x, @A String... names) { void m() {} }"),
            "R"
        ),
        [
            "component int x",
            "component @A:? String[] names",
            "#2 field private int x [final]",
            "#3 field private String[] names [final]",
            "#1 constructor public (int x, @A:? String[] names)",
            "#0 method package open m(): void",
            "#4 method public open x(): int",
            "#5 method public open names(): String[]",
        ]
    );
    let of_enum = lines(&java("enum E { A, B; int f; }"), "E");
    assert_eq!(
        of_enum,
        [
            "#2 field package int f",
            "#3 method public open values(): E[] [static]",
            "#4 method public open valueOf(String name): E [static]",
        ]
    );
}

#[test]
fn the_members_of_a_kotlin_class_keep_their_slots() {
    let model = kotlin(concat!(
        "class C<T>(val a: T, b: Int) {\n",
        "    init { }\n",
        "    constructor() : this(TODO(), 1)\n",
        "    var c: List<T?> = listOf()\n",
        "    fun m(x: T, vararg rest: String): T? = null\n",
        "    typealias Names = List<String>\n",
        "    companion object { }\n",
        "    data object D\n",
        "    fun interface F { fun f() }\n",
        "}\n",
    ));
    let found = lines(&model, "C");
    let without_slots: Vec<_> = found
        .iter()
        .map(|line| line.split_once(' ').expect("a slot").1)
        .collect();
    assert_eq!(
        without_slots,
        [
            "val public final a: T =",
            "var public final c: List<T?> =",
            "constructor public (T a, Int b)",
            "constructor public ()",
            "method public final m(T x, kotlin.Array<? extends String> rest): T?",
            "type_alias Names",
            "companion_object Companion",
            "object D",
            "fun_interface F",
        ]
    );
    // Each slot names its own declaration again.
    let (db, id) = &model;
    let owner = source_type(db, *id, "", "C");
    let view = ClassViewKey::of_file(db.db(), *id);
    for line in &found {
        let slot = line[1..].split(' ').next().unwrap().parse().unwrap();
        let member = declared_member_declaration(db.db(), view, owner, slot);
        match member {
            Some(Declaration::TypeAlias(alias)) => assert_eq!(alias.name, "Names"),
            Some(member) => assert_eq!(&declaration_text(&member).replace('!', ""), line),
            None => assert!(
                ["companion_object", "object", "fun_interface"]
                    .iter()
                    .any(|kind| line.contains(kind)),
                "{line}: a nested class is no member"
            ),
        }
    }
}

/// A member by its slot is the same declaration as in its class.
#[test]
fn a_member_by_its_slot_is_the_member_of_its_class() {
    let (db, id) = java("enum C { @A ONE; int f; C() {} void m() {} class N {} static {} }");
    let owner = source_type(&db, id, "", "C");
    let view = ClassViewKey::of_file(db.db(), id);
    let member = |slot| {
        declared_member_declaration(db.db(), view, owner, slot)
            .map(|member| declaration_text(&member))
    };
    for (slot, expected) in [
        (0, Some("#0 constant @A:? ONE")),
        (1, Some("#1 field package int f")),
        (2, Some("#2 constructor private ()")),
        (3, Some("#3 method package open m(): void")),
        (4, None),
        (5, None),
        (99, None),
    ] {
        assert_eq!(member(slot).as_deref(), expected, "slot {slot}");
    }
}

/// A top-level declaration has the file's package and no class.
#[test]
fn top_level_kotlin_declarations_are_members_of_the_file() {
    let (db, id) = kotlin(concat!(
        "package p.q\n",
        "@A internal suspend fun <T : Any> T.f(x: Int): T? = null\n",
        "private const val N = 1\n",
        "var String.w: Int\n    get() = 1\n    set(v) {}\n",
        "class C\n",
        "private typealias L<E> = List<E>\n",
        "fun g() = 1\n",
    ));
    let file = vlie_salsa::Db::lookup_file(db.db(), id).expect("the file");
    let facade = vlie_declaration_index::source_facade(db.db(), file).expect("a facade");
    let view = ClassViewKey::of_file(db.db(), id);
    for (slot, expected) in [
        (
            0,
            Some("function @A:? internal p.q/<T: Any>T.f(Int x): T? [suspend]"),
        ),
        (1, Some("#1 val private final N: - = [const]")),
        (2, Some("#2 var public final String.w: Int")),
        (3, None),
        (4, Some("alias private p.q/L<E> = List<E>")),
        (5, Some("function public p.q/g(): -")),
        (6, None),
    ] {
        let found = declared_member_declaration(db.db(), view, facade, slot);
        assert_eq!(
            found
                .map(|found| declaration_text(&found).replace('!', ""))
                .as_deref(),
            expected,
            "slot {slot}"
        );
    }
}

/// An alias of a file and one of a class are found where resolution finds
/// them.
#[test]
fn a_source_alias_is_the_declaration_it_resolves_to() {
    let (db, id) = kotlin(concat!(
        "package p\n@A internal typealias M<K, V> = Map<K, List<V?>>\n",
        "typealias F = suspend String.(Int) -> Unit\n",
    ));
    for (name, expected) in [
        ("M", "alias @A:? internal p/M<K, V> = Map<K!, List<V?>!>!"),
        ("F", "alias public p/F = (suspend String!.(Int!)->Unit!)!"),
    ] {
        let alias = vlie_declarations_kotlin::package_type_alias(db.db(), id, "p", name)
            .expect("the alias");
        let found = alias_declaration(db.db(), ClassViewKey::of_file(db.db(), id), alias)
            .expect("its declaration");
        assert_eq!(alias_text(&found), expected);
    }
}

/// A type the file no longer declares has no model, and neither has one of
/// its members.
#[test]
fn a_type_nothing_declares_has_no_model() {
    let (db, id) = kotlin("package p\nclass C\nfun f() {}");
    let view = ClassViewKey::of_file(db.db(), id);
    let file = vlie_salsa::Db::lookup_file(db.db(), id).expect("the file");
    let facade = vlie_declaration_index::source_facade(db.db(), file).expect("a facade");
    for (what, type_id) in [
        ("a missing class", source_type(&db, id, "p", "D")),
        ("a missing member class", source_type(&db, id, "p", "C.D")),
        ("the facade", facade),
        ("a library class", library_type(&db, "p", "C")),
    ] {
        assert_eq!(class_declaration(db.db(), view, type_id), None, "{what}");
    }
    for (what, type_id) in [
        ("a missing class", source_type(&db, id, "p", "D")),
        ("a class without members", source_type(&db, id, "p", "C")),
        ("a library class", library_type(&db, "p", "C")),
    ] {
        assert_eq!(
            declared_member_declaration(db.db(), view, type_id, 0),
            None,
            "{what}"
        );
    }
}

/// The model of a class has what plugins and the serialization plugin add,
/// as every other reader of the class sees it.
#[test]
fn the_model_has_the_generated_members() {
    let run = plugins(
        "@p.Gen class C {}",
        [members([api::Member::Method(api::MethodOut {
            returns: prim("int"),
            is_static: true,
            ..method("made", &[ty("String")])
        })])],
    );
    let id = run.file.file_id(run.db.db());
    assert_eq!(
        class_lines(&source_class(&run.db, id, "", "C"))[1..],
        ["#0 method public open made(String a0): int [static]"]
    );

    let mut db = TestDb::new();
    db.add_kotlin("package kotlinx.serialization\nannotation class Serializable");
    let (_, id) = db.add_kotlin("@kotlinx.serialization.Serializable class C");
    db.seal_workspace();
    assert_eq!(
        class_lines(&source_class(&db, id, "", "C.Companion"))[1..],
        ["#0 method public final serializer(): kotlinx.serialization.KSerializer<C!>! [final]"]
    );
}
