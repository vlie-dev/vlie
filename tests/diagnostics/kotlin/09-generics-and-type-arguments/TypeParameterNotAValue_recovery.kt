//! verdict: kotlinc 2.4.20 reject h=36e3a9148b63dbc4 TYPE_PARAMETER_IS_NOT_AN_EXPRESSION@4:5 INITIALIZER_TYPE_MISMATCH@9:20
//! tests: K09016 recovery
fun <T> f() {
    T
 // ^ K09016
}

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
