//! verdict: kotlinc 2.4.20 reject h=50255cda4ddd4402 SYNTAX@2:25 INITIALIZER_TYPE_MISMATCH@5:26
fun f() { val a = (1 + 2 }
//~^ K01001 parenthesized-expression

fun after() { val x: Int = "" }
//~^ K08001
