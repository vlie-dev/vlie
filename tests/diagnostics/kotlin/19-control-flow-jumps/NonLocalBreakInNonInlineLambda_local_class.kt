//! verdict: kotlinc 2.4.20 reject h=f35422f5aeee2956 BREAK_OR_CONTINUE_JUMPS_ACROSS_FUNCTION_BOUNDARY@4:26
fun f() {
    while (true) {
        class C { init { break } }
//                       ^^^^^ K19010 local-class
    }
}
