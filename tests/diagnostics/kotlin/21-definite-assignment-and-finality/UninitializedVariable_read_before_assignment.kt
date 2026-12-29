//! tests: K21001 read-before-assignment
fun f(): Int {
    val x: Int
    val y = x
         // ^ K21001
    x = 1
    return y
}
