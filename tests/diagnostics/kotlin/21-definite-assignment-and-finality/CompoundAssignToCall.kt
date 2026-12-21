fun g(): Int = 0

fun f() {
    g() += 2
 // ^^^ K21003
}
