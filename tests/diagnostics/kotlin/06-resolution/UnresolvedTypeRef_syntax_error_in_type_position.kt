//! tests: K06001 syntax-error-in-type-position
//! at: K01010@6:24 K01030@8:34 K01053@12:5 K01052@13:1 K01033@17:1 K01010@19:1 K06001@19:29 K01027@19:33 K06001@21:22
//! verdict: kotlinc 2.4.20 reject h=539b7c0278e6cf2b SYNTAX@6:24 SYNTAX@6:24 SYNTAX@8:34 SYNTAX@8:34 SYNTAX@12:5 SYNTAX@12:5 SYNTAX@13:1 SYNTAX@13:1 SYNTAX@17:1 SYNTAX@17:1 SYNTAX@19:1 SYNTAX@19:1 SYNTAX@19:24 UNRESOLVED_REFERENCE@19:29 SYNTAX@19:34 UNRESOLVED_REFERENCE@21:22
// A type the parser had to make up resolves to nothing and is reported once,
// as the syntax error. A type written in full is still looked up.
fun missingType(value: ) {}

fun missingArgument(values: List<>) {}

fun missingBound(value: Any) {
    val cast = value as
    val check = value is
}

class Child :

typealias Alias =

fun trailingDot(value: java.util.) {}

fun unrelated(value: Missing) {}
