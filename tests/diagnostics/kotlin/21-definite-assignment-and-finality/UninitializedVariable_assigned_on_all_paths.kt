//! tests: K21001 assigned-on-all-paths
//! expect: none
fun f(c: Boolean): Int {
    val x: Int
    if (c) {
        x = 1
    } else {
        x = 2
    }
    return x
}
