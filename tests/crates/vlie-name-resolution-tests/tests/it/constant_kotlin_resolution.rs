// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which declaration a name in a Kotlin constant expression means: another
//! constant, a built-in type or an intrinsic of the standard library, or a
//! declaration of the same name that takes its place.

use vlie_type_model::constant::Constant as C;

use crate::constant_probe::{Kotlin, character, string};

/// A file with `header` above its constants, at the version whose intrinsics
/// are all on.
fn under(header: &str) -> Kotlin<'_> {
    Kotlin {
        header,
        ..Kotlin::default()
    }
}

/// Files in which each of `declarations` names something the `header` decides.
pub(super) fn assert_under(cases: &[(&str, &str, Option<C>)]) {
    for (header, declaration, expected) in cases {
        let value = under(header).stored(&[declaration]).remove(0);
        assert_eq!(value, *expected, "{header}\nconst val{declaration}");
    }
}

/// A constant reads others by simple and by qualified name: of its file, of
/// objects and companion objects, and through imports and their aliases.
#[test]
fn a_constant_reads_others_by_every_name_they_have() {
    let kotlin = Kotlin {
        header:
            "import lib.FAR\nimport lib.FAR as AWAY\nimport lib.Box as Crate
            import lib.Box.Companion.IN_COMPANION\nimport lib.Single.IN_SINGLE
            const val TOP = 1
            object O { const val IN_OBJECT = TOP + 1; object Deep { const val X = IN_OBJECT + 1 } }",
        sources: &["package lib
            const val FAR = 10
            const val UNIMPORTED = 11
            private const val PRIVATE = 12
            val plain = 13
            class Box { companion object { const val IN_COMPANION = 20 } }
            object Single { const val IN_SINGLE = 30; const val name = \"n\" }
            interface Face { companion object { const val IN_FACE = 40 } }
            class Sub : Face"],
        ..Kotlin::default()
    };
    kotlin.assert_stored(&[
        (" = TOP", C::Int(1)),
        (" = O.IN_OBJECT", C::Int(2)),
        (" = O.Deep.X", C::Int(3)),
        (" = FAR + 1", C::Int(11)),
        (" = AWAY", C::Int(10)),
        (" = lib.FAR", C::Int(10)),
        (" = lib.UNIMPORTED", C::Int(11)),
        (" = Crate.IN_COMPANION", C::Int(20)),
        (" = Crate.Companion.IN_COMPANION", C::Int(20)),
        (" = lib.Box.IN_COMPANION", C::Int(20)),
        (" = IN_COMPANION", C::Int(20)),
        (" = IN_SINGLE", C::Int(30)),
        (" = lib.Single.name", string("n")),
        (" = lib.Face.IN_FACE", C::Int(40)),
        (" = \"${FAR}${TOP}\"", string("101")),
    ]);
    kotlin.assert_not_stored(&[
        " = UNIMPORTED",
        " = Box.IN_COMPANION",
        " = lib.Sub.IN_FACE",
        " = O.missing",
        " = lib.missing",
        " = lib.PRIVATE",
        " = lib.plain",
    ]);
    // A declaration goes before a package of its name.
    for header in [
        "object lib",
        "class lib { companion object }",
        "val lib = 1",
    ] {
        let hidden = Kotlin { header, ..kotlin };
        assert_eq!(hidden.stored(&[" = lib.FAR"]), [None], "{header}");
    }
    // A star import takes the members of no object.
    let of_object = Kotlin {
        header: "import lib.Single.*",
        ..kotlin
    };
    of_object.assert_not_stored(&[" = IN_SINGLE"]);
}

/// Only a `const val` with an initializer is a constant.
#[test]
fn a_property_that_is_not_const_has_no_value() {
    let kotlin = under(
        "val plain = 1\nvar variable = 1\nval computed get() = 1\nval lazy by lazy { 1 }
         fun function() = 1\nclass Plain(val x: Int)\nconst val noInitializer: Int
         const val written: Missing = 1",
    );
    kotlin.assert_not_stored(&[
        " = plain",
        " = variable",
        " = computed",
        " = lazy",
        " = function()",
        " = Plain(1).x",
        " = Plain",
        " = noInitializer",
        " = written",
    ]);
}

/// Constants that read each other have no value, whichever is asked for
/// first, and one that reads them has none.
#[test]
fn a_loop_of_constants_has_no_value_from_any_entry() {
    let declarations = [" = v1 + 1", " = O.A + 1", " = v0", " = v3", " = 1"];
    let kotlin = under("object O { const val A = v0 + 1 }");
    assert_eq!(
        kotlin.stored(&declarations),
        [None, None, None, None, Some(C::Int(1))]
    );
    let reversed = under("object O { const val A = v1 + 1 }");
    assert_eq!(reversed.stored(&[" = O.A", " = v0 + 1"]), [None, None]);
}

/// Kotlin reads the constant fields of Java sources: `static` ones of the
/// class, in the type Java declares them with.
#[test]
fn a_constant_reads_java_fields() {
    let kotlin = Kotlin {
        header: "import j.Fields.STATIC",
        java: &[
            "package j; public class Fields {
                public static final int STATIC = 5;
                public static final String TEXT = \"t\" + STATIC;
                public static final byte SMALL = 1;
                public final int instance = 6;
                public static int mutable = 7;
                public static final Integer BOXED = 8;
                public static final int CALL = Integer.parseInt(\"1\");
            }",
            "package j; public interface Face { int A = 9; }",
            "package j; public class Loop { public static final int A = ConstantsKt.B; }",
        ],
        ..Kotlin::default()
    };
    kotlin.assert_stored(&[
        (" = STATIC + 1", C::Int(6)),
        (" = j.Fields.TEXT", string("t5")),
        (" = j.Fields.SMALL", C::Byte(1)),
        (" = j.Face.A", C::Int(9)),
        (": Int = STATIC", C::Int(5)),
    ]);
    kotlin.assert_not_stored(&[
        " = j.Fields.instance",
        " = j.Fields.mutable",
        " = j.Fields.BOXED",
        " = j.Fields.CALL",
        ": Long = STATIC",
    ]);
}

/// A declaration of the name of a built-in type takes its place, and the
/// qualified name still means the built-in one unless its package is hidden
/// too.
#[test]
fn a_declaration_hides_a_built_in_type() {
    let max = || Some(C::Int(i32::MAX));
    assert_under(&[
        ("", " = Int.MAX_VALUE", max()),
        ("", " = Int.Companion.MAX_VALUE", max()),
        ("typealias I = Int", " = I.MAX_VALUE", max()),
        ("import kotlin.Int as I", " = I.MAX_VALUE", max()),
        ("class Int", " = Int.MAX_VALUE", None),
        ("class Int", " = kotlin.Int.MAX_VALUE", max()),
        ("class Int", ": Int = 1", None),
        ("class Int", ": kotlin.Int = 1", Some(C::Int(1))),
        ("", " = kotlin.Int.Companion.MAX_VALUE", max()),
        (
            "class Int { companion object }",
            " = Int.Companion.MAX_VALUE",
            None,
        ),
        (
            "object O { class Int\nconst val X: Int = 1 }",
            " = O.X",
            None,
        ),
        (
            "object O { class Int\nconst val X = 1 as Int }",
            " = O.X",
            None,
        ),
        (
            "object O { class Int\nconst val X = Int.MAX_VALUE }",
            " = O.X",
            None,
        ),
        (
            "object O { class Int\nconst val X: kotlin.Int = 1 }",
            " = O.X",
            Some(C::Int(1)),
        ),
        (
            "object Int { const val MAX_VALUE = 4 }",
            " = Int.MAX_VALUE",
            Some(C::Int(4)),
        ),
        (
            "object kotlin { object Int { const val MAX_VALUE = 4 } }",
            " = kotlin.Int.MAX_VALUE",
            Some(C::Int(4)),
        ),
        ("", " = other.Int.MAX_VALUE", None),
        ("", " = kotlin.Missing.MAX_VALUE", None),
        ("val Int = 1", " = Int.MAX_VALUE", None),
    ]);
}

/// `kotlin.Char(Int)` is a function: a typealias of the class is none of its
/// names, an import alias is, and a function or a constructor that takes the
/// call in a nearer scope goes before it. An `Int` literal is a `Long` to a
/// function that needs one.
#[test]
fn char_of_a_code_is_the_function_of_kotlin() {
    let a = || Some(character('A'));
    assert_under(&[
        ("", " = Char(65)", a()),
        ("", " = Char(code = 65)", a()),
        ("", " = kotlin.Char(65)", a()),
        ("", " = Char(64 + 1)", a()),
        ("", " = Char(65L)", None),
        ("", " = Char(65.toShort())", None),
        ("", " = Char(65u)", None),
        ("", " = Char('a')", None),
        ("", " = Char()", None),
        ("", " = Char(65, 66)", None),
        ("", " = Int(65)", None),
        ("", " = kotlin.Int(65)", None),
        ("", " = other.Char(65)", None),
        ("", " = Int.Char(65)", None),
        ("typealias CA = Char", " = CA(65)", None),
        ("import kotlin.Char as Ch", " = Ch(65)", a()),
        ("import kotlin.Char as Ch", " = Char(65)", None),
        (
            "import kotlin.Char as Ch\nimport kotlin.Char",
            " = Char(65)",
            a(),
        ),
        ("import kotlin.Int as Char", " = Char(65)", a()),
        ("fun Char(x: Int) = 'x'", " = Char(65)", None),
        ("fun Char(x: String) = 'x'", " = Char(65)", a()),
        ("fun Char(x: Int, y: Int) = 'x'", " = Char(65)", a()),
        ("fun Char(x: Int, y: Int = 1) = 'x'", " = Char(65)", None),
        ("fun Char() = 'x'", " = Char(65)", a()),
        ("fun Int.Char(x: Int) = 'x'", " = Char(65)", a()),
        ("fun Char(x: Long) = 'x'", " = Char(65)", None),
        ("fun Char(x: Any) = 'x'", " = Char(65)", None),
        ("fun <T> Char(x: T) = 'x'", " = Char(65)", None),
        ("fun Char(vararg x: Int) = 'x'", " = Char(65)", None),
        (
            "import kotlin.Char\nfun Char(x: Int) = 'x'",
            " = Char(65)",
            a(),
        ),
        ("val Char: Int = 1", " = Char(65)", a()),
        ("val Char = { x: Int -> 'x' }", " = Char(65)", None),
        ("class Char(val x: Int)", " = Char(65)", None),
        ("class Char { constructor(x: Int) }", " = Char(65)", None),
        ("class Char", " = Char(65)", a()),
        ("class Char(x: String)", " = Char(65)", a()),
        ("class Char private constructor(x: Int)", " = Char(65)", a()),
        ("typealias Char = B\nclass B(x: Int)", " = Char(65)", None),
        (
            "object kotlin { fun Char(x: Int) = 'x' }",
            " = kotlin.Char(65)",
            None,
        ),
        ("val kotlin = 1", " = kotlin.Char(65)", None),
    ]);
}

/// A `Char` function another package declares goes before the built-in one
/// where the file imports it.
#[test]
fn an_imported_function_goes_before_a_built_in_one() {
    let sources = &["package other
        fun Char(x: Int): kotlin.Char = 'x'
        fun String.trim(): String = this
        fun String.lowercase(x: Int): String = this"];
    for (header, declaration, expected) in [
        ("import other.Char", " = Char(65)", None),
        ("import other.trim", " = \" a \".trim()", None),
        (
            "import other.trim as cut",
            " = \" a \".trim()",
            Some(string("a")),
        ),
        ("import other.trim as cut", " = \" a \".cut()", None),
        ("import other.*", " = \" a \".trim()", None),
        (
            "import other.lowercase",
            " = \"A\".lowercase()",
            Some(string("a")),
        ),
        (
            "import other.lowercase\nimport kotlin.text.lowercase",
            " = \"A\".lowercase()",
            Some(string("a")),
        ),
        (
            "import kotlin.text.lowercase\nimport other.lowercase",
            " = \"A\".lowercase()",
            Some(string("a")),
        ),
    ] {
        let kotlin = Kotlin {
            header,
            sources,
            ..Kotlin::default()
        };
        let value = kotlin.stored(&[declaration]).remove(0);
        assert_eq!(value, expected, "{header}\nconst val{declaration}");
    }
}

/// An extension of the standard library keeps its place against one that
/// cannot take the call: by its receiver, or by the arguments it needs.
#[test]
fn an_extension_that_cannot_take_the_call_hides_no_intrinsic() {
    let upper = || Some(string("A"));
    assert_under(&[
        ("", " = \"a\".uppercase()", upper()),
        (
            "fun String.uppercase() = \"x\"",
            " = \"a\".uppercase()",
            None,
        ),
        ("fun Any.uppercase() = \"x\"", " = \"a\".uppercase()", None),
        (
            "fun String?.uppercase() = \"x\"",
            " = \"a\".uppercase()",
            None,
        ),
        (
            "fun <T> T.uppercase() = \"x\"",
            " = \"a\".uppercase()",
            None,
        ),
        (
            "fun Int.uppercase() = \"x\"",
            " = \"a\".uppercase()",
            upper(),
        ),
        (
            "fun String.uppercase(x: Int) = \"x\"",
            " = \"a\".uppercase()",
            upper(),
        ),
        (
            "fun String.uppercase(x: Int = 1) = \"x\"",
            " = \"a\".uppercase()",
            None,
        ),
        (
            "fun String.uppercase(vararg x: Int) = \"x\"",
            " = \"a\".uppercase()",
            None,
        ),
        ("fun uppercase() = \"x\"", " = \"a\".uppercase()", upper()),
        ("fun Int.floorDiv(x: Int) = 9", " = 7.floorDiv(2)", None),
        ("fun Int.floorDiv(x: Long) = 9", " = 7.floorDiv(2)", None),
        (
            "fun Int.floorDiv(x: Long) = 9",
            " = 7.floorDiv(Int.SIZE_BYTES)",
            Some(C::Int(1)),
        ),
        (
            "fun Int.floorDiv(x: String) = 9",
            " = 7.floorDiv(2)",
            Some(C::Int(3)),
        ),
        (
            "import kotlin.text.uppercase\nfun String.uppercase() = \"x\"",
            " = \"a\".uppercase()",
            upper(),
        ),
        (
            "fun Long.floorDiv(x: Int) = 9",
            " = 7.floorDiv(2)",
            Some(C::Int(3)),
        ),
        (
            "fun Int.floorDiv() = 9",
            " = 7.floorDiv(2)",
            Some(C::Int(3)),
        ),
        ("fun Double.mod(x: Double) = 9.0", " = 7.5.mod(2.0)", None),
        (
            "fun Double.mod(x: Float) = 9.0",
            " = 7.5.mod(2.0)",
            Some(C::Double(1.5)),
        ),
    ]);
}

/// An extension takes the types its receiver and its parameters inherit
/// from, and those a type parameter is bounded by.
#[test]
fn an_extension_takes_what_its_types_inherit_from() {
    let upper = " = \"a\".uppercase()";
    let margin = " = \"#a\".trimMargin(\"#\")";
    let floor = " = 7.floorDiv(2)";
    assert_under(&[
        ("fun CharSequence.uppercase() = \"x\"", upper, None),
        ("fun Comparable<String>.uppercase() = \"x\"", upper, None),
        ("fun Number.uppercase() = \"x\"", upper, Some(string("A"))),
        (
            "class Box\nfun Box.uppercase() = \"x\"",
            upper,
            Some(string("A")),
        ),
        (
            "fun (() -> Int).uppercase() = \"x\"",
            upper,
            Some(string("A")),
        ),
        (
            "fun Array<String>.uppercase() = \"x\"",
            upper,
            Some(string("A")),
        ),
        ("fun String.trimMargin(x: Any) = \"x\"", margin, None),
        (
            "fun String.trimMargin(x: CharSequence, y: Int = 1) = \"x\"",
            margin,
            None,
        ),
        (
            "fun String.trimMargin(x: Number) = \"x\"",
            margin,
            Some(string("a")),
        ),
        ("fun String.trimMargin() = \"x\"", margin, Some(string("a"))),
        ("fun <T : Number> T.floorDiv(x: T) = 9", floor, None),
        ("fun <T : Comparable<T>> T.floorDiv(x: T) = 9", floor, None),
        (
            "fun <T : CharSequence> T.floorDiv(x: Int) = 9",
            floor,
            Some(C::Int(3)),
        ),
        ("fun <A : Number, B : A> B.floorDiv(x: A) = 9", floor, None),
        (
            "fun <A : CharSequence, B : A> B.floorDiv(x: Int) = 9",
            floor,
            Some(C::Int(3)),
        ),
        ("fun Number.floorDiv(x: Number) = 9", floor, None),
        ("fun Int.floorDiv(x: Byte) = 9", floor, None),
        (
            "fun Int.floorDiv(x: Byte) = 9",
            " = 7.floorDiv(300)",
            Some(C::Int(0)),
        ),
        (
            "fun Int.floorDiv(x: Byte) = 9",
            " = 7.floorDiv(1 + 1)",
            Some(C::Int(3)),
        ),
        (
            "fun Int.floorDiv(x: Long) = 9",
            " = 7.floorDiv(1 + 1)",
            None,
        ),
    ]);
}

/// A declaration for other callers hides nothing: one that is hidden itself,
/// and one that needs a context a constant has none of.
#[test]
fn an_extension_that_is_out_of_reach_hides_no_intrinsic() {
    let upper = " = \"a\".uppercase()";
    assert_under(&[
        (
            "@Deprecated(\"\", level = DeprecationLevel.HIDDEN) fun String.uppercase() = \"x\"",
            upper,
            Some(string("A")),
        ),
        (
            "context(s: String) fun String.uppercase() = \"x\"",
            upper,
            Some(string("A")),
        ),
        (
            "class Box { fun String.uppercase() = \"x\" }",
            upper,
            Some(string("A")),
        ),
    ]);
}

/// An import of a declaration no source or library has may take the call, so
/// the call has no value.
#[test]
fn an_import_that_resolves_to_nothing_hides_an_intrinsic() {
    assert_under(&[
        ("import missing.uppercase", " = \"a\".uppercase()", None),
        ("import missing.Char", " = Char(65)", None),
        (
            "import missing.lowercase",
            " = \"a\".uppercase()",
            Some(string("A")),
        ),
    ]);
}

/// The extensions of the scope around a constant go before imported ones.
#[test]
fn an_extension_of_the_enclosing_object_hides_an_intrinsic() {
    let value = |body: &str| {
        under(&format!(
            "object O {{ {body}\nconst val X = \"a\".uppercase() }}"
        ))
        .stored(&[" = O.X"])
        .remove(0)
    };
    assert_eq!(value(""), Some(string("A")));
    assert_eq!(value("fun String.uppercase() = \"x\""), None);
    assert_eq!(value("fun Int.uppercase() = \"x\""), Some(string("A")));
    assert_eq!(value("fun uppercase() = \"x\""), Some(string("A")));
}

/// An import alias of a standard extension is a name of it, and the import
/// that renames it takes its own name away.
#[test]
fn an_import_alias_names_a_standard_extension() {
    assert_under(&[
        (
            "import kotlin.text.uppercase as up",
            " = \"a\".up()",
            Some(string("A")),
        ),
        (
            "import kotlin.text.uppercase as up",
            " = \"a\".uppercase()",
            None,
        ),
        (
            "import kotlin.text.uppercase as up\nimport kotlin.text.*",
            " = \"a\".uppercase()",
            None,
        ),
        (
            "import kotlin.text.uppercase as up\nimport kotlin.text.uppercase",
            " = \"a\".uppercase()",
            Some(string("A")),
        ),
        (
            "import kotlin.text.uppercase as lowercase",
            " = \"aB\".lowercase()",
            Some(string("AB")),
        ),
        (
            "import kotlin.text.trimMargin as cut",
            " = \"#a\".cut(\"#\")",
            Some(string("a")),
        ),
        (
            "import kotlin.mod as rest",
            " = (-7).rest(3)",
            Some(C::Int(2)),
        ),
        ("import kotlin.mod as rest", " = (-7).mod(3)", None),
        ("import kotlin.missing as up", " = \"a\".up()", None),
        ("import kotlin.text.reversed as up", " = \"a\".up()", None),
    ]);
}

/// The bitwise extensions of `kotlin.experimental` are imported by nothing
/// but the file itself, and are infix.
#[test]
fn experimental_bitwise_extensions_need_their_import() {
    let star = "import kotlin.experimental.*";
    assert_under(&[
        ("", " = 5.toByte() and 3.toByte()", None),
        (star, " = 5.toByte() and 3.toByte()", Some(C::Byte(1))),
        (star, " = 5.toShort() or 3.toShort()", Some(C::Short(7))),
        (star, " = 5.toByte().inv()", Some(C::Byte(-6))),
        (star, " = 5.toByte() and 3.toShort()", None),
        (star, " = 5.toByte() and 3", Some(C::Byte(1))),
        (star, " = 5.toByte() and -3", Some(C::Byte(5))),
        (star, " = 5.toByte() and (1 + 2)", None),
        (star, " = 5.toByte() and 300", None),
        (star, " = 5.toByte() and Int.SIZE_BYTES", None),
        (star, " = 5.toByte().floorDiv(2.toByte())", Some(C::Int(2))),
        (
            "import kotlin.experimental.inv as flip",
            " = 5.toByte().flip()",
            Some(C::Byte(-6)),
        ),
        (
            "import kotlin.experimental.xor",
            " = 5.toByte() xor 3.toByte()",
            Some(C::Byte(6)),
        ),
        (
            "import kotlin.experimental.xor",
            " = 5.toByte() and 3.toByte()",
            None,
        ),
        (
            "package kotlin.experimental",
            " = 5.toByte() and 3.toByte()",
            Some(C::Byte(1)),
        ),
    ]);
}

/// `name` of an enum constant is its declared name, however the constant is
/// reached (the name an alias gives it is the file's own).
#[test]
fn an_enum_constant_has_its_declared_name() {
    let kotlin = Kotlin {
        header: "import lib.E.TWO\nimport lib.E.TWO as DEUX\nimport lib.E as En\nimport lib.E
            typealias Alias = E
            object Holder { const val name = \"held\" }
            val variable = E.ONE",
        sources: &["package lib\nenum class E(val label: String) { ONE(\"1\"), TWO(\"2\") }"],
        ..Kotlin::default()
    };
    kotlin.assert_stored(&[
        (" = E.ONE.name", string("ONE")),
        (" = lib.E.ONE.name", string("ONE")),
        (" = En.ONE.name", string("ONE")),
        (" = Alias.ONE.name", string("ONE")),
        (" = TWO.name", string("TWO")),
        (" = DEUX.name", string("TWO")),
        (" = E.ONE.name.length", C::Int(3)),
        (" = Holder.name", string("held")),
    ]);
    kotlin.assert_not_stored(&[
        " = E.ONE.label",
        " = E.ONE.ordinal",
        " = E.ONE",
        " = E.THREE.name",
        " = variable.name",
        " = E.name",
        " = missing.name",
        " = 1.name",
    ]);
}

/// A field named `name` that Kotlin can read from a Java enum constant goes
/// before `Enum.name`. A private one can't be read, and a `static` one isn't
/// read from a value.
#[test]
fn a_java_enum_hides_its_name_only_with_a_visible_instance_field() {
    let kotlin = Kotlin {
        java: &[
            "public enum Visible { A; public final String name = \"x\"; }",
            "public enum Private { A; private final String name = \"x\"; }",
            "public enum Static { A; public static final String name = \"x\"; }",
            "public enum Getter { A; public String getName() { return \"x\"; } }",
            "public enum Plain { A; }",
        ],
        ..Kotlin::default()
    };
    kotlin.assert_stored(&[
        (" = Private.A.name", string("A")),
        (" = Static.A.name", string("A")),
        (" = Getter.A.name", string("A")),
        (" = Plain.A.name", string("A")),
    ]);
    kotlin.assert_not_stored(&[" = Visible.A.name"]);
}

const CALLABLES: &str = "import lib.FAR as bar\nimport lib.run as go
    typealias BA = Box
    class Box(val value: Int) { fun open() {}\nfun dup() {}\nfun dup(x: Int) {}
        class In { fun g() {} }
        companion object { fun cf() {}\nval cp = 1 } }
    open class Base { fun inherited() {}\nfun twice() {} }
    class Sub : Base() { fun twice(x: Int) {} }
    class Hidden { private fun secret() {} }
    enum class E { A }
    object Obj { fun f() {}
        const val OWN = this::f.name
        const val UNQUALIFIED = ::f.name }
    class WithCompanion { companion object { fun f() {}\nconst val OWN = this::f.name } }
    val top = 1\nconst val constant = 1
    fun f() {}\nfun Two() {}\nfun Two(x: Int) {}
    fun Box.ext() {}\nval Box.extp get() = 1\nfun Box.open(x: Int) {}
    fun Int.onInt() {}\nfun String?.onNullable() {}
    val box = Box(1)";

/// `name` of a callable reference is the name of the one callable it means,
/// however the reference reaches it, and `<init>` for a constructor.
#[test]
fn a_callable_reference_has_the_name_of_its_callable() {
    let kotlin = Kotlin {
        header: CALLABLES,
        sources: &["package lib\nconst val FAR = 1\nfun run() {}"],
        ..Kotlin::default()
    };
    kotlin.assert_stored(&[
        (" = ::f.name", string("f")),
        (" = (::f).name", string("f")),
        (" = ::top.name", string("top")),
        (" = ::constant.name", string("constant")),
        (" = ::bar.name", string("FAR")),
        (" = ::go.name", string("run")),
        (" = ::Box.name", string("<init>")),
        (" = ::BA.name", string("<init>")),
        (" = Box::value.name", string("value")),
        (" = BA::value.name", string("value")),
        (" = Box::open.name", string("open")),
        (" = Box::ext.name", string("ext")),
        (" = Box::extp.name", string("extp")),
        (" = Box.In::g.name", string("g")),
        (" = Box.Companion::cf.name", string("cf")),
        (" = Box::cf.name", string("cf")),
        (" = Sub::inherited.name", string("inherited")),
        (" = Obj::f.name", string("f")),
        (" = Obj.OWN", string("f")),
        (" = Obj.UNQUALIFIED", string("f")),
        (" = WithCompanion.OWN", string("f")),
        (" = 1::onInt.name", string("onInt")),
        (" = \"a\"::onNullable.name", string("onNullable")),
        (" = String?::onNullable.name", string("onNullable")),
        (" = ::f.name.length", C::Int(1)),
    ]);
}

/// A reference to no callable, or to several, and one bound to a value that
/// isn't constant has no constant name.
#[test]
fn an_ambiguous_or_unresolved_reference_has_no_name() {
    let kotlin = Kotlin {
        header: CALLABLES,
        sources: &["package lib\nconst val FAR = 1\nfun run() {}"],
        ..Kotlin::default()
    };
    kotlin.assert_not_stored(&[
        " = ::Two.name",
        " = Box::dup.name",
        " = Sub::twice.name",
        " = ::missing.name",
        " = Box::missing.name",
        " = Missing::f.name",
        " = Hidden::secret.name",
        " = box::open.name",
        " = Box(1)::open.name",
        " = 1::missing.name",
        " = 1::ext.name",
        " = ::f.missing",
        " = ::f",
    ]);
}
