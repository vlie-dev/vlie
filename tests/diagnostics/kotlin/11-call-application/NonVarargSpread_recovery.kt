//! verdict: kotlinc 2.4.20 reject h=28a7f29591d52adf NON_VARARG_SPREAD@4:25 ARGUMENT_TYPE_MISMATCH@4:26 INITIALIZER_TYPE_MISMATCH@8:20
//! tests: K11008 recovery
fun f(n: Int) {}
fun g(xs: IntArray) = f(*xs)
                     // ^^^ K11008

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
