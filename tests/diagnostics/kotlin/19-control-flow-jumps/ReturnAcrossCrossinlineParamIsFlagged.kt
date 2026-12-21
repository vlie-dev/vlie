class Runner {
    inline fun runCrossinline(crossinline block: () -> Unit) {
        block()
    }
}

fun f(r: Runner) {
    r.runCrossinline { return }
                    // ^^^^^^ K19009
}
