//! tests: K01061 code-after-the-fault
//! tests: K01062 code-after-the-fault
//! verdict: kotlinc 2.4.20 reject h=28d0be28940169ba EXPRESSION_EXPECTED@5:26 ILLEGAL_SELECTOR@5:26 VARIABLE_WITH_NO_TYPE_NO_INITIALIZER@5:26 SYNTAX@5:29 EXPRESSION_EXPECTED@6:22 ILLEGAL_SELECTOR@6:22 SYNTAX@6:27 SYNTAX@7:26 EXPRESSION_EXPECTED@8:24 ILLEGAL_SELECTOR@8:24 VARIABLE_WITH_NO_TYPE_NO_INITIALIZER@8:24 SYNTAX@8:27 SYNTAX@9:25 UNRESOLVED_REFERENCE@13:5 SYNTAX@13:12 SYNTAX@16:31
// A keyword after a dot is a member name only where it starts an expression.
fun property(a: Any) { a.val } //~ K01061 property
fun type(a: Any) { a.class } //~ K01061 type
fun operator(a: Any) { a.in } //~ K01061 operator
fun safe(a: Any?) { a?.val } //~ K01062 safe
fun nothing(a: Any) { a. } //~ K01061 nothing
class Members {
    val first = 1
    val second = first. //~ K01061 declaration-on-next-line
    private val third = 1
    val fourth = third
}
fun nextStatement(a: Any) { a. //~ K01061 statement-on-next-line
    val x = 1
    println(x)
}
fun after() {}
