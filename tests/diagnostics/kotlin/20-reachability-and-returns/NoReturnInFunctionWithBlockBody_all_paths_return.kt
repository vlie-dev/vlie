//! expect: none
//! tests: K20001 all-paths-return
fun sign(x: Int): Int {
    if (x > 0) {
        return 1
    } else {
        return -1
    }
}
