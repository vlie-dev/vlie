//! verdict: kotlinc 2.4.20 reject h=c150434112bc97ba CANNOT_INFER_PARAMETER_TYPE@6:13
//! tests: K10003 unconstrained-result
fun <T> pick(): T = TODO()

fun useIt() {
    val x = pick()
         // ^^^^^^ K10003
}
