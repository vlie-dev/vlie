//! verdict: kotlinc 2.4.20 reject h=4d05c930127da5e7 BREAK_OR_CONTINUE_JUMPS_ACROSS_FUNCTION_BOUNDARY@4:19
fun f() {
    while (true) {
        fun g() { continue }
//                ^^^^^^^^ K19011 local-function
    }
}
