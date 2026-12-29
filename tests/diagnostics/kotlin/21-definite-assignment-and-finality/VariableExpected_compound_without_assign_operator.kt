//! tests: K21003 compound-without-assign-operator
fun g(): Int = 0

fun f() {
    g() += 2
 // ^^^ K21003
}
