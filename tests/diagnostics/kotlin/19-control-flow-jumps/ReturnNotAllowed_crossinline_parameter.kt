//! verdict: kotlinc 2.4.20 reject h=457f7c5374b80272 RETURN_NOT_ALLOWED@9:24
class Runner {
    inline fun runCrossinline(crossinline block: () -> Unit) {
        block()
    }
}

fun f(r: Runner) {
    r.runCrossinline { return }
                    // ^^^^^^ K19009 crossinline-parameter
}
