//! verdict: kotlinc 2.5.0 accept h=7eb0a8f869512129 UNUSED_EXPRESSION@5:5
//! tests: K09016 type-parameter-shadowed-by-parameter
//! expect: none
fun <T> f(T: Int) {
    T
}
