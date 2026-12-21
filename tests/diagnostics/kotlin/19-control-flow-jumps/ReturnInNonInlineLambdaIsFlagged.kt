class Runner {
    fun runNonInline(block: () -> Unit) {
        block()
    }
}

fun f(r: Runner) {
    r.runNonInline { return }
                  // ^^^^^^ K19009
}
