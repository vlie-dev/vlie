//! verdict: kotlinc 2.4.20 reject h=e1e6b9d55cacba66 THROWABLE_TYPE_MISMATCH@6:18 TYPE_PARAMETER_IN_CATCH_CLAUSE@6:18
//! tests: K09014 nested-try
fun <E> g() {
    try {
        try {
        } catch (e: E) {
                 // ^ K09014
        }
    } catch (e: RuntimeException) {
    }
}
