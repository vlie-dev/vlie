//! tests: K19009 anonymous-function
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=103bcf685e20b6fe
class Runner {
    fun runNonInline(block: () -> Unit) {
        block()
    }
}

fun f(r: Runner) {
    r.runNonInline(fun() { return })
}
