//! tests: K19009 nested-inline-lambdas
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=b1a4896ecee8b137
class Runner {
    inline fun runInline(block: () -> Unit) {
        block()
    }
}

fun f(r: Runner) {
    r.runInline { r.runInline { return } }
}
