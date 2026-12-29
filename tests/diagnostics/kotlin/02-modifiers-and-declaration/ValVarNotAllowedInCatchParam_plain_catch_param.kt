//! verdict: kotlinc 2.4.20 accept h=e5857dd49b942504
//! tests: K02008 plain-catch-param
//! expect: none
fun f() {
    try {
    } catch (e: Exception) {
    }
}
