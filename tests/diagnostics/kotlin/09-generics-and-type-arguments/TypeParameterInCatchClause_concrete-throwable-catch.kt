//! verdict: kotlinc 2.5.0 accept h=5d21484ab82f2794
//! tests: K09014 concrete-throwable-catch
//! expect: none
fun <T> f() {
    try {
    } catch (e: RuntimeException) {
    }
}
