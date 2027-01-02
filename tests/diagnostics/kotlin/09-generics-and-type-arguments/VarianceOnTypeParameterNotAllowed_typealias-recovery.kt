//! verdict: kotlinc 2.5.0 reject h=b82180dcd1f3eb79 VARIANCE_ON_TYPE_PARAMETER_NOT_ALLOWED@3:19 INITIALIZER_TYPE_MISMATCH@6:14
//! tests: K09004 typealias-recovery
typealias OutList<out T> = List<T>
               // ^^^ K09004

val bad: Int = "text" //~ K08001
