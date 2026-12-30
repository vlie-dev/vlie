//! verdict: kotlinc 2.4.20 reject h=fcd8d2503cf54945 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@3:15
//! tests: K10001 generic-self-recursion
fun <T> f() = f<Int>()
         // ^^^^^^^^^^ K10001 generic-self-recursion
