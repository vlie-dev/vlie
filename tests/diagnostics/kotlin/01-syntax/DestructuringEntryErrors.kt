//! tests: K01035 code-after-the-fault
//! verdict: kotlinc 2.4.20 reject h=5a3534e18ad8d663 SYNTAX@7:10 SYNTAX@8:15 SYNTAX@9:15 SYNTAX@10:13 SYNTAX@13:11 SYNTAX@14:16 SYNTAX@15:16 SYNTAX@16:14 SYNTAX@18:15 SYNTAX@19:30 SYNTAX@20:31 SYNTAX@21:21
// A declaration, a `for` header and a lambda parameter reject the same entries.
annotation class Mark

fun declarations(pair: Pair<Int, Int>) {
    val () = pair //~ K01035 no-entry-in-declaration
    val (@Mark) = pair //~ K01035 annotation-only
    val (@Mark, a) = pair //~ K01035 annotation-before-comma
    val (b, 1) = pair //~ K01035 literal-entry
}
fun loops(pairs: List<Pair<Int, Int>>) {
    for (() in pairs) {} //~ K01035 no-entry-in-loop
    for ((@Mark) in pairs) {} //~ K01035 annotation-only-in-loop
    for ((@Mark, a) in pairs) {} //~ K01035 annotation-before-comma-in-loop
    for ((b, 1) in pairs) {} //~ K01035 literal-entry-in-loop
}
val none = { (): Pair<Int, Int> -> 1 } //~ K01035 no-entry-in-lambda
val onlyAnnotation = { (@Mark): Pair<Int, Int> -> 1 } //~ K01035 annotation-only-in-lambda
val annotationFirst = { (@Mark, a): Pair<Int, Int> -> 1 } //~ K01035 annotation-before-comma-in-lambda
val literal = { (b, 1): Pair<Int, Int> -> 1 } //~ K01035 literal-entry-in-lambda
fun after() {}
