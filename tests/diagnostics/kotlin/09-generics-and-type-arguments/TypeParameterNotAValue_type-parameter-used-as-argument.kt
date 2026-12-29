//! verdict: kotlinc 2.4.20 reject h=61918eabf134eebb TYPE_PARAMETER_IS_NOT_AN_EXPRESSION@4:7
//! tests: K09016 type-parameter-used-as-argument
fun <T> f(g: (Any?) -> Unit) {
    g(T)
   // ^ K09016
}
