//! expect: none
//! tests: K01012 arrows-present
//! verdict: kotlinc 2.4.20 accept h=7cfdaf5c28637db8
fun f(a: Int) {
    when (a) {
        1, 2 -> {}
        else -> {}
    }
}
