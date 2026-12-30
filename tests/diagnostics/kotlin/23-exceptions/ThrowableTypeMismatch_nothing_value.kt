//! expect: none
//! tests: K23001 nothing-value
fun loop(): Nothing {
    while (true) {}
}

fun f() {
    throw loop()
}
