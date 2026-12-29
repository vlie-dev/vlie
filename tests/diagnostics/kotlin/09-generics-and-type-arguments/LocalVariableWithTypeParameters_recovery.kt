//! verdict: kotlinc 2.4.20 reject h=c60ec63d41ddf0b0 LOCAL_VARIABLE_WITH_TYPE_PARAMETERS@4:9 INITIALIZER_TYPE_MISMATCH@9:20
//! tests: K09005 recovery
fun f() {
    val <T> x: Int = 0
     // ^^^ K09005
}

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
