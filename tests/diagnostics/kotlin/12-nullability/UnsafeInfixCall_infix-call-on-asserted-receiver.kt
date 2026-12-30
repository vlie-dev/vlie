//! verdict: kotlinc 2.4.20 accept h=5448cd9ac8090142
//! tests: K12008 infix-call-on-asserted-receiver
//! expect: none
infix fun Int.to2(n: Int): Int = n

fun f(x: Int?) = x!! to2 1
