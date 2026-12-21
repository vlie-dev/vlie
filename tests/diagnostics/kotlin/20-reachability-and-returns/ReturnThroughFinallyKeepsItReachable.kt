//! expect: none
fun f(): Int {
    try {
        return 1
    } finally {
        val x = 2
    }
}
