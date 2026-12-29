//! verdict: kotlinc 2.4.20 reject h=c879d78aa4d1d69d VARIANCE_ON_TYPE_PARAMETER_NOT_ALLOWED@3:6 VARIANCE_ON_TYPE_PARAMETER_NOT_ALLOWED@6:6 INITIALIZER_TYPE_MISMATCH@10:20
//! tests: K09004 recovery
fun <out T> pick(x: T): T = x
  // ^^^ K09004

fun <in T> consume(x: T) {}
  // ^^ K09004

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
