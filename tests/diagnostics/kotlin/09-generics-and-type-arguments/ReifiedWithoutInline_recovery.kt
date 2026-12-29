//! verdict: kotlinc 2.4.20 reject h=a1c9e39afe0600d2 REIFIED_TYPE_PARAMETER_NO_INLINE@3:6 INITIALIZER_TYPE_MISMATCH@7:20
//! tests: K09001 recovery
fun <reified T> f(x: T) {}
//   ^^^^^^^ K09001

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
