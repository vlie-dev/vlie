//! verdict: kotlinc 2.4.20 reject h=8e646f70a6188e4c BREAK_OR_CONTINUE_JUMPS_ACROSS_FUNCTION_BOUNDARY@12:13
fun runPlain(block: () -> Unit) {
    block()
}

fun f(again: Boolean) {
    while (again) {
        runPlain {
            while (again) {
                break
            }
            continue //~ K19011 after-nested-loop
        }
        break
    }
}
