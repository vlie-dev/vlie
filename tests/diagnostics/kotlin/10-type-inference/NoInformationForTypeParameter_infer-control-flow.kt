//! verdict: kotlinc 2.4.20 accept h=9fe74df0c3ace500
//! tests: K10003 infer-control-flow
//! expect: none
fun ifExpr(x: Boolean) = if (x) 1 else 2

fun neverThrow(): Nothing = throw Exception("!")

fun blockExpr(): Int {
    val a = 1
    val b = 2
    return a + b
}
