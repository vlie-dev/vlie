//! enable: K20003
//! expect: none
//! tests: K20003 break-through-finally
fun f() {
    while (true) {
        try {
            break
        } finally {
            val x = 2
        }
    }
}
