//! verdict: kotlinc 2.4.20 reject h=218e9582cabac02e NO_VALUE_FOR_PARAMETER@4:11 ARGUMENT_PASSED_TWICE@4:20 INITIALIZER_TYPE_MISMATCH@8:20
//! tests: K11005 recovery
fun f(a: Int, b: Int) {}
fun g() = f(a = 1, a = 2)
                    // ^ K11005

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
