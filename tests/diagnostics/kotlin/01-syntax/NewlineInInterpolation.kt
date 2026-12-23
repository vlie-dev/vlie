//! verdict: kotlinc 2.4.20 reject h=c3c4fa98c61cda32 SYNTAX@3:41 SYNTAX@6:12
// A newline in `${ }` ends the expression as it does in a function body.
fun f(a: Int, b: Int): String = "sum ${a
    + b} and ${a //~ K01037
    .toString()
    .length
    - b}" //~ K01037

fun inParentheses(a: Int, b: Int): String = ("sum ${a
    + b}")
