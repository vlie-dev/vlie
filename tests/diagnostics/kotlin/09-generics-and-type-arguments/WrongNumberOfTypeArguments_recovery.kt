//! verdict: kotlinc 2.4.20 reject h=fdf6e9412ee4af3e WRONG_NUMBER_OF_TYPE_ARGUMENTS@3:13 INITIALIZER_TYPE_MISMATCH@7:20
//! tests: K09002 recovery
fun f(m: Map<Int>) {}
         // ^^^^^ K09002

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
