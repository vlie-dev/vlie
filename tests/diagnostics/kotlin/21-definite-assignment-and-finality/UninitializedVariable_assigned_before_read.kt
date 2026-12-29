//! tests: K21001 assigned-before-read
//! expect: none
fun f(): Int {
    val x: Int
    x = 1
    return x
}
