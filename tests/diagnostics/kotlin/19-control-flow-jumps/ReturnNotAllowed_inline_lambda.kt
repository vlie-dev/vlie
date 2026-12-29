//! tests: K19009 inline-lambda
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=57aa9ed673b96826
class Runner {
    inline fun runInline(block: () -> Unit) {
        block()
    }
}

fun f(r: Runner) {
    r.runInline { return }
}
