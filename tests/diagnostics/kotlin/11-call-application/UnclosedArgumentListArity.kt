//! at: K01001@8:35 K01001@11:31 K01001@14:20 K01001@18:10 K01001@21:23 K01001@24:27
//! verdict: kotlinc 2.4.20 reject h=59f674e0b66ca116 SYNTAX@9:1 SYNTAX@9:1 UNRESOLVED_REFERENCE@9:7 SYNTAX@9:8 ANONYMOUS_FUNCTION_WITH_NAME@12:5 SYNTAX@12:14 TOO_MANY_ARGUMENTS@14:1 ANONYMOUS_FUNCTION_WITH_NAME@14:5 NO_VALUE_FOR_PARAMETER@14:16 SYNTAX@15:1 SYNTAX@15:1 UNRESOLVED_REFERENCE@15:7 ANONYMOUS_FUNCTION_WITH_NAME@17:5 NO_VALUE_FOR_PARAMETER@18:5 SYNTAX@18:10 SYNTAX@19:2 TOO_MANY_ARGUMENTS@21:1 ANONYMOUS_FUNCTION_WITH_NAME@21:5 SYNTAX@22:1 SYNTAX@22:1 TOO_MANY_ARGUMENTS@22:1 UNRESOLVED_REFERENCE@22:7 ANONYMOUS_FUNCTION_WITH_NAME@24:5 SYNTAX@25:1
// A `(` or a `,` opens the place of an argument. An unclosed list counts one
// there, whatever ends it.
fun one(a: Int) = a
fun two(a: Int, b: Int) = a + b

fun placeAfterParenthesis() = one(
class A

fun placeAfterComma() = two(1,
fun next() {}

fun tooFew() = two( //~ K11002 unclosed-list-too-few
class B

fun tooFewInBlock() {
    two(1 //~ K11002 unclosed-list-too-few-in-block
}

fun tooMany() = one(1, //~ K11002 unclosed-list-too-many
class C

fun placeAtTheEnd() = one(
