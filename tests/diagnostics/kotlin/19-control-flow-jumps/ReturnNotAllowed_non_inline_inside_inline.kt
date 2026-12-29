//! verdict: kotlinc 2.4.20 reject h=0a075753c2ff638f RETURN_NOT_ALLOWED@13:36
class Runner {
    inline fun runInline(block: () -> Unit) {
        block()
    }

    fun runNonInline(block: () -> Unit) {
        block()
    }
}

fun f(r: Runner) {
    r.runInline { r.runNonInline { return } }
                                // ^^^^^^ K19009 non-inline-inside-inline
}
