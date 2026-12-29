//! verdict: kotlinc 2.4.20 reject h=8d2109824bf1e5a3 THROWABLE_TYPE_MISMATCH@6:18 TYPE_PARAMETER_IN_CATCH_CLAUSE@6:18
//! tests: K09014 on-class-method
class Box<T> {
    fun use() {
        try {
        } catch (e: T) {
                 // ^ K09014
        }
    }
}
