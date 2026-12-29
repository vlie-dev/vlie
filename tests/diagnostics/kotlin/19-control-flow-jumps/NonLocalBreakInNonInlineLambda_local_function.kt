//! verdict: kotlinc 2.4.20 reject h=331d0239af71724a BREAK_OR_CONTINUE_JUMPS_ACROSS_FUNCTION_BOUNDARY@4:19
fun f() {
    while (true) {
        fun g() { break }
//                ^^^^^ K19010 local-function
    }
}
