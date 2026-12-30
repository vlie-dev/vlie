//! tests: K21002 val-local-reassigned
fun f(): Int {
    val x = 1
    x = 2
 // ^^^^^ K21002
    return x
}
