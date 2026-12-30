//! verdict: kotlinc 2.4.20 accept h=7d323ba7517cd94e
//! tests: K09012 plain-function-type-bound
//! expect: none
fun <T> f() where T : () -> Unit = Unit
