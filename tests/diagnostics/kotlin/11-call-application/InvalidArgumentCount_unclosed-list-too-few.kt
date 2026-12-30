//! at: K01001@12:35 K01001@15:31 K01001@18:20 K01001@22:10 K01001@25:23 K01001@28:27
//! verdict: kotlinc 2.4.20 reject h=59f674e0b66ca116 SYNTAX@13:1 SYNTAX@13:1 UNRESOLVED_REFERENCE@13:7 SYNTAX@13:8 ANONYMOUS_FUNCTION_WITH_NAME@16:5 SYNTAX@16:14 TOO_MANY_ARGUMENTS@18:1 ANONYMOUS_FUNCTION_WITH_NAME@18:5 NO_VALUE_FOR_PARAMETER@18:16 SYNTAX@19:1 SYNTAX@19:1 UNRESOLVED_REFERENCE@19:7 ANONYMOUS_FUNCTION_WITH_NAME@21:5 NO_VALUE_FOR_PARAMETER@22:5 SYNTAX@22:10 SYNTAX@23:2 TOO_MANY_ARGUMENTS@25:1 ANONYMOUS_FUNCTION_WITH_NAME@25:5 SYNTAX@26:1 SYNTAX@26:1 TOO_MANY_ARGUMENTS@26:1 UNRESOLVED_REFERENCE@26:7 ANONYMOUS_FUNCTION_WITH_NAME@28:5 SYNTAX@29:1
//! tests: K11002 unclosed-list-too-few
//! tests: K11002 unclosed-list-too-few-in-block
//! tests: K11002 unclosed-list-too-many
//! tests: K11002 syntax-recovery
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
