//! expect: none
fun f() {
    while (true) {
        try {
            break
        } finally {
            val x = 2
        }
    }
}
