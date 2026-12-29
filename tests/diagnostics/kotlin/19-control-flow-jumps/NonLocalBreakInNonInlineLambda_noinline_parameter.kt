//! verdict: kotlinc 2.4.20 reject h=48d8a47d3be9c984 BREAK_OR_CONTINUE_JUMPS_ACROSS_FUNCTION_BOUNDARY@10:25
class Runner {
    inline fun runNoinline(noinline block: () -> Unit) {
        block()
    }
}

fun f(r: Runner) {
    while (true) {
        r.runNoinline { break }
                     // ^^^^^ K19010 noinline-parameter
    }
}
