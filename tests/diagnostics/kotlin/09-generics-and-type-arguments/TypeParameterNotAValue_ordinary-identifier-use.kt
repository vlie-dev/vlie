//! verdict: kotlinc 2.5.0 accept h=204b6a70bd59e01b UNUSED_EXPRESSION@5:5
//! tests: K09016 ordinary-identifier-use
//! expect: none
fun <T> f(x: Int) {
    x
}
