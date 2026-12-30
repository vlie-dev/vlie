//! verdict: kotlinc 2.5.0 accept h=8627f02271777dd5
//! tests: K12008 infix-call-on-non-null-receiver
//! expect: none
infix fun Int.to2(n: Int): Int = n

fun f(x: Int) = x to2 1
