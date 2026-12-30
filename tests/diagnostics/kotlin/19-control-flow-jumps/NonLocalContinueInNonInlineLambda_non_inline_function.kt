//! verdict: kotlinc 2.4.20 reject h=8ddb6d5ad0ff3bf8 BREAK_OR_CONTINUE_JUMPS_ACROSS_FUNCTION_BOUNDARY@10:22
class Runner {
    fun runPlain(block: () -> Unit) {
        block()
    }
}

fun f(r: Runner) {
    while (true) {
        r.runPlain { continue }
                  // ^^^^^^^^ K19011 non-inline-function
    }
}
