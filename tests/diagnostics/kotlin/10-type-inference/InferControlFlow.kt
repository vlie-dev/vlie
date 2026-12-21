//! expect: none
fun ifExpr(x: Boolean) = if (x) 1 else 2

fun neverThrow(): Nothing = throw Exception("!")

fun blockExpr(): Int {
    val a = 1
    val b = 2
    return a + b
}
