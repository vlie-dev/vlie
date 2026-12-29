//! expect: none
//! tests: K20001 infinite-loop
fun spin(x: Int): Int {
    while (true) {
        val y = x
    }
}
