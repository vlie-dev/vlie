//! verdict: kotlinc 2.4.20 accept h=4ee8c2243bd2d0bc UNUSED_EXPRESSION@6:5
//! tests: K09016 type-parameter-shadowed-by-local
//! expect: none
fun <T> f() {
    val T = 1
    T
}
