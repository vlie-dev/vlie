//! verdict: kotlinc 2.4.20 reject h=c21ee879e5a37711 TYPE_PARAMETER_ON_LHS_OF_DOT@4:5
//! tests: K09016 type-parameter-used-as-receiver
fun <T> f() {
    T.toString()
 // ^ K09016
}
