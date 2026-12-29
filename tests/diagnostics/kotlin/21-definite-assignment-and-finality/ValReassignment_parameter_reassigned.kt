//! tests: K21002 parameter-reassigned
fun f(p: Int): Int {
    p = 2
 // ^^^^^ K21002
    return p
}
