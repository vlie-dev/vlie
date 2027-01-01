//! enable: K20003
fun f() {
    while (true) {
        break
        val x = 1
             // ^ K20003 after-break
    }
}
