//! verdict: kotlinc 2.4.20 reject h=fafb11e6083dd702 THROWABLE_TYPE_MISMATCH@5:14 TYPE_PARAMETER_IN_CATCH_CLAUSE@5:14 INITIALIZER_TYPE_MISMATCH@11:20
//! tests: K09014 recovery
fun <T> f() {
    try {
    } catch (e: T) {
             // ^ K09014
    }
}

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
