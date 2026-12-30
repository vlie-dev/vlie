//! verdict: kotlinc 2.5.0 reject h=9bb59089452e4899 RETURN_NOT_ALLOWED@9:22
class Runner {
    fun runNonInline(block: () -> Unit) {
        block()
    }
}

fun f(r: Runner) {
    r.runNonInline { return }
                  // ^^^^^^ K19009 non-inline-function
}
