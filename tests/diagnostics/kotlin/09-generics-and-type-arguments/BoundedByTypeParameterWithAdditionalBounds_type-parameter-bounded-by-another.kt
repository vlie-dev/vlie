//! verdict: kotlinc 2.5.0 accept h=18aa43e39866c4b9
//! tests: K09011 type-parameter-bounded-by-another
//! expect: none
fun <T, U : T> f() = Unit
