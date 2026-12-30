//! verdict: kotlinc 2.4.20 reject h=8fb470ea07d53b2a UNSAFE_INFIX_CALL@5:20
//! tests: K12008 on-nullable-param
infix fun Int.to2(n: Int): Int = n

fun f(x: Int?) = x to2 1
              // ^ K12008
