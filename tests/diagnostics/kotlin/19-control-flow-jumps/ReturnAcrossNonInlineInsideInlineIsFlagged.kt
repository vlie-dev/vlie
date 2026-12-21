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
                                // ^^^^^^ K19009
}
