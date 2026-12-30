//! verdict: kotlinc 2.4.20 reject h=803d88582ccdde07 NOT_A_FUNCTION_LABEL@4:19
fun c(cond: Boolean) {
    loop@ while (cond) {
        val g = { return@loop }
                     // ^^^^^ K19006 loop-label-across-lambda
    }
}
