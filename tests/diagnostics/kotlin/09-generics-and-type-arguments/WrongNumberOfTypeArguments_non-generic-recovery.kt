//! verdict: kotlinc 2.4.20 reject h=12fc34b587f497ae WRONG_NUMBER_OF_TYPE_ARGUMENTS@4:15 INITIALIZER_TYPE_MISMATCH@9:20
//! tests: K09002 non-generic-recovery
class C {
    val x: Int<String> = 0
           // ^^^^^^^^ K09002
}

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
