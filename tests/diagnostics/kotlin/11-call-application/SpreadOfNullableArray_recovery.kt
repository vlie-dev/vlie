//! verdict: kotlinc 2.4.20 reject h=6f4b1b8595f58cce SPREAD_OF_NULLABLE@4:26 ARGUMENT_TYPE_MISMATCH@4:27 INITIALIZER_TYPE_MISMATCH@8:20
//! tests: K11009 recovery
fun f(vararg n: Int) {}
fun g(xs: IntArray?) = f(*xs)
                       // ^^ K11009

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
