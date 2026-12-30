//! verdict: kotlinc 2.4.20 reject h=81776140dfb614ca ONLY_ONE_CLASS_BOUND_ALLOWED@6:30 INITIALIZER_TYPE_MISMATCH@10:20
//! tests: K09008 recovery
open class A
open class B

fun <T> f() where T : A, T : B = Unit
  // ^ K09008

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
