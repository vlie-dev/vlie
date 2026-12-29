//! verdict: kotlinc 2.4.20 reject h=57dd07635e038936 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@3:11
//! tests: K10001 self-recursion
fun f() = f()
     // ^^^^^ K10001 self-recursion
