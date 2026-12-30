//! verdict: kotlinc 2.5.0 accept h=caef6075f41dda37
//! tests: K12005 equality-on-nullable
//! expect: none
fun eq(a: Int?, b: Int?): Boolean = a == b
