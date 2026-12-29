//! tests: K10003 nullable-any-bound-has-no-information
//! verdict: kotlinc 2.4.20 reject h=f57f3efbd701f01a CANNOT_INFER_PARAMETER_TYPE@6:13
fun <T : Any?> pickAny(): T = TODO()

fun useIt() {
    val x = pickAny()
         // ^^^^^^^^^ K10003
}
