//! tests: K21003 call-result-target
fun g(): Int = 0

fun f() {
    g() = 2
 // ^^^ K21003
}
