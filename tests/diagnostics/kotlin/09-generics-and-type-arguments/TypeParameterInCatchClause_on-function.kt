//! verdict: kotlinc 2.4.20 reject h=f8cd0d7f9fac09b0 THROWABLE_TYPE_MISMATCH@5:14 TYPE_PARAMETER_IN_CATCH_CLAUSE@5:14
//! tests: K09014 on-function
fun <T> f() {
    try {
    } catch (e: T) {
             // ^ K09014
    }
}
