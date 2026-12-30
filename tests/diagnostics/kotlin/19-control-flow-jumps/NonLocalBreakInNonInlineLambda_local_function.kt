//! verdict: kotlinc 2.4.20 reject h=2baa9602f219b8b8 BREAK_OR_CONTINUE_JUMPS_ACROSS_FUNCTION_BOUNDARY@4:19
fun f() {
    while (true) {
        fun g() { break }
//                ^^^^^ K19010 local-function
        break
    }
}
