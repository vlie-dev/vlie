//! verdict: kotlinc 2.4.20 reject h=f18dbc92b23e5931 UPPER_BOUND_IS_EXTENSION_OR_CONTEXT_FUNCTION_TYPE@3:23 INITIALIZER_TYPE_MISMATCH@7:20
//! tests: K09012 recovery
fun <T> f() where T : String.() -> Unit = Unit
  // ^ K09012

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
