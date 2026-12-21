//! expect: none
class Runner {
    inline fun runInline(block: () -> Unit) {
        block()
    }
}

fun f(r: Runner) {
    r.runInline { r.runInline { return } }
}
