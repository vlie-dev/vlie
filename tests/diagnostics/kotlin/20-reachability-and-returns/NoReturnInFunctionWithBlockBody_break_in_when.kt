//! tests: K20001 break-in-when
//! expect: none
// A `break` in a `when` leaves the enclosing loop, so the `return` after the
// loop is reachable and returns on every path.
fun f(n: Int): Int {
    while (true) {
        when (n) {
            0 -> break
        }
    }
    return 1
}
