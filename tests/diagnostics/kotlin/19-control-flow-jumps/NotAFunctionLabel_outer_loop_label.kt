//! verdict: kotlinc 2.4.20 reject h=e1e20a8b941f7301 NOT_A_FUNCTION_LABEL@5:13
fun b(cond: Boolean) {
    outer@ while (cond) {
        while (cond) {
            return@outer
               // ^^^^^^ K19006 outer-loop-label
        }
    }
}
