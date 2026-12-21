class Runner {
    inline fun runNoinline(noinline block: () -> Unit) {
        block()
    }
}

fun f(r: Runner) {
    r.runNoinline { return }
                 // ^^^^^^ K19009
}
