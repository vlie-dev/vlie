//! expect: none
fun loop(): Nothing {
    while (true) {}
}

fun f() {
    throw loop()
}
