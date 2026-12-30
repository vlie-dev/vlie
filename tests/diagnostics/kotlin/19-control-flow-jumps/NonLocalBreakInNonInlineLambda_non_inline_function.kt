//! verdict: kotlinc 2.4.20 reject h=2b08d450ac3b8d9a BREAK_OR_CONTINUE_JUMPS_ACROSS_FUNCTION_BOUNDARY@10:22
class Runner {
    fun runPlain(block: () -> Unit) {
        block()
    }
}

fun f(r: Runner) {
    while (true) {
        r.runPlain { break }
                  // ^^^^^ K19010 non-inline-function
    }
}
