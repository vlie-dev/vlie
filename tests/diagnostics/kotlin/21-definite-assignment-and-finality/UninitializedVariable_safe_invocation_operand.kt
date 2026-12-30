//! verdict: kotlinc 2.4.20 reject h=bd9555f253f54410 UNINITIALIZED_VARIABLE@5:9 UNINITIALIZED_VARIABLE@10:12
// `x?.(f)(n)` calls the value `f`, so it reads `f` and each argument.
fun function(x: String?) {
    val f: String.() -> Unit
    x?.(f)() //~ K21001 safe-invocation-operand
}

fun argument(x: String?, f: String.(Int) -> Unit) {
    val n: Int
    x?.(f)(n) //~ K21001 safe-invocation-operand
}

fun assigned(x: String?) {
    val f: String.(Int) -> Unit
    val n: Int
    f = { println(this) }
    n = 1
    x?.(f)(n)
}
