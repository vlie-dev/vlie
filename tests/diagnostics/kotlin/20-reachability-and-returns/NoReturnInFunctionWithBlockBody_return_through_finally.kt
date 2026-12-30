//! expect: none
//! tests: K20001 return-through-finally
fun f(): Int {
    try {
        return 1
    } finally {
        val x = 2
    }
}
