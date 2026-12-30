//! verdict: kotlinc 2.5.0 reject h=aab19bd0f2b07700 RETURN_NOT_ALLOWED@9:21
class Runner {
    inline fun runNoinline(noinline block: () -> Unit) {
        block()
    }
}

fun f(r: Runner) {
    r.runNoinline { return }
                 // ^^^^^^ K19009 noinline-parameter
}
