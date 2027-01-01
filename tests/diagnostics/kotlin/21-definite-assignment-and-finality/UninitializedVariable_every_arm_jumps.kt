//! enable: K20003
//! tests: K21001 every-arm-jumps
// Every arm of the `when` returns, so the code after it is dead and starts
// from the arms' jumps, where `x` is still unassigned.
fun f(b: Boolean): Int {
    val x: Int
    when (b) {
        true -> return 0
        else -> return 1
    }
    return x //~ K21001
 // ^ K20003
}
