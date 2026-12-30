//! verdict: kotlinc 2.4.20 reject h=0feb6fd8f5c596f7 NO_VALUE_FOR_PARAMETER@4:11 MIXING_NAMED_AND_POSITIONAL_ARGUMENTS@4:20 INITIALIZER_TYPE_MISMATCH@8:20
//! tests: K11007 recovery
fun f(a: Int, b: Int) {}
fun g() = f(b = 1, 2)
                // ^ K11007

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
