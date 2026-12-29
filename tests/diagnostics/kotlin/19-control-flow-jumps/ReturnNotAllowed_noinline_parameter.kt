//! verdict: kotlinc 2.4.20 reject h=aab19bd0f2b07700 NOTHING_TO_INLINE@3:5 RETURN_NOT_ALLOWED@9:21
class Runner {
    inline fun runNoinline(noinline block: () -> Unit) {
        block()
    }
}

fun f(r: Runner) {
    r.runNoinline { return }
                 // ^^^^^^ K19009 noinline-parameter
}
