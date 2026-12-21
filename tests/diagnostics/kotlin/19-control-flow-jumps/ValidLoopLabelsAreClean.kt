//! expect: none
fun ok(c: Boolean) {
    outer@ while (true) {
        inner@ while (true) {
            if (c) break@outer
            continue@inner
        }
    }
}
