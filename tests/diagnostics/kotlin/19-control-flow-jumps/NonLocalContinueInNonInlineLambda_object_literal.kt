//! verdict: kotlinc 2.4.20 reject h=2687c51bfa90254a BREAK_OR_CONTINUE_JUMPS_ACROSS_FUNCTION_BOUNDARY@4:33
fun f() {
    while (true) {
        val o = object { init { continue } }
//                              ^^^^^^^^ K19011 object-literal
    }
}
