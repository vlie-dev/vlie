//! verdict: kotlinc 2.4.20 reject h=ac3829417a855879 CYCLIC_GENERIC_UPPER_BOUND@3:6 CYCLIC_GENERIC_UPPER_BOUND@3:9 INITIALIZER_TYPE_MISMATCH@8:20
//! tests: K09009 recovery
fun <T, U> f() where T : U, U : T = Unit
  // ^ K09009
     // ^ K09009

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
