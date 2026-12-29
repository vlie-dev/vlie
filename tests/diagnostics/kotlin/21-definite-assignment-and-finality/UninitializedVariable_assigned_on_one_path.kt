//! tests: K21001 assigned-on-one-path
fun f(c: Boolean): Int {
    val x: Int
    if (c) {
        x = 1
    }
    return x
        // ^ K21001
}
