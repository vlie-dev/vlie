//! verdict: kotlinc 2.4.20 reject h=b13ff9bac32f823f NO_VALUE_FOR_PARAMETER@4:11 NAMED_PARAMETER_NOT_FOUND@4:13 INITIALIZER_TYPE_MISMATCH@8:20
//! tests: K11004 recovery
fun f(a: Int) {}
fun g() = f(b = 1)
             // ^ K11004

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
