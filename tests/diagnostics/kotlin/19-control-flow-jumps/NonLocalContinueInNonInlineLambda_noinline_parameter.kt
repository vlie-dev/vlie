//! verdict: kotlinc 2.5.0 reject h=9b118e4121db68fc BREAK_OR_CONTINUE_JUMPS_ACROSS_FUNCTION_BOUNDARY@10:25
class Runner {
    inline fun runNoinline(noinline block: () -> Unit) {
        block()
    }
}

fun f(r: Runner) {
    while (true) {
        r.runNoinline { continue }
                     // ^^^^^^^^ K19011 noinline-parameter
    }
}
