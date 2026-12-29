//! verdict: kotlinc 2.4.20 reject h=9e41681b7bca6973 UNSAFE_INFIX_CALL@3:20
//! tests: K12008 binary-infix
fun f(i: Int?) = i downTo 1 //~ K12008
