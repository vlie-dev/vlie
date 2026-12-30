//! verdict: kotlinc 2.4.20 reject h=86cddd534030a413 BREAK_OR_CONTINUE_JUMPS_ACROSS_FUNCTION_BOUNDARY@10:28
class Runner {
    inline fun runCrossinline(crossinline block: () -> Unit) {
        block()
    }
}

fun f(r: Runner) {
    while (true) {
        r.runCrossinline { break }
                        // ^^^^^ K19010 crossinline-parameter
    }
}
