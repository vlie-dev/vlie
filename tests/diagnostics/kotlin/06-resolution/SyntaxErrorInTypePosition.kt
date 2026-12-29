//! at: K01010@5:24 K01030@7:34 K01053@11:5 K01052@12:1 K01033@16:1 K01010@18:1 K06001@18:29 K01027@18:33 K06001@20:22
//! verdict: kotlinc 2.4.20 reject h=539b7c0278e6cf2b SYNTAX@5:24 SYNTAX@5:24 SYNTAX@7:34 SYNTAX@7:34 SYNTAX@11:5 SYNTAX@11:5 SYNTAX@12:1 SYNTAX@12:1 SYNTAX@16:1 SYNTAX@16:1 SYNTAX@18:1 SYNTAX@18:1 SYNTAX@18:24 UNRESOLVED_REFERENCE@18:29 SYNTAX@18:34 UNRESOLVED_REFERENCE@20:22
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
