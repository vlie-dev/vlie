//! verdict: kotlinc 2.4.20 reject h=c279b7ee50da25a9 TYPE_PARAMETER_IS_NOT_AN_EXPRESSION@4:5
//! tests: K09016 type-parameter-used-as-standalone-expression
fun <T> f() {
    T
 // ^ K09016
}
