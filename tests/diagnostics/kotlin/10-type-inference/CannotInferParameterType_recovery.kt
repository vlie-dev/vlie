//! verdict: kotlinc 2.4.20 reject h=9c6c9467e1de1b31 VALUE_PARAMETER_WITHOUT_EXPLICIT_TYPE@4:15 INITIALIZER_TYPE_MISMATCH@9:20
//! tests: K10006 recovery
fun useDeferred() {
    val f = { x -> x }
           // ^ K10006
}

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
